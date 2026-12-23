use crate::engine::DownloadJob;
use crate::media_convert::{find_tool, new_hidden_cmd};
use crate::security::{percent_decode, sanitize_filename_stem, sha1_hex, strip_verbatim_prefix};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Debug, Clone)]
pub enum Bencode {
    Int(i64),
    Bytes(Vec<u8>),
    List(Vec<Bencode>),
    Dict(BTreeMap<Vec<u8>, Bencode>),
}

#[derive(Debug, Clone, Serialize)]
pub struct TorrentFileEntry {
    pub index: usize,
    pub path: String,
    pub length: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TorrentInspectResult {
    pub kind: String,
    pub name: String,
    pub info_hash: String,
    pub total_size: u64,
    pub piece_length: u64,
    pub trackers: Vec<String>,
    pub files: Vec<TorrentFileEntry>,
    pub aria2c_available: bool,
}

pub fn find_aria2c() -> Option<PathBuf> {
    find_tool(if cfg!(windows) { "aria2c.exe" } else { "aria2c" })
}

struct BencodeParser<'a> {
    data: &'a [u8],
    pos: usize,
    info_slice: Option<(usize, usize)>,
}

impl<'a> BencodeParser<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, info_slice: None }
    }

    fn parse(&mut self, depth: usize) -> Result<Bencode> {
        if depth > 64 {
            bail!("Bencode nesting depth exceeded");
        }
        let b = *self.data.get(self.pos).ok_or_else(|| anyhow!("Unexpected EOF in bencode"))?;
        match b {
            b'i' => {
                self.pos += 1;
                let end = self.data[self.pos..]
                    .iter()
                    .position(|&x| x == b'e')
                    .ok_or_else(|| anyhow!("Unterminated bencode integer"))?
                    + self.pos;
                let s = std::str::from_utf8(&self.data[self.pos..end])?;
                let v: i64 = s.parse()?;
                self.pos = end + 1;
                Ok(Bencode::Int(v))
            }
            b'l' => {
                self.pos += 1;
                let mut list = Vec::new();
                while self.pos < self.data.len() && self.data[self.pos] != b'e' {
                    list.push(self.parse(depth + 1)?);
                }
                if self.data.get(self.pos) != Some(&b'e') {
                    bail!("Unterminated bencode list");
                }
                self.pos += 1;
                Ok(Bencode::List(list))
            }
            b'd' => {
                self.pos += 1;
                let mut map = BTreeMap::new();
                while self.pos < self.data.len() && self.data[self.pos] != b'e' {
                    let key = match self.parse(depth + 1)? {
                        Bencode::Bytes(kb) => kb,
                        _ => bail!("Bencode dictionary key must be bytes"),
                    };
                    let val_start = self.pos;
                    let val = self.parse(depth + 1)?;
                    let val_end = self.pos;
                    if depth == 0 && key == b"info" {
                        self.info_slice = Some((val_start, val_end));
                    }
                    map.insert(key, val);
                }
                if self.data.get(self.pos) != Some(&b'e') {
                    bail!("Unterminated bencode dict");
                }
                self.pos += 1;
                Ok(Bencode::Dict(map))
            }
            b'0'..=b'9' => {
                let colon = self.data[self.pos..]
                    .iter()
                    .position(|&x| x == b':')
                    .ok_or_else(|| anyhow!("Missing colon in bencode byte string"))?
                    + self.pos;
                let len_str = std::str::from_utf8(&self.data[self.pos..colon])?;
                let len: usize = len_str.parse()?;
                let start = colon + 1;
                let end = start.checked_add(len).ok_or_else(|| anyhow!("Bencode length overflow"))?;
                if end > self.data.len() {
                    bail!("Bencode byte string extends past EOF");
                }
                self.pos = end;
                Ok(Bencode::Bytes(self.data[start..end].to_vec()))
            }
            other => bail!("Invalid bencode token byte: 0x{other:02x}"),
        }
    }
}

fn bencode_str(val: &Bencode) -> Option<String> {
    match val {
        Bencode::Bytes(b) => Some(String::from_utf8_lossy(b).to_string()),
        _ => None,
    }
}

