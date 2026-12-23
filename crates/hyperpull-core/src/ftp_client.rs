use crate::db::Database;
use crate::engine::{live_global_speed_cap_bps, DownloadJob};
use crate::security::{
    check_disk_space_available, check_ip_ssrf, dpapi_unprotect, percent_decode,
    safe_destination_path, strip_verbatim_prefix, validate_ftp_ssrf,
};
use anyhow::{anyhow, bail, Context, Result};
use std::fs::OpenOptions;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpTarget {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub remote_path: String,
    pub filename: String,
}

pub fn parse_ftp_url(raw_url: &str, db: Option<&Database>) -> Result<FtpTarget> {
    let parsed = url::Url::parse(raw_url.trim()).context("Invalid FTP URL")?;
    if parsed.scheme() != "ftp" {
        bail!("Expected ftp:// scheme");
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("FTP URL missing host"))?
        .to_string();
    let port = parsed.port().unwrap_or(21);

    let mut username = if !parsed.username().is_empty() {
        percent_decode(parsed.username())
    } else {
        String::new()
    };
    let mut password = parsed.password().map(percent_decode).unwrap_or_default();

    if username.is_empty() || password.is_empty() {
        if let Some(database) = db {
            if let Some(secret) = database.find_matching_login(&host) {
                if username.is_empty() {
                    username = secret.username;
                }
                if password.is_empty() {
                    if let Ok(cipher) = hex::decode(secret.password_dpapi_hex.trim()) {
                        if let Ok(plain) = dpapi_unprotect(&cipher) {
                            if let Ok(pw) = String::from_utf8(plain) {
                                password = pw;
                            }
                        }
                    }
                }
            }
        }
    }

    if username.is_empty() {
        username = "anonymous".into();
        if password.is_empty() {
            password = "hyperpull@local".into();
        }
    }

    let remote_path = percent_decode(parsed.path());
    if remote_path.is_empty() || remote_path == "/" {
        bail!("FTP URL must point to a specific file path");
    }
    let filename = remote_path
        .rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or("ftp_download.bin")
        .to_string();

    for field in [&host, &username, &password, &remote_path, &filename] {
        if field.contains('\r') || field.contains('\n') || field.contains('\0') {
            bail!("FTP URL field contains forbidden CRLF or NUL characters");
        }
    }
    Ok(FtpTarget {
        host,
        port,
        username,
        password,
        remote_path,
        filename,
    })
}

pub fn parse_pasv_addr(resp: &str) -> Result<SocketAddr> {
    let open = resp.find('(').ok_or_else(|| anyhow!("PASV missing '('"))?;
    let close = resp[open + 1..]
        .find(')')
        .ok_or_else(|| anyhow!("PASV missing ')'"))?
        + open
        + 1;
    let nums: Vec<u8> = resp[open + 1..close]
        .split(',')
        .map(|s| s.trim().parse::<u8>())
        .collect::<std::result::Result<Vec<_>, _>>()
        .context("Invalid PASV address tuple")?;
    if nums.len() != 6 {
        bail!("PASV tuple must contain 6 octets, got {}", nums.len());
    }
    let ip = IpAddr::V4(Ipv4Addr::new(nums[0], nums[1], nums[2], nums[3]));
    let port = ((nums[4] as u16) << 8) | (nums[5] as u16);
    Ok(SocketAddr::new(ip, port))
}

pub fn parse_epsv_port(resp: &str) -> Result<u16> {
    let open = resp.find('(').ok_or_else(|| anyhow!("EPSV missing '('"))?;
    let close = resp[open + 1..]
        .find(')')
        .ok_or_else(|| anyhow!("EPSV missing ')'"))?
        + open
        + 1;
    let inside = &resp[open + 1..close];
    let delim = inside.chars().next().ok_or_else(|| anyhow!("Empty EPSV payload"))?;
    let parts: Vec<&str> = inside.split(delim).collect();
    if parts.len() < 4 {
        bail!("Malformed EPSV response: {inside}");
    }
    let port: u16 = parts[3].trim().parse().context("Invalid EPSV port")?;
    Ok(port)
}

async fn read_ftp_response(reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>) -> Result<(u16, String)> {
    let mut first_line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(15), reader.read_line(&mut first_line))
        .await
        .map_err(|_| anyhow!("FTP control response timed out"))??;
    if n == 0 {
        bail!("FTP server closed control connection unexpectedly");
    }
    if first_line.len() < 3 {
        bail!("Malformed FTP response: {first_line}");
    }
    let code: u16 = first_line[..3].parse().context("Invalid FTP reply code")?;
    let mut full = first_line.clone();

    if first_line.as_bytes().get(3) == Some(&b'-') {
        let prefix = format!("{code} ");
        loop {
            let mut next = String::new();
            let k = tokio::time::timeout(Duration::from_secs(15), reader.read_line(&mut next))
                .await
                .map_err(|_| anyhow!("FTP multi-line response timed out"))??;
            if k == 0 {
                break;
            }
            full.push_str(&next);
            if next.starts_with(&prefix) {
                break;
            }
        }
    }
    Ok((code, full.trim().to_string()))
}

fn validate_ftp_cmd_line(cmd: &str) -> Result<()> {
    if cmd.contains('\r') || cmd.contains('\n') || cmd.contains('\0') {
        bail!("FTP command contains forbidden CRLF or NUL characters");
    }
    Ok(())
}

async fn send_ftp_cmd(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    reader: &mut BufReader<tokio::net::tcp::OwnedReadHalf>,
    cmd: &str,
) -> Result<(u16, String)> {
    validate_ftp_cmd_line(cmd)?;
    let wire = format!("{cmd}\r\n");
    writer.write_all(wire.as_bytes()).await?;
    writer.flush().await?;
    read_ftp_response(reader).await
}

pub async fn download_ftp_file(
    raw_url: &str,
    dest_dir: &Path,
    db: &Database,
    allow_lan: bool,
    min_free_disk_mb: u64,
    speed_cap_bps: u64,
    is_resume: bool,
    job: &Arc<DownloadJob>,
) -> Result<PathBuf> {
    let _ = validate_ftp_ssrf(raw_url, allow_lan).await?;
    let target = parse_ftp_url(raw_url, Some(db))?;

    {
        *job.media_type.lock() = "FTP".into();
        *job.status.lock() = "Probing".into();
        *job.detail.lock() = format!("Connecting to FTP {}:{}...", target.host, target.port);
    }

    let ctrl = tokio::time::timeout(
        Duration::from_secs(15),
        TcpStream::connect((target.host.as_str(), target.port)),
    )
    .await
    .map_err(|_| anyhow!("FTP connection timed out"))??;
    let peer_ip = ctrl.peer_addr()?.ip();
    check_ip_ssrf(peer_ip, allow_lan)?;
    let _ = ctrl.set_nodelay(true);

    let (read_half, mut write_half) = ctrl.into_split();
    let mut reader = BufReader::new(read_half);

    let (greet_code, greet_msg) = read_ftp_response(&mut reader).await?;
    if greet_code != 220 {
        bail!("FTP server rejected connection ({greet_code}): {greet_msg}");
    }

    let (u_code, u_msg) = send_ftp_cmd(&mut write_half, &mut reader, &format!("USER {}", target.username)).await?;
    if u_code == 331 {
        let (p_code, p_msg) = send_ftp_cmd(&mut write_half, &mut reader, &format!("PASS {}", target.password)).await?;
        if p_code != 230 {
            bail!("FTP login failed ({p_code}): {p_msg}");
        }
    } else if u_code != 230 {
        bail!("FTP USER rejected ({u_code}): {u_msg}");
    }

    let (t_code, t_msg) = send_ftp_cmd(&mut write_half, &mut reader, "TYPE I").await?;
    if t_code >= 400 {
        bail!("FTP TYPE I failed ({t_code}): {t_msg}");
    }

    let total_size = match send_ftp_cmd(&mut write_half, &mut reader, &format!("SIZE {}", target.remote_path)).await {
        Ok((213, msg)) => msg
            .split_whitespace()
            .nth(1)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0),
        _ => 0,
    };
    if total_size > 0 {
        job.total_bytes.store(total_size, Ordering::Relaxed);
    }

    let existing_dest = job.dest_path.lock().clone();
    let dest_path = if is_resume && !existing_dest.is_empty() {
        strip_verbatim_prefix(&PathBuf::from(&existing_dest))
    } else {
        let safe_p = safe_destination_path(dest_dir, &target.filename, true)?;
        *job.dest_path.lock() = safe_p.to_string_lossy().to_string();
        if let Some(nm) = safe_p.file_name().and_then(|n| n.to_str()) {
            *job.filename.lock() = nm.to_string();
        }
        safe_p
    };

    let mut resume_offset = if is_resume && dest_path.exists() {
        std::fs::metadata(&dest_path).map(|m| m.len()).unwrap_or(0)
    } else {
        0
    };
    if total_size > 0 && resume_offset >= total_size {
        resume_offset = 0;
    }

    let remaining = total_size.saturating_sub(resume_offset);
    check_disk_space_available(&dest_path, remaining, min_free_disk_mb)?;

    let data_addr: SocketAddr = match send_ftp_cmd(&mut write_half, &mut reader, "EPSV").await {
        Ok((229, msg)) => {
            let dport = parse_epsv_port(&msg)?;
            SocketAddr::new(peer_ip, dport)
        }
        _ => {
            let (p_code, p_msg) = send_ftp_cmd(&mut write_half, &mut reader, "PASV").await?;
            if p_code != 227 {
                bail!("FTP PASV failed ({p_code}): {p_msg}");
            }
            let addr = parse_pasv_addr(&p_msg)?;
            check_ip_ssrf(addr.ip(), allow_lan)?;
            addr
        }
    };

    if resume_offset > 0 {
        let (r_code, _) = send_ftp_cmd(&mut write_half, &mut reader, &format!("REST {resume_offset}")).await?;
        if r_code != 350 {
            resume_offset = 0;
        }
    }

    let mut data_stream = tokio::time::timeout(Duration::from_secs(15), TcpStream::connect(data_addr))
        .await
        .map_err(|_| anyhow!("FTP data channel connection timed out"))??;
    let _ = data_stream.set_nodelay(true);

    let (retr_code, retr_msg) = send_ftp_cmd(&mut write_half, &mut reader, &format!("RETR {}", target.remote_path)).await?;
    if retr_code != 150 && retr_code != 125 {
        bail!("FTP RETR failed ({retr_code}): {retr_msg}");
    }

    let file = if resume_offset > 0 {
        let mut f = OpenOptions::new().write(true).open(&dest_path)?;
        f.seek(SeekFrom::Start(resume_offset))?;
        f
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&dest_path)?
    };
    let mut writer = BufWriter::with_capacity(512 * 1024, file);

    job.downloaded_bytes.store(resume_offset, Ordering::Relaxed);
    job.bytes_transferred_meter.store(resume_offset, Ordering::Relaxed);
    job.active_sockets.store(1, Ordering::Relaxed);
    {
        *job.status.lock() = "Downloading".into();
        *job.detail.lock() = format!("FTP Binary Stream ({}:{})", target.host, target.port);
    }

    let mut buf = vec![0u8; 65_536];
    let mut window_start = Instant::now();
    let mut window_bytes = 0u64;

    loop {
        if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
            break;
        }
        let n = tokio::time::timeout(Duration::from_secs(20), data_stream.read(&mut buf))
            .await
            .map_err(|_| anyhow!("FTP data transfer stalled"))??;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        let written = n as u64;
        job.downloaded_bytes.fetch_add(written, Ordering::Relaxed);
        job.bytes_transferred_meter.fetch_add(written, Ordering::Relaxed);

        let live_global = live_global_speed_cap_bps();
        let job_cap = job.speed_limit_bps.load(Ordering::Relaxed);
        let eff_global = if live_global > 0 { live_global } else { speed_cap_bps };
        let eff_cap = match (eff_global, job_cap) {
            (0, b) => b,
            (a, 0) => a,
            (a, b) => a.min(b),
        };
        if eff_cap > 0 {
            window_bytes += written;
            let expected = Duration::from_secs_f64(window_bytes as f64 / eff_cap as f64);
            let actual = window_start.elapsed();
            if expected > actual {
                tokio::time::sleep(expected - actual).await;
            }
            if window_start.elapsed() >= Duration::from_secs(1) {
                window_start = Instant::now();
                window_bytes = 0;
            }
        }
    }

    writer.flush()?;
    drop(data_stream);
    job.active_sockets.store(0, Ordering::Relaxed);
    let _ = send_ftp_cmd(&mut write_half, &mut reader, "QUIT").await;

    if job.cancel_flag.load(Ordering::Acquire) {
        let _ = std::fs::remove_file(&dest_path);
        return Err(anyhow!("Cancelled"));
    }
    if job.pause_flag.load(Ordering::Acquire) {
        return Err(anyhow!("Paused"));
    }

    if total_size == 0 {
        let dl = job.downloaded_bytes.load(Ordering::Relaxed);
        job.total_bytes.store(dl, Ordering::Relaxed);
    }

    Ok(dest_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ftp_url_credentials_and_anonymous() {
        let t1 = parse_ftp_url("ftp://alice:testpass@files.example.org:2121/pub/report%20v1.pdf", None).unwrap();
        assert_eq!(t1.host, "files.example.org");
        assert_eq!(t1.port, 2121);
        assert_eq!(t1.username, "alice");
        assert_eq!(t1.password, "testpass");
        assert_eq!(t1.filename, "report v1.pdf");

        let t2 = parse_ftp_url("ftp://ftp.gnu.org/gnu/hello/hello-2.12.tar.gz", None).unwrap();
        assert_eq!(t2.username, "anonymous");
        assert_eq!(t2.port, 21);
        assert_eq!(t2.filename, "hello-2.12.tar.gz");
    }

    #[test]
    fn test_parse_pasv_and_epsv_responses() {
        let addr = parse_pasv_addr("227 Entering Passive Mode (192,0,2,45,195,149).").unwrap();
        assert_eq!(addr.ip(), IpAddr::V4(Ipv4Addr::new(192, 0, 2, 45)));
        assert_eq!(addr.port(), 195 * 256 + 149);

        let eport = parse_epsv_port("229 Entering Extended Passive Mode (|||50123|)").unwrap();
        assert_eq!(eport, 50123);
    }

    #[test]
    fn test_ftp_crlf_injection_rejected() {
        assert!(validate_ftp_cmd_line("RETR /pub/file.iso").is_ok());
        assert!(validate_ftp_cmd_line("RETR /pub/a\r\nDELE /etc/passwd").is_err());
        assert!(parse_ftp_url("ftp://files.example.org/pub/a%0d%0aDELE%20x", None).is_err());
    }
}