fn bencode_u64(val: &Bencode) -> Option<u64> {
    match val {
        Bencode::Int(v) if *v >= 0 => Some(*v as u64),
        _ => None,
    }
}

fn is_safe_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel.starts_with('/') || rel.contains(':') || rel.contains('\0') {
        return false;
    }
    Path::new(rel)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
}

pub fn parse_torrent_bytes(data: &[u8]) -> Result<TorrentInspectResult> {
    let mut parser = BencodeParser::new(data);
    let root = parser.parse(0)?;
    let root_dict = match root {
        Bencode::Dict(d) => d,
        _ => bail!("Torrent root must be a bencode dictionary"),
    };
    let (info_start, info_end) = parser
        .info_slice
        .ok_or_else(|| anyhow!("Torrent missing 'info' dictionary"))?;
    let info_hash = sha1_hex(&data[info_start..info_end]);

    let info_dict = match root_dict.get(&b"info"[..]) {
        Some(Bencode::Dict(d)) => d,
        _ => bail!("Torrent 'info' entry must be a dictionary"),
    };

    let name = info_dict
        .get(&b"name"[..])
        .and_then(bencode_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("torrent_{}", &info_hash[..8]));
    let piece_length = info_dict
        .get(&b"piece length"[..])
        .and_then(bencode_u64)
        .unwrap_or(0);

    let mut trackers = Vec::new();
    if let Some(ann) = root_dict.get(&b"announce"[..]).and_then(bencode_str) {
        if !ann.trim().is_empty() {
            trackers.push(ann.trim().to_string());
        }
    }
    if let Some(Bencode::List(tiers)) = root_dict.get(&b"announce-list"[..]) {
        for tier in tiers {
            if let Bencode::List(urls) = tier {
                for u in urls {
                    if let Some(s) = bencode_str(u) {
                        let t = s.trim().to_string();
                        if !t.is_empty() && !trackers.contains(&t) {
                            trackers.push(t);
                        }
                    }
                }
            }
        }
    }

    let mut files = Vec::new();
    let mut total_size = 0u64;

    if let Some(Bencode::List(file_list)) = info_dict.get(&b"files"[..]) {
        for (i, item) in file_list.iter().enumerate() {
            if let Bencode::Dict(fd) = item {
                let len = fd.get(&b"length"[..]).and_then(bencode_u64).unwrap_or(0);
                let mut parts = Vec::new();
                if let Some(Bencode::List(p_list)) = fd.get(&b"path"[..]) {
                    for seg in p_list {
                        if let Some(s) = bencode_str(seg) {
                            parts.push(s);
                        }
                    }
                }
                let rel = parts.join("/");
                if !is_safe_rel_path(&rel) {
                    continue;
                }
                total_size = total_size.saturating_add(len);
                files.push(TorrentFileEntry { index: i + 1, path: rel, length: len });
            }
        }
    } else {
        let len = info_dict.get(&b"length"[..]).and_then(bencode_u64).unwrap_or(0);
        total_size = len;
        files.push(TorrentFileEntry { index: 1, path: name.clone(), length: len });
    }

    Ok(TorrentInspectResult {
        kind: "torrent".into(),
        name,
        info_hash,
        total_size,
        piece_length,
        trackers,
        files,
        aria2c_available: find_aria2c().is_some(),
    })
}

pub fn parse_magnet_uri(uri: &str) -> Result<TorrentInspectResult> {
    let trimmed = uri.trim();
    let query = trimmed
        .strip_prefix("magnet:?")
        .ok_or_else(|| anyhow!("Not a valid magnet:? URI"))?;

    let mut info_hash = String::new();
    let mut name = String::new();
    let mut total_size = 0u64;
    let mut trackers = Vec::new();

    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue; };
        let val = percent_decode(&v.replace('+', " "));
        match k {
            "xt" => {
                let low = val.to_ascii_lowercase();
                if let Some(hash) = low.strip_prefix("urn:btih:") {
                    info_hash = hash.trim().to_string();
                }
            }
            "dn" => {
                if name.is_empty() && !val.trim().is_empty() {
                    name = val.trim().to_string();
                }
            }
            "xl" => {
                total_size = val.trim().parse::<u64>().unwrap_or(0);
            }
            "tr" => {
                if !val.trim().is_empty() && !trackers.contains(&val) {
                    trackers.push(val);
                }
            }
            _ => {}
        }
    }

    if info_hash.is_empty() {
        bail!("Magnet URI is missing xt=urn:btih:<hash>");
    }
    if name.is_empty() {
        name = format!("Magnet_{}", &info_hash[..info_hash.len().min(10)]);
    }

    Ok(TorrentInspectResult {
        kind: "magnet".into(),
        name,
        info_hash,
        total_size,
        piece_length: 0,
        trackers,
        files: Vec::new(),
        aria2c_available: find_aria2c().is_some(),
    })
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        bail!("Invalid Base64 length");
    }
    let val = |c: u8| -> Result<u8> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => bail!("Invalid Base64 character"),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks_exact(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}


pub fn validate_aria2_target(target: &str) -> Result<()> {
    let t = target.trim();
    if t.is_empty() || t.starts_with('-') || t.contains('\r') || t.contains('\n') || t.contains('\0') {
        bail!("Rejected unsafe BitTorrent/Magnet target argument");
    }
    Ok(())
}

pub async fn run_torrent_download(
    target_uri_or_file: &str,
    dest_dir: &Path,
    select_files: Option<&str>,
    seed_ratio: f64,
    proxy_url: &str,
    job: Arc<DownloadJob>,
) -> Result<PathBuf> {
    let aria2 = find_aria2c().ok_or_else(|| {
        anyhow!("BitTorrent engine (aria2c.exe) not found. Install in 1 command: winget install aria2.aria2")
    })?;

    let clean_dir = strip_verbatim_prefix(dest_dir);
    std::fs::create_dir_all(&clean_dir)?;

    {
        *job.media_type.lock() = "TORRENT".into();
        *job.status.lock() = "Downloading".into();
        *job.detail.lock() = "Connecting to BitTorrent DHT / peers...".into();
        *job.dest_path.lock() = clean_dir.to_string_lossy().to_string();
    }

    let mut cmd = new_hidden_cmd(&aria2);
    cmd.args([
        "--enable-dht=true",
        "--enable-peer-exchange=true",
        "--bt-enable-lpd=true",
        "--summary-interval=1",
        "--console-log-level=notice",
        "--allow-overwrite=true",
        "--file-allocation=none",
        &format!("--seed-ratio={:.2}", seed_ratio.max(0.0)),
    ]);
    if seed_ratio <= 0.0 {
        cmd.arg("--seed-time=0");
    }
    cmd.arg("--dir").arg(&clean_dir);

    if let Some(sel) = select_files.map(str::trim).filter(|s| !s.is_empty()) {
        let valid_sel = sel.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '-');
        if valid_sel {
            cmd.arg(format!("--select-file={sel}"));
        }
    }
    validate_aria2_target(target_uri_or_file)?;
    let px = proxy_url.trim();
    if !px.is_empty() {
        if px.starts_with('-') || px.contains('\r') || px.contains('\n') || px.contains('\0') {
            bail!("Invalid aria2c proxy URL");
        }
        cmd.arg("--all-proxy").arg(px);
    }
    cmd.arg("--").arg(target_uri_or_file)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| anyhow!("Failed to capture aria2c stdout"))?;
    let mut reader = BufReader::new(stdout).lines();

    while let Ok(Some(line)) = reader.next_line().await {
        if job.cancel_flag.load(Ordering::Acquire) || job.pause_flag.load(Ordering::Acquire) {
            let _ = child.kill().await;
            if job.cancel_flag.load(Ordering::Acquire) {
                return Err(anyhow!("Cancelled"));
            }
            return Err(anyhow!("Paused"));
        }

        if line.contains("DL:") || line.contains("CN:") {
            if let Some((done_b, total_b)) = parse_aria2_sizes(&line) {
                if total_b > 0 {
                    job.total_bytes.store(total_b, Ordering::Relaxed);
                }
                job.downloaded_bytes.store(done_b, Ordering::Relaxed);
                job.bytes_transferred_meter.store(done_b, Ordering::Relaxed);
            }
            if let Some(dl_bps) = parse_aria2_speed(&line) {
                job.speed_bps.store(dl_bps, Ordering::Relaxed);
                let prev = job.peak_bps.load(Ordering::Relaxed);
                if dl_bps > prev {
                    job.peak_bps.store(dl_bps, Ordering::Relaxed);
                }
            }
            if let Some(cn) = parse_aria2_connections(&line) {
                job.active_sockets.store(cn, Ordering::Relaxed);
            }
            *job.detail.lock() = format!("BitTorrent • {}", line.trim());
        }
    }

    let status = child.wait().await?;
    if !status.success() {
        bail!("BitTorrent download exited with code {:?}", status.code());
    }

    let job_name = sanitize_filename_stem(&job.filename.lock().clone());
    let candidate = clean_dir.join(&job_name);
    if candidate.exists() {
        Ok(candidate)
    } else {
        Ok(clean_dir)
    }
}

fn parse_aria2_human_bytes(tok: &str) -> Option<u64> {
    let t = tok.trim();
    let (num_str, mult) = if let Some(s) = t.strip_suffix("GiB") {
        (s, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(s) = t.strip_suffix("MiB") {
        (s, 1024.0 * 1024.0)
    } else if let Some(s) = t.strip_suffix("KiB") {
        (s, 1024.0)
    } else if let Some(s) = t.strip_suffix('B') {
        (s, 1.0)
    } else {
        return None;
    };
    let n: f64 = num_str.trim().parse().ok()?;
    Some((n * mult) as u64)
}

fn parse_aria2_sizes(line: &str) -> Option<(u64, u64)> {
    for tok in line.split_whitespace() {
        if let Some((left, rest)) = tok.split_once('/') {
            let right = rest.split('(').next().unwrap_or(rest);
            if let (Some(a), Some(b)) = (parse_aria2_human_bytes(left), parse_aria2_human_bytes(right)) {
                return Some((a, b));
            }
        }
    }
    None
}

fn parse_aria2_speed(line: &str) -> Option<u64> {
    for tok in line.split_whitespace() {
        if let Some(rest) = tok.strip_prefix("DL:") {
            let clean = rest.trim_end_matches(']');
            return parse_aria2_human_bytes(clean);
        }
    }
    None
}

fn parse_aria2_connections(line: &str) -> Option<usize> {
    for tok in line.split_whitespace() {
        if let Some(rest) = tok.strip_prefix("CN:") {
            return rest.trim_end_matches(']').parse::<usize>().ok();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_bencode_multifile_torrent_and_info_hash() {
        let raw = b"d8:announce26:http://tracker.example/ann4:infod5:filesld6:lengthi1024e4:pathl4:docs9:guide.pdfeed6:lengthi2048e4:pathl10:readme.txteee4:name10:SamplePack12:piece lengthi16384e6:pieces20:01234567890123456789ee";
        let res = parse_torrent_bytes(raw).unwrap();
        assert_eq!(res.kind, "torrent");
        assert_eq!(res.name, "SamplePack");
        assert_eq!(res.info_hash.len(), 40);
        assert_eq!(res.total_size, 3072);
        assert_eq!(res.piece_length, 16384);
        assert_eq!(res.trackers, vec!["http://tracker.example/ann"]);
        assert_eq!(res.files.len(), 2);
        assert_eq!(res.files[0].index, 1);
        assert_eq!(res.files[0].path, "docs/guide.pdf");
        assert_eq!(res.files[1].path, "readme.txt");
    }

    #[test]
    fn test_parse_magnet_uri_and_base64() {
        let m = parse_magnet_uri(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Ubuntu+24.04+ISO&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337",
        )
        .unwrap();
        assert_eq!(m.kind, "magnet");
        assert_eq!(m.name, "Ubuntu 24.04 ISO");
        assert_eq!(m.info_hash, "0123456789abcdef0123456789abcdef01234567");
        assert_eq!(m.trackers, vec!["udp://tracker.opentrackr.org:1337"]);
        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
    }

    #[test]
    fn test_validate_aria2_target_blocks_flag_injection() {
        assert!(validate_aria2_target("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567").is_ok());
        assert!(validate_aria2_target("--on-download-complete=calc.exe").is_err());
        assert!(validate_aria2_target("-x16").is_err());
    }
}
