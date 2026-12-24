use anyhow::{bail, Context, Result};
use parking_lot::RwLock;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use subtle::ConstantTimeEq;
use tokio::net::lookup_host;
use url::Url;

const RESERVED_WIN_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL",
    "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const ALLOWED_FORWARD_HEADERS: &[&str] = &[
    "user-agent",
    "referer",
    "origin",
    "cookie",
    "accept",
    "accept-language",
    "authorization",
    "sec-ch-ua",
    "sec-ch-ua-mobile",
    "sec-ch-ua-platform",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
];

pub fn verify_token(provided: &str, expected: &str) -> bool {
    let a = provided.as_bytes();
    let b = expected.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    bool::from(a.ct_eq(b))
}

pub fn generate_session_token() -> Result<String> {
    let mut raw = [0u8; 32];
    getrandom::getrandom(&mut raw).map_err(|e| anyhow::anyhow!("CSPRNG failed: {e}"))?;
    Ok(hex::encode(raw))
}

/// Validates yt-dlp format selector strings strictly (blocks CLI option/shell injection).
pub fn validate_format_id(fmt: &str) -> Result<String> {
    let trimmed = fmt.trim();
    if trimmed.is_empty() || trimmed.len() > 96 || trimmed.starts_with('-') {
        bail!("Invalid format selector");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '.' | '[' | ']' | '=' | '<' | '>'))
    {
        bail!("Disallowed characters in format selector");
    }
    Ok(trimmed.to_string())
}

/// Validates requested output container / audio format strictly.
pub fn validate_output_format(ext: &str) -> Result<String> {
    let low = ext.trim().to_ascii_lowercase();
    const ALLOWED: &[&str] = &[
        "auto", "mp4", "mkv", "webm", "mov", "avi", "flv", "ts", "m4v", "ogv", "3gp",
        "mp3", "m4a", "opus", "flac", "wav", "aac", "ogg", "alac", "aiff", "wma",
        "png", "jpg", "jpeg", "webp", "gif", "apng", "avif", "jxl", "svg", "bmp", "ico", "heic", "tiff", "tif", "psd",
        "glb", "gltf", "obj", "mtl", "fbx", "stl", "ply", "dae", "3ds", "blend", "usdz", "usd", "step", "stp", "3mf", "vrm", "hdr", "exr",
        "vtt", "srt", "ass", "ttml", "pdf", "zip", "7z", "rar", "tar", "gz", "zst", "bin",
    ];
    if ALLOWED.contains(&low.as_str()) {
        Ok(low)
    } else {
        bail!("Unsupported output format: {low}");
    }
}

/// Validates a 32-char Chromium extension ID (a-p lowercase).
pub fn validate_extension_id(id: &str) -> Result<String> {
    let clean = id.trim().to_ascii_lowercase();
    if clean.len() != 32 || !clean.chars().all(|c| ('a'..='p').contains(&c)) {
        bail!("Extension ID must be exactly 32 characters (a-p)");
    }
    Ok(clean)
}

static SSRF_HOST_CACHE: OnceLock<RwLock<HashMap<String, (Instant, bool)>>> = OnceLock::new();

fn ssrf_cache() -> &'static RwLock<HashMap<String, (Instant, bool)>> {
    SSRF_HOST_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Normalizes `webdav://` / `dav://` -> `http://` and `webdavs://` / `davs://` -> `https://`.
pub fn normalize_webdav_url(raw_url: &str) -> String {
    let t = raw_url.trim();
    let low = t.to_ascii_lowercase();
    if low.starts_with("webdavs://") {
        format!("https://{}", &t[10..])
    } else if low.starts_with("webdav://") {
        format!("http://{}", &t[9..])
    } else if low.starts_with("davs://") {
        format!("https://{}", &t[7..])
    } else if low.starts_with("dav://") {
        format!("http://{}", &t[6..])
    } else {
        t.to_string()
    }
}

pub async fn validate_url_ssrf(raw_url: &str, allow_lan: bool) -> Result<Url> {
    let normalized = normalize_webdav_url(raw_url);
    let parsed = Url::parse(&normalized).context("Invalid URL syntax")?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => bail!("Blocked unsupported URL scheme: {other}"),
    }

    let host = parsed.host_str().context("URL missing host")?;
    let port = parsed.port_or_known_default().unwrap_or(443);

    if !allow_lan {
        // Fast path: 5-minute verified public-host cache (<0.01ms)
        let cache_key = host.to_ascii_lowercase();
        if let Some((ts, is_safe)) = ssrf_cache().read().get(&cache_key).copied() {
            if ts.elapsed() < Duration::from_secs(300) {
                if !is_safe {
                    bail!("SSRF guard blocked private/internal host: {host}");
                }
                return Ok(parsed);
            }
        }

        let addrs = lookup_host((host, port))
            .await
            .context("DNS resolution failed")?;
        let mut safe = true;
        for sock in addrs {
            if is_private_or_special_ip(sock.ip()) {
                safe = false;
                break;
            }
        }

        {
            let mut w = ssrf_cache().write();
            if w.len() > 1000 {
                w.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(300));
            }
            w.insert(cache_key, (Instant::now(), safe));
        }

        if !safe {
            bail!("SSRF guard blocked private/internal IP target for host: {host}");
        }
    }
    Ok(parsed)
}

fn is_private_or_special_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_special_v4(v4),
        IpAddr::V6(v6) => is_special_v6(v6),
    }
}

fn is_special_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_unspecified()
        || (ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 64)
}

fn is_special_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_special_v4(v4);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (ip.segments()[0] & 0xfe00) == 0xfc00
        || (ip.segments()[0] & 0xffc0) == 0xfe80
}

pub fn sanitize_headers(raw: &HashMap<String, String>) -> HashMap<String, String> {
    let mut clean = HashMap::new();
    for (k, v) in raw {
        let key_lower = k.trim().to_ascii_lowercase();
        if !ALLOWED_FORWARD_HEADERS.contains(&key_lower.as_str()) {
            continue;
        }
        if v.contains('\r') || v.contains('\n') || v.contains('\0') {
            continue;
        }
        if v.len() > 8192 {
            continue;
        }
        clean.insert(key_lower, v.trim().to_string());
    }
    clean
}

/// Decodes percent-encoded URL filename segments safely into UTF-8.
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Produces a 100% Windows-safe, ASCII/Unicode-clean filename stem (eliminates [Errno 22] Invalid argument).
pub fn sanitize_filename_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(110));
    for c in raw.chars() {
        let mapped = match c {
            '/' | '\\' => '-',
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\0'..='\x1f' | '\x7f' => ' ',
            '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => ' ',
            _ if c.is_control() => ' ',
            _ => c,
        };
        if mapped == ' ' && out.ends_with(' ') {
            continue;
        }
        out.push(mapped);
        if out.chars().count() >= 105 {
            break;
        }
    }
    let mut clean = out.trim().trim_matches('.').trim().to_string();
    if clean.is_empty() {
        clean = "download".to_string();
    }
    let upper = clean.to_ascii_uppercase();
    if RESERVED_WIN_NAMES.contains(&upper.as_str()) {
        clean = format!("file_{clean}");
    }
    clean
}

pub fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Hardens untrusted filenames against path traversal, NTFS ADS, reserved device names, and overwrites.
pub fn safe_destination_path(base_dir: &Path, untrusted_name: &str, avoid_overwrite: bool) -> Result<PathBuf> {
    let decoded = percent_decode(untrusted_name);
    let raw_leaf = Path::new(&decoded)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("download.bin");

    let mut cleaned: String = raw_leaf
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
            _ => c,
        })
        .collect();

    cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        cleaned = "download.bin".to_string();
    }

    let stem_upper = Path::new(&cleaned)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    if RESERVED_WIN_NAMES.contains(&stem_upper.as_str()) {
        cleaned = format!("file_{cleaned}");
    }

    if cleaned.len() > 170 {
        let ext = Path::new(&cleaned)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        let max_stem = 170usize.saturating_sub(ext.len());
        let stem: String = cleaned.chars().take(max_stem).collect();
        cleaned = format!("{stem}{ext}");
    }

    std::fs::create_dir_all(base_dir).context("Failed to create download directory")?;
    let canon_base = std::fs::canonicalize(base_dir).context("Failed to canonicalize base dir")?;
    let mut candidate = canon_base.join(&cleaned);

    if avoid_overwrite && candidate.exists() {
        let stem = Path::new(&cleaned)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("download");
        let ext = Path::new(&cleaned)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{e}"))
            .unwrap_or_default();
        for n in 1..=9999u32 {
            let next_name = format!("{stem} ({n}){ext}");
            let next_cand = canon_base.join(&next_name);
            if !next_cand.exists() {
                candidate = next_cand;
                break;
            }
        }
    }

    if candidate.parent() != Some(canon_base.as_path()) {
        bail!("Path traversal attempt blocked");
    }
    Ok(strip_verbatim_prefix(&candidate))
}

#[cfg(target_os = "windows")]
pub fn apply_mark_of_the_web(file_path: &Path, source_url: &str) {
    let clean_path = strip_verbatim_prefix(file_path);
    let ads_path = format!("{}:Zone.Identifier", clean_path.display());
    let safe_host = Url::parse(source_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| format!("{}://{}", u.scheme(), h)))
        .unwrap_or_else(|| "about:internet".to_string());
    let content = format!("[ZoneTransfer]\r\nZoneId=3\r\nHostUrl={safe_host}\r\n");
    let _ = std::fs::write(ads_path, content);
}

#[cfg(not(target_os = "windows"))]
pub fn apply_mark_of_the_web(_file_path: &Path, _source_url: &str) {}

#[derive(Debug, Clone)]
pub enum DefenderScanResult {
    Clean,
    ThreatFound(String),
    #[allow(dead_code)]
    Skipped(String),
}

/// Runs Windows Defender MpCmdRun.exe safely and interprets its EXACT exit codes:
/// - Exit 0: No threats found (Clean)
/// - Exit 2: Actual malware threat detected (ThreatFound)
/// - Any other exit code (e.g. Defender disabled because Bitdefender/3rd-party AV is active): Skipped
static DEFENDER_PASSIVE_CACHED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "windows")]
pub async fn scan_with_defender(file_path: &Path) -> Result<DefenderScanResult> {
    if DEFENDER_PASSIVE_CACHED.load(Ordering::Relaxed) {
        return Ok(DefenderScanResult::Skipped("Third-party AV active".into()));
    }
    let defender = Path::new(r"C:\Program Files\Windows Defender\MpCmdRun.exe");
    if !defender.exists() {
        DEFENDER_PASSIVE_CACHED.store(true, Ordering::Relaxed);
        return Ok(DefenderScanResult::Skipped("Defender CLI not installed".into()));
    }
    let clean_path = strip_verbatim_prefix(file_path);
    let mut cmd = tokio::process::Command::new(defender);
    cmd.args(["-Scan", "-ScanType", "3", "-File"])
        .arg(&clean_path)
        .arg("-DisableRemediation")
        .creation_flags(0x08000000);

    let output = match tokio::time::timeout(std::time::Duration::from_secs(20), cmd.output()).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Ok(DefenderScanResult::Skipped(format!("Scanner unavailable: {e}"))),
        Err(_) => return Ok(DefenderScanResult::Skipped("Scanner timed out".into())),
    };

    let code = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    match code {
        0 => Ok(DefenderScanResult::Clean),
        2 => {
            let combined = format!("{stdout}\n{stderr}");
            let low_all = combined.to_ascii_lowercase();
            let cli_failed = low_all.contains("cmdtool: failed")
                || low_all.contains("0x80070422")
                || low_all.contains("0x80508023")
                || low_all.contains("found no threats");

            let threat_line = if cli_failed {
                None
            } else {
                combined
                    .lines()
                    .find(|l| {
                        let low = l.to_ascii_lowercase();
                        (low.contains("threat") && !low.contains("no threats"))
                            || low.contains("trojan")
                            || low.contains("malware")
                            || low.contains("virus:")
                    })
                    .map(|s| s.trim().to_string())
            };

            if let Some(detail) = threat_line {
                Ok(DefenderScanResult::ThreatFound(detail))
            } else {
                DEFENDER_PASSIVE_CACHED.store(true, Ordering::Relaxed);
                Ok(DefenderScanResult::Skipped(
                    "Defender CLI unavailable (exit 2 without threat report - third-party AV active)".into(),
                ))
            }
        }
        other => {
            DEFENDER_PASSIVE_CACHED.store(true, Ordering::Relaxed);
            Ok(DefenderScanResult::Skipped(format!(
            "Defender scan skipped (exit {other} — third-party AV active or Defender disabled)"
        )))
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub async fn scan_with_defender(_file_path: &Path) -> Result<DefenderScanResult> {
    Ok(DefenderScanResult::Skipped("Non-Windows host".into()))
}


/// Marks a newly created file as NTFS Sparse (`FSCTL_SET_SPARSE`) on Windows.
/// Eliminates the multi-second synchronous NTFS zero-fill stall when 16-32 lanes seek to high offsets!
#[cfg(target_os = "windows")]
pub fn mark_file_sparse(file: &std::fs::File) {
    use std::os::windows::io::AsRawHandle;
    const FSCTL_SET_SPARSE: u32 = 0x000900C4;
    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(
            hDevice: *mut std::ffi::c_void,
            dwIoControlCode: u32,
            lpInBuffer: *mut std::ffi::c_void,
            nInBufferSize: u32,
            lpOutBuffer: *mut std::ffi::c_void,
            nOutBufferSize: u32,
            lpBytesReturned: *mut u32,
            lpOverlapped: *mut std::ffi::c_void,
        ) -> i32;
    }
    let mut bytes_returned: u32 = 0;
    unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn mark_file_sparse(_file: &std::fs::File) {}


/// Validates a clean domain pattern (e.g. "example.com" or "cdn.site.org") for logins & host rules.
pub fn validate_domain_pattern(raw: &str) -> Result<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if let Some(rest) = s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")) {
        s = rest.to_string();
    }
    if let Some((host_part, _)) = s.split_once('/') {
        s = host_part.to_string();
    }
    if let Some((host_only, _)) = s.split_once(':') {
        s = host_only.to_string();
    }
    let clean = s.trim_matches('.').to_string();
    if clean.is_empty() || clean.len() > 253 || !clean.contains('.') {
        bail!("Enter a valid domain name (e.g. example.com)");
    }
    if !clean
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-')
    {
        bail!("Domain contains invalid characters");
    }
    Ok(clean)
}

/// Validates yt-dlp --cookies-from-browser setting strictly against known browser names.
pub fn validate_cookies_browser(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "chrome" => "chrome".into(),
        "edge" => "edge".into(),
        "brave" => "brave".into(),
        "firefox" => "firefox".into(),
        _ => String::new(),
    }
}


/// Validates a global or per-domain proxy URL.
/// Empty string = inherit/none; "direct" = explicitly bypass global proxy; otherwise http(s)/socks5(h) URL.
pub fn validate_proxy_url(raw: &str) -> Result<String> {
    let t = raw.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    if t.eq_ignore_ascii_case("direct") {
        return Ok("direct".into());
    }
    if t.len() > 256 || t.contains('\r') || t.contains('\n') || t.contains('\0') {
        bail!("Proxy URL contains invalid characters or exceeds 256 chars");
    }
    let parsed = Url::parse(t).context("Invalid proxy URL syntax (expected http://, https://, or socks5://)")?;
    match parsed.scheme() {
        "http" | "https" | "socks5" | "socks5h" => {}
        other => bail!("Unsupported proxy scheme: {other}"),
    }
    if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
        bail!("Proxy URL missing host");
    }
    Ok(t.to_string())
}

/// Resolves the effective proxy URL for a given host given global proxy & optional per-domain override.
pub fn resolve_effective_proxy(global_proxy: &str, host_proxy: &str) -> Option<String> {
    let hp = host_proxy.trim();
    if hp.eq_ignore_ascii_case("direct") {
        return None;
    }
    if !hp.is_empty() {
        return Some(hp.to_string());
    }
    let gp = global_proxy.trim();
    if !gp.is_empty() && !gp.eq_ignore_ascii_case("direct") {
        return Some(gp.to_string());
    }
    None
}

/// Validates per-host protocol override strictly ("auto", "http1", or "http2").
pub fn validate_protocol_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "http2" | "h2" => "http2".into(),
        "http1" | "h1" => "http1".into(),
        _ => "auto".into(),
    }
}

/// Parses "HH:MM" (24-hour) into minutes since midnight [0..1439].
pub fn parse_hhmm_minutes(hhmm: &str) -> Option<u16> {
    let (h_str, m_str) = hhmm.trim().split_once(':')?;
    let h: u16 = h_str.parse().ok()?;
    let m: u16 = m_str.parse().ok()?;
    if h < 24 && m < 60 {
        Some(h * 60 + m)
    } else {
        None
    }
}

/// Returns current local wall-clock time as minutes since midnight [0..1439].
#[cfg(target_os = "windows")]
pub fn local_hhmm_minutes() -> u16 {
    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe {
        GetLocalTime(&mut st);
    }
    st.w_hour * 60 + st.w_minute
}

#[cfg(not(target_os = "windows"))]
pub fn local_hhmm_minutes() -> u16 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    ((secs / 60) % 1440) as u16
}

/// Checks whether current local time falls inside `[start_hhmm, stop_hhmm)` (supports overnight windows like 23:00-07:00).

/// Returns current local day-of-week short code ("Sun", "Mon", ..., "Sat").
#[cfg(target_os = "windows")]
pub fn local_weekday_code() -> &'static str {
    #[repr(C)]
    struct SystemTimeWin {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(lp_system_time: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        w_year: 0,
        w_month: 0,
        w_day_of_week: 0,
        w_day: 0,
        w_hour: 0,
        w_minute: 0,
        w_second: 0,
        w_milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    match st.w_day_of_week {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

#[cfg(not(target_os = "windows"))]
pub fn local_weekday_code() -> &'static str {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // 1970-01-01 was Thursday (4)
    match ((secs / 86_400) + 4) % 7 {
        0 => "Sun",
        1 => "Mon",
        2 => "Tue",
        3 => "Wed",
        4 => "Thu",
        5 => "Fri",
        _ => "Sat",
    }
}

/// Normalizes a comma-separated day-of-week schedule string into canonical short names.
pub fn normalize_schedule_days(raw: &str) -> String {
    const ALL: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let mut selected: Vec<&str> = Vec::new();
    for tok in raw.split(|c: char| c == ',' || c.is_whitespace()) {
        let low = tok.trim().to_ascii_lowercase();
        let canonical = match low.as_str() {
            "mon" | "monday" => Some("Mon"),
            "tue" | "tues" | "tuesday" => Some("Tue"),
            "wed" | "wednesday" => Some("Wed"),
            "thu" | "thur" | "thurs" | "thursday" => Some("Thu"),
            "fri" | "friday" => Some("Fri"),
            "sat" | "saturday" => Some("Sat"),
            "sun" | "sunday" => Some("Sun"),
            _ => None,
        };
        if let Some(day) = canonical {
            if !selected.contains(&day) {
                selected.push(day);
            }
        }
    }
    if selected.is_empty() {
        ALL.join(",")
    } else {
        ALL.into_iter()
            .filter(|d| selected.contains(d))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Checks whether current local weekday AND time fall inside the configured schedule.
pub fn is_within_schedule_days_and_window(days_csv: &str, start_hhmm: &str, stop_hhmm: &str) -> bool {
    let norm_days = normalize_schedule_days(days_csv);
    let today = local_weekday_code();
    let day_ok = norm_days
        .split(',')
        .any(|d| d.trim().eq_ignore_ascii_case(today));
    day_ok && is_within_schedule_window(start_hhmm, stop_hhmm)
}

pub fn is_within_schedule_window(start_hhmm: &str, stop_hhmm: &str) -> bool {
    let (Some(start), Some(stop)) = (parse_hhmm_minutes(start_hhmm), parse_hhmm_minutes(stop_hhmm)) else {
        return true;
    };
    if start == stop {
        return true;
    }
    let now = local_hhmm_minutes();
    if start < stop {
        now >= start && now < stop
    } else {
        now >= start || now < stop
    }
}

/// Zero-dependency RFC 4648 Base64 encoder (used for HTTP Basic Authorization header).
pub fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i] as u32;
        let b1 = if i + 1 < input.len() { input[i + 1] as u32 } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if i + 1 < input.len() {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

/// Encrypts secret bytes using Windows DPAPI (`CryptProtectData`), bound strictly to the current Windows user.
#[cfg(target_os = "windows")]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    use std::ffi::c_void;
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }
    let mut in_vec = plaintext.to_vec();
    let in_blob = DataBlob {
        cb_data: in_vec.len() as u32,
        pb_data: in_vec.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        bail!("Windows DPAPI CryptProtectData failed");
    }
    let out = unsafe {
        std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
    };
    unsafe {
        LocalFree(out_blob.pb_data as *mut c_void);
    }
    Ok(out)
}

/// Decrypts Windows DPAPI-protected bytes (`CryptUnprotectData`).
#[cfg(target_os = "windows")]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    use std::ffi::c_void;
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt_struct: *mut c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }
    let mut in_vec = ciphertext.to_vec();
    let in_blob = DataBlob {
        cb_data: in_vec.len() as u32,
        pb_data: in_vec.as_mut_ptr(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        bail!("Windows DPAPI CryptUnprotectData failed");
    }
    let out = unsafe {
        std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
    };
    unsafe {
        LocalFree(out_blob.pb_data as *mut c_void);
    }
    Ok(out)
}

#[cfg(not(target_os = "windows"))]
pub fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>> {
    Ok(plaintext.to_vec())
}

#[cfg(not(target_os = "windows"))]
pub fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Vec<u8>> {
    Ok(ciphertext.to_vec())
}



// ==============================================================================
// PHASE A: MULTI-ALGO CHECKSUM VERIFIER (MD5 / SHA-1 / SHA-256 / SHA-512)
//          + WILDCARD ROUTING PATTERN MATCHER + TAG NORMALIZER
// ==============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChecksumAlgo {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl ChecksumAlgo {
    pub fn as_str(&self) -> &'static str {
        match self {
            ChecksumAlgo::Md5 => "MD5",
            ChecksumAlgo::Sha1 => "SHA-1",
            ChecksumAlgo::Sha256 => "SHA-256",
            ChecksumAlgo::Sha512 => "SHA-512",
        }
    }
}

impl std::fmt::Display for ChecksumAlgo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

pub fn parse_expected_checksum(raw: &str) -> Result<(ChecksumAlgo, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Expected checksum is empty");
    }
    let (explicit_algo, hex_part) = if let Some((prefix, rest)) = trimmed.split_once(':') {
        let algo = match prefix.trim().to_ascii_lowercase().replace('-', "").as_str() {
            "md5" => ChecksumAlgo::Md5,
            "sha1" => ChecksumAlgo::Sha1,
            "sha256" => ChecksumAlgo::Sha256,
            "sha512" => ChecksumAlgo::Sha512,
            other => bail!("Unsupported checksum algorithm: {other}"),
        };
        (Some(algo), rest.trim())
    } else {
        (None, trimmed)
    };

    let clean_hex: String = hex_part
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();

    if !clean_hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("Checksum must contain only hexadecimal characters");
    }

    let algo = match (explicit_algo, clean_hex.len()) {
        (Some(ChecksumAlgo::Md5), 32) | (None, 32) => ChecksumAlgo::Md5,
        (Some(ChecksumAlgo::Sha1), 40) | (None, 40) => ChecksumAlgo::Sha1,
        (Some(ChecksumAlgo::Sha256), 64) | (None, 64) => ChecksumAlgo::Sha256,
        (Some(ChecksumAlgo::Sha512), 128) | (None, 128) => ChecksumAlgo::Sha512,
        _ => bail!(
            "Invalid checksum length ({} hex chars); expected 32 (MD5), 40 (SHA-1), 64 (SHA-256), or 128 (SHA-512)",
            clean_hex.len()
        ),
    };
    Ok((algo, clean_hex))
}

pub fn verify_file_checksum(path: &Path, expected_raw: &str) -> Result<(bool, String, String)> {
    use sha2::{Digest, Sha256, Sha512};
    use std::io::Read;

    let (algo, expected_hex) = parse_expected_checksum(expected_raw)?;
    let mut f = std::fs::File::open(path).context("Failed to open file for checksum verification")?;
    let mut buf = [0u8; 65_536];

    let computed_hex = match algo {
        ChecksumAlgo::Md5 => {
            let mut h = Md5Hasher::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex::encode(h.finalize())
        }
        ChecksumAlgo::Sha1 => {
            let mut h = Sha1Hasher::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex::encode(h.finalize())
        }
        ChecksumAlgo::Sha256 => {
            let mut h = Sha256::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex::encode(h.finalize())
        }
        ChecksumAlgo::Sha512 => {
            let mut h = Sha512::new();
            loop {
                let n = f.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                h.update(&buf[..n]);
            }
            hex::encode(h.finalize())
        }
    };

    let matched = verify_token(&computed_hex, &expected_hex);
    Ok((matched, algo.as_str().to_string(), computed_hex))
}

struct Md5Hasher {
    state: [u32; 4],
    total_bits: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Md5Hasher {
    fn new() -> Self {
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476],
            total_bits: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 16] {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bits.to_le_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 16];
        for (i, w) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        const S: [u32; 64] = [
            7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
            5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20,
            4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
            6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
        ];
        const K: [u32; 64] = [
            0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
            0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
            0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
            0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
            0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
            0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
            0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
            0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
        ];
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        let [mut a, mut b, mut c, mut d] = self.state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            b = b.wrapping_add(sum.rotate_left(S[i]));
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
    }
}

struct Sha1Hasher {
    state: [u32; 5],
    total_bits: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha1Hasher {
    fn new() -> Self {
        Self {
            state: [0x6745_2301, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476, 0xc3d2_e1f0],
            total_bits: 0,
            buf: [0u8; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 20] {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 20];
        for (i, w) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&w.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = self.state;
        for i in 0..80 {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5a82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ed9_eba1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8f1b_bcdcu32),
                _ => (b ^ c ^ d, 0xca62_c1d6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(w[i]);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
    }
}


/// Computes lowercase 40-char SHA-1 hex digest in pure Rust (used for BitTorrent info_hash).
pub fn sha1_hex(data: &[u8]) -> String {
    let mut h = Sha1Hasher::new();
    h.update(data);
    hex::encode(h.finalize())
}


/// Escapes a CSV cell per RFC 4180 and neutralizes Excel/Sheets formula injection (`=`, `+`, `-`, `@`).

/// Validates filename conflict policy strictly ("rename", "overwrite", or "skip").
pub fn validate_conflict_policy(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "overwrite" | "replace" => "overwrite".into(),
        "skip" | "ignore" => "skip".into(),
        _ => "rename".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCurlRequest {
    pub url: String,
    pub headers: HashMap<String, String>,
    pub output_filename: Option<String>,
}

fn tokenize_curl_shell(raw: &str) -> Vec<String> {
    let mut normalized = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if (ch == '\\' || ch == '^') && i + 1 < chars.len() {
            let mut j = i + 1;
            if chars[j] == '\r' {
                j += 1;
            }
            if j < chars.len() && chars[j] == '\n' {
                normalized.push(' ');
                i = j + 1;
                continue;
            }
        }
        normalized.push(ch);
        i += 1;
    }

    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut cmd_double = false;
    let mut has_tok = false;
    let nchars: Vec<char> = normalized.chars().collect();
    let mut k = 0usize;

    while k < nchars.len() {
        let c = nchars[k];
        if in_single {
            if c == '\'' {
                in_single = false;
            } else {
                cur.push(c);
            }
        } else if in_double {
            if cmd_double {
                if c == '^'
                    && k + 3 < nchars.len()
                    && nchars[k + 1] == '\\'
                    && nchars[k + 2] == '^'
                    && nchars[k + 3] == '"'
                {
                    cur.push('"');
                    k += 4;
                    continue;
                }
                if c == '^' && k + 2 < nchars.len() && nchars[k + 1] == '%' && nchars[k + 2] == '^' {
                    cur.push('%');
                    k += 3;
                    continue;
                }
                if c == '^' && k + 1 < nchars.len() && nchars[k + 1] == '"' {
                    in_double = false;
                    cmd_double = false;
                    k += 2;
                    continue;
                }
                if c == '^'
                    && k + 1 < nchars.len()
                    && matches!(nchars[k + 1], '%' | '&' | '|' | '<' | '>' | '^' | '!' | '(' | ')')
                {
                    cur.push(nchars[k + 1]);
                    k += 2;
                    continue;
                }
                if c == '\\' && k + 1 < nchars.len() && matches!(nchars[k + 1], '"' | '\\') {
                    cur.push(nchars[k + 1]);
                    k += 2;
                    continue;
                }
                cur.push(c);
            } else {
                if c == '\\' && k + 1 < nchars.len() && matches!(nchars[k + 1], '"' | '\\') {
                    cur.push(nchars[k + 1]);
                    k += 2;
                    continue;
                }
                if c == '"' {
                    in_double = false;
                } else {
                    cur.push(c);
                }
            }
        } else {
            match c {
                '\'' => {
                    in_single = true;
                    has_tok = true;
                }
                '"' => {
                    in_double = true;
                    cmd_double = false;
                    has_tok = true;
                }
                '^' if k + 1 < nchars.len() => {
                    if nchars[k + 1] == '"' {
                        in_double = true;
                        cmd_double = true;
                        has_tok = true;
                    } else {
                        cur.push(nchars[k + 1]);
                        has_tok = true;
                    }
                    k += 2;
                    continue;
                }
                '\\' if k + 1 < nchars.len() => {
                    cur.push(nchars[k + 1]);
                    has_tok = true;
                    k += 2;
                    continue;
                }
                ' ' | '\t' | '\r' | '\n' => {
                    if has_tok {
                        tokens.push(std::mem::take(&mut cur));
                        has_tok = false;
                    }
                }
                _ => {
                    cur.push(c);
                    has_tok = true;
                }
            }
        }
        k += 1;
    }
    if has_tok {
        tokens.push(cur);
    }
    tokens
}

/// Parses a Chrome/Firefox/Edge "Copy as cURL" command (bash or Windows cmd) into URL + sanitized headers.
pub fn parse_curl_command(raw: &str) -> Result<ParsedCurlRequest> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Empty cURL command");
    }
    let tokens = tokenize_curl_shell(trimmed);
    let Some(first) = tokens.first() else {
        bail!("Empty cURL command");
    };
    let first_low = first.to_ascii_lowercase();
    if first_low != "curl" && first_low != "curl.exe" {
        bail!("Input does not start with 'curl'");
    }

    let mut url: Option<String> = None;
    let mut output_filename: Option<String> = None;
    let mut raw_headers: HashMap<String, String> = HashMap::new();
    let mut i = 1usize;

    while i < tokens.len() {
        let tok = tokens[i].as_str();
        match tok {
            "-H" | "--header" => {
                if let Some(hdr) = tokens.get(i + 1) {
                    if let Some((k, v)) = hdr.split_once(':') {
                        let kn = k.trim().to_ascii_lowercase();
                        let kv = v.trim().to_string();
                        if !kn.is_empty() && !kv.is_empty() {
                            raw_headers.insert(kn, kv);
                        }
                    }
                    i += 1;
                }
            }
            "-b" | "--cookie" => {
                if let Some(val) = tokens.get(i + 1) {
                    if !val.trim().is_empty() {
                        raw_headers.insert("cookie".into(), val.trim().to_string());
                    }
                    i += 1;
                }
            }
            "-e" | "--referer" => {
                if let Some(val) = tokens.get(i + 1) {
                    if !val.trim().is_empty() {
                        raw_headers.insert("referer".into(), val.trim().to_string());
                    }
                    i += 1;
                }
            }
            "-A" | "--user-agent" => {
                if let Some(val) = tokens.get(i + 1) {
                    if !val.trim().is_empty() {
                        raw_headers.insert("user-agent".into(), val.trim().to_string());
                    }
                    i += 1;
                }
            }
            "-o" | "--output" => {
                if let Some(val) = tokens.get(i + 1) {
                    let clean = val.trim();
                    if !clean.is_empty() && clean != "-" {
                        output_filename = Some(clean.to_string());
                    }
                    i += 1;
                }
            }
            "--url" => {
                if let Some(val) = tokens.get(i + 1) {
                    url = Some(val.trim().to_string());
                    i += 1;
                }
            }
            "-X" | "--request" | "-d" | "--data" | "--data-raw" | "--data-binary"
            | "--data-urlencode" | "-u" | "--user" | "-x" | "--proxy" | "--connect-timeout"
            | "-m" | "--max-time" | "--retry" => {
                i += 1;
            }
            other if !other.starts_with('-') => {
                let low = other.to_ascii_lowercase();
                if url.is_none()
                    && (low.starts_with("http://") || low.starts_with("https://") || low.starts_with("ftp://"))
                {
                    url = Some(other.trim().to_string());
                }
            }
            _ => {}
        }
        i += 1;
    }

    let final_url = url.ok_or_else(|| anyhow::anyhow!("No http(s)/ftp URL found inside cURL command"))?;
    let clean_headers = sanitize_headers(&raw_headers);
    Ok(ParsedCurlRequest {
        url: final_url,
        headers: clean_headers,
        output_filename,
    })
}


/// Parses a Netscape HTTP Cookie File (`cookies.txt`, used by yt-dlp/curl/browsers)
/// into a map of normalized domain -> `(cookie_count, "name=value; ...")`, filtering expired entries.
pub fn parse_netscape_cookies_txt(raw: &str, now_unix: u64) -> HashMap<String, (usize, String)> {
    let mut by_domain: HashMap<String, Vec<(String, String)>> = HashMap::new();
    for raw_line in raw.lines() {
        let mut line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#HttpOnly_") {
            line = rest.trim();
        } else if line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = cols[0]
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let expiry: u64 = cols[4].trim().parse().unwrap_or(0);
        let name = cols[5].trim();
        let value = cols[6].trim();
        if domain.is_empty() || name.is_empty() || name.contains('\r') || value.contains('\r') {
            continue;
        }
        if expiry > 0 && now_unix > 0 && expiry < now_unix {
            continue;
        }
        let list = by_domain.entry(domain).or_default();
        if let Some(slot) = list.iter_mut().find(|(k, _)| k == name) {
            slot.1 = value.to_string();
        } else {
            list.push((name.to_string(), value.to_string()));
        }
    }

    let mut out = HashMap::new();
    for (dom, pairs) in by_domain {
        let count = pairs.len();
        let joined = pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        if !joined.is_empty() && joined.len() <= 8192 {
            out.insert(dom, (count, joined));
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEf2Entry {
    pub url: String,
    pub headers: HashMap<String, String>,
    pub description: Option<String>,
}

/// Parses an Internet Download Manager (`.ef2`) exported download list into URLs + sanitized headers.
pub fn parse_idm_ef2(raw: &str) -> Vec<ParsedEf2Entry> {
    let mut entries = Vec::new();
    let mut in_block = false;
    let mut cur_url: Option<String> = None;
    let mut cur_headers: HashMap<String, String> = HashMap::new();
    let mut cur_desc: Option<String> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line == "<" {
            in_block = true;
            cur_url = None;
            cur_headers.clear();
            cur_desc = None;
            continue;
        }
        if line == ">" {
            if in_block {
                if let Some(u) = cur_url.take() {
                    entries.push(ParsedEf2Entry {
                        url: u,
                        headers: sanitize_headers(&cur_headers),
                        description: cur_desc.take(),
                    });
                }
            }
            in_block = false;
            cur_headers.clear();
            continue;
        }
        if !in_block || line.is_empty() {
            continue;
        }
        if cur_url.is_none() {
            let low = line.to_ascii_lowercase();
            if low.starts_with("http://") || low.starts_with("https://") || low.starts_with("ftp://") {
                cur_url = Some(line.to_string());
                continue;
            }
        }
        if let Some((k, v)) = line.split_once(':') {
            let kn = k.trim().to_ascii_lowercase();
            let kv = v.trim().to_string();
            if kv.is_empty() {
                continue;
            }
            match kn.as_str() {
                "cookie" | "referer" | "user-agent" | "origin" | "authorization" | "accept" | "accept-language" => {
                    cur_headers.insert(kn, kv);
                }
                "description" => {
                    cur_desc = Some(kv);
                }
                _ => {}
            }
        }
    }
    entries
}


#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestChecksumEntry {
    pub filename: String,
    pub checksum: String,
}

/// Parses standard GNU (`hash  filename` / `hash *filename`) and BSD (`SHA256 (filename) = hash`)
/// checksum manifest files (`SHA256SUMS`, `MD5SUMS`, `SHA512SUMS`, `SHA1SUMS`).
pub fn parse_checksum_manifest(raw: &str) -> Vec<ManifestChecksumEntry> {
    let mut out = Vec::new();
    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((left, right)) = line.split_once(" = ") {
            if let (Some(lp), Some(rp)) = (left.find('('), left.rfind(')')) {
                if lp < rp {
                    let algo_hint = left[..lp].trim();
                    let fname = left[lp + 1..rp].trim();
                    let hash_cand = if algo_hint.is_empty() {
                        right.trim().to_string()
                    } else {
                        format!("{algo_hint}:{}", right.trim())
                    };
                    if let Ok((algo, hex_val)) = parse_expected_checksum(&hash_cand) {
                        let leaf = Path::new(fname)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or(fname)
                            .trim();
                        if !leaf.is_empty() {
                            out.push(ManifestChecksumEntry {
                                filename: leaf.to_string(),
                                checksum: format!("{}:{hex_val}", algo.as_str()),
                            });
                            continue;
                        }
                    }
                }
            }
        }
        let mut parts = line.splitn(2, |c: char| c.is_ascii_whitespace());
        let Some(first) = parts.next() else { continue; };
        let Some(rest) = parts.next() else { continue; };
        if let Ok((algo, hex_val)) = parse_expected_checksum(first.trim()) {
            let fname = rest.trim().trim_start_matches('*').trim();
            let leaf = Path::new(fname)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(fname)
                .trim();
            if !leaf.is_empty() {
                out.push(ManifestChecksumEntry {
                    filename: leaf.to_string(),
                    checksum: format!("{}:{hex_val}", algo.as_str()),
                });
            }
        }
    }
    out
}

/// Formats download items into Internet Download Manager (`.ef2`) export format (strips Authorization).
pub fn format_idm_ef2(items: &[(String, HashMap<String, String>, Option<String>)]) -> String {
    let mut out = String::new();
    for (url, headers, desc) in items {
        let u = url.trim();
        if u.is_empty() {
            continue;
        }
        out.push_str("<\r\n");
        out.push_str(u);
        out.push_str("\r\n");
        for (k, label) in [("cookie", "cookie"), ("referer", "referer"), ("user-agent", "User-Agent")] {
            if let Some(v) = headers.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                if !v.contains('\r') && !v.contains('\n') {
                    out.push_str(&format!("{label}: {v}\r\n"));
                }
            }
        }
        if let Some(d) = desc.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let clean_d = d.replace(['\r', '\n'], " ");
            out.push_str(&format!("description: {clean_d}\r\n"));
        }
        out.push_str(">\r\n");
    }
    out
}


/// Sanitizes a named queue identifier into a safe lowercase slug ("main", "overnight", "media-4k").
pub fn sanitize_queue_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            out.push(ch);
        } else if ch.is_ascii_whitespace() && !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let trimmed = out.trim_matches(|c| c == '-' || c == '_').to_string();
    if trimmed.is_empty() {
        "main".into()
    } else {
        trimmed
    }
}


/// Validates yt-dlp SponsorBlock mode strictly ("none", "mark", or "remove").
pub fn validate_sponsorblock_mode(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mark" => "mark".into(),
        "remove" => "remove".into(),
        _ => "none".into(),
    }
}

fn parse_semver_tuple(raw: &str) -> Option<(u32, u32, u32)> {
    let cleaned = raw
        .trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .trim();
    let mut parts = cleaned.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Returns true iff `candidate` is strictly newer than `current` (SemVer major.minor.patch).
pub fn is_newer_semver(current: &str, candidate: &str) -> bool {
    match (parse_semver_tuple(current), parse_semver_tuple(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn escape_csv_field(raw: &str) -> String {
    let sanitized = match raw.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{raw}"),
        _ => raw.to_string(),
    };
    if sanitized.contains(',') || sanitized.contains('"') || sanitized.contains('\n') || sanitized.contains('\r') {
        format!("\"{}\"", sanitized.replace('"', "\"\""))
    } else {
        sanitized
    }
}

pub fn normalize_tags(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        for piece in item.split(|c: char| c == ',' || c.is_whitespace()) {
            let clean: String = piece
                .trim()
                .trim_start_matches('#')
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .map(|c| c.to_ascii_lowercase())
                .take(28)
                .collect();
            if !clean.is_empty() && !out.contains(&clean) {
                out.push(clean);
                if out.len() >= 12 {
                    return out;
                }
            }
        }
    }
    out
}

pub fn matches_routing_pattern(pattern: &str, text: &str) -> bool {
    let hay = text.trim().to_ascii_lowercase();
    if hay.is_empty() {
        return false;
    }
    for alt in pattern.split(|c| c == '|' || c == ',') {
        let p = alt.trim().to_ascii_lowercase();
        if p.is_empty() {
            continue;
        }
        let has_wild = p.contains('*') || p.contains('?');
        let has_start = p.starts_with('^');
        let has_end = p.ends_with('$');
        let core = p.trim_start_matches('^').trim_end_matches('$');
        if core.is_empty() {
            continue;
        }
        if !has_wild && !has_start && !has_end {
            if hay.contains(core) {
                return true;
            }
        } else if !has_wild {
            let ok = match (has_start, has_end) {
                (true, true) => hay == core,
                (true, false) => hay.starts_with(core),
                (false, true) => hay.ends_with(core),
                (false, false) => hay.contains(core),
            };
            if ok {
                return true;
            }
        } else {
            let full_pat = format!(
                "{}{}{}",
                if has_start { "" } else if core.starts_with('*') { "" } else { "*" },
                core,
                if has_end { "" } else if core.ends_with('*') { "" } else { "*" }
            );
            if glob_match(&full_pat, &hay) {
                return true;
            }
        }
    }
    false
}

fn glob_match(pat: &str, text: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}


pub fn check_ip_ssrf(ip: std::net::IpAddr, allow_lan: bool) -> Result<()> {
    if !allow_lan && is_private_or_special_ip(ip) {
        bail!("SSRF guard blocked private/internal IP: {ip}");
    }
    Ok(())
}

pub async fn validate_ftp_ssrf(raw_url: &str, allow_lan: bool) -> Result<Url> {
    let parsed = Url::parse(raw_url).context("Invalid FTP URL syntax")?;
    if parsed.scheme() != "ftp" {
        bail!("Expected ftp:// URL scheme, got {}", parsed.scheme());
    }
    let host = parsed.host_str().context("FTP URL missing host")?;
    let port = parsed.port().unwrap_or(21);
    if !allow_lan {
        let addrs = lookup_host((host, port))
            .await
            .context("FTP DNS resolution failed")?;
        for sock in addrs {
            check_ip_ssrf(sock.ip(), false)?;
        }
    }
    Ok(parsed)
}

#[cfg(target_os = "windows")]
pub fn get_free_disk_bytes(target_path: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    let clean = strip_verbatim_prefix(target_path);
    let mut probe = if clean.is_dir() {
        clean.clone()
    } else {
        clean.parent().map(|p| p.to_path_buf()).unwrap_or(clean)
    };
    while !probe.exists() {
        let Some(p) = probe.parent() else { break; };
        probe = p.to_path_buf();
    }
    let mut wide: Vec<u16> = probe.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    if ok != 0 {
        Some(avail)
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
pub fn get_free_disk_bytes(_target_path: &Path) -> Option<u64> {
    None
}

pub fn check_disk_space_available(
    target_path: &Path,
    required_bytes: u64,
    min_reserve_mb: u64,
) -> Result<()> {
    if required_bytes == 0 || min_reserve_mb == 0 {
        return Ok(());
    }
    let Some(free_bytes) = get_free_disk_bytes(target_path) else {
        return Ok(());
    };
    let reserve_bytes = min_reserve_mb.saturating_mul(1024 * 1024);
    let needed = required_bytes.saturating_add(reserve_bytes);
    if free_bytes < needed {
        let need_gb = needed as f64 / 1_073_741_824.0;
        let free_gb = free_bytes as f64 / 1_073_741_824.0;
        bail!(
            "Insufficient disk space: need {need_gb:.2} GB (incl. {min_reserve_mb} MB reserve), only {free_gb:.2} GB free"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_base64_encode_rfc4648() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"user:pass"), "dXNlcjpwYXNz");
    }

    #[test]
    fn test_validators() {
        assert_eq!(validate_domain_pattern("https://Files.Example.COM/path").unwrap(), "files.example.com");
        assert!(validate_domain_pattern("localhost").is_err());
        assert!(validate_extension_id("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_ok());
        assert!(validate_extension_id("invalid-ext-id").is_err());
        assert!(validate_format_id("137+bestaudio[ext=m4a]").is_ok());
        assert!(validate_format_id("--exec rm -rf").is_err());
        assert_eq!(parse_hhmm_minutes("07:30"), Some(450));
        assert_eq!(parse_hhmm_minutes("25:00"), None);
    }

    #[test]
    fn test_sanitize_and_safe_path_traversal() {
        assert_eq!(sanitize_filename_stem("CON"), "file_CON");
        assert_eq!(sanitize_filename_stem("Hello: World? *Test*"), "Hello World Test");
        let tmp = std::env::temp_dir().join("hyperpull_unit_test_dir");
        let safe = safe_destination_path(&tmp, "../../evil/../../CON.txt", false).unwrap();
        assert_eq!(safe.file_name().unwrap().to_str().unwrap(), "file_CON.txt");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_dpapi_roundtrip() {
        let secret = b"HyperPull_DPAPI_Test_Secret_2026!";
        let enc = dpapi_protect(secret).unwrap();
        let dec = dpapi_unprotect(&enc).unwrap();
        assert_eq!(dec, secret);
    }

    #[test]
    fn test_md5_and_sha1_rfc_vectors() {
        let mut m1 = Md5Hasher::new();
        m1.update(b"");
        assert_eq!(hex::encode(m1.finalize()), "d41d8cd98f00b204e9800998ecf8427e");

        let mut m2 = Md5Hasher::new();
        m2.update(b"message digest");
        assert_eq!(hex::encode(m2.finalize()), "f96b697d7cb7938d525a2f31aaf161d0");

        let mut s1 = Sha1Hasher::new();
        s1.update(b"abc");
        assert_eq!(hex::encode(s1.finalize()), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn test_checksum_parse_and_file_verify() {
        let tmp = std::env::temp_dir().join(format!("hp_chk_{}.bin", std::process::id()));
        std::fs::write(&tmp, b"abc").unwrap();

        let (ok_md5, algo_md5, _) = verify_file_checksum(&tmp, "900150983cd24fb0d6963f7d28e17f72").unwrap();
        assert!(ok_md5 && algo_md5 == "MD5");

        let (ok_s1, algo_s1, _) = verify_file_checksum(&tmp, "sha1:a9993e364706816aba3e25717850c26c9cd0d89d").unwrap();
        assert!(ok_s1 && algo_s1 == "SHA-1");

        let (ok_s256, algo_s256, _) = verify_file_checksum(
            &tmp,
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        )
        .unwrap();
        assert!(ok_s256 && algo_s256 == "SHA-256");

        let (bad, _, _) = verify_file_checksum(&tmp, "00000000000000000000000000000000").unwrap();
        assert!(!bad);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_routing_pattern_matcher_and_tags() {
        assert!(matches_routing_pattern("*.iso|*.img", "ubuntu-24.04.iso"));
        assert!(!matches_routing_pattern("*.iso|*.img", "archive.zip"));
        assert!(matches_routing_pattern("*1080p*", "Movie_1080p_HEVC.mp4"));
        assert!(matches_routing_pattern("^https://cdn.", "https://cdn.example.com/a.mp4"));
        assert!(!matches_routing_pattern("^https://cdn.", "https://other.com/cdn.mp4"));

        let tags = normalize_tags(&["#Work, 4K".into(), "work".into(), "linux-iso!".into()]);
        assert_eq!(tags, vec!["work", "4k", "linux-iso"]);
    }

    #[test]
    fn test_disk_space_guard_check() {
        let tmp = std::env::temp_dir();
        assert!(check_disk_space_available(&tmp, u64::MAX / 2, 0).is_ok());
        assert!(check_disk_space_available(&tmp, 1024, 1).is_ok());
        #[cfg(target_os = "windows")]
        assert!(check_disk_space_available(&tmp, 1024 * 1024 * 1024 * 1024 * 1024, 512).is_err());
    }

    #[test]
    fn test_validate_protocol_mode_auto_h1_h2() {
        assert_eq!(validate_protocol_mode("auto"), "auto");
        assert_eq!(validate_protocol_mode("HTTP2"), "http2");
        assert_eq!(validate_protocol_mode("h2"), "http2");
        assert_eq!(validate_protocol_mode("http1"), "http1");
        assert_eq!(validate_protocol_mode("h1"), "http1");
        assert_eq!(validate_protocol_mode("unknown"), "auto");
    }

    #[test]
    fn test_validate_and_resolve_per_domain_proxy() {
        assert_eq!(validate_proxy_url("").unwrap(), "");
        assert_eq!(validate_proxy_url("DIRECT").unwrap(), "direct");
        assert_eq!(
            validate_proxy_url("socks5://127.0.0.1:1080").unwrap(),
            "socks5://127.0.0.1:1080"
        );
        assert!(validate_proxy_url("ftp://bad-proxy.local:21").is_err());

        assert_eq!(resolve_effective_proxy("http://global:8080", "direct"), None);
        assert_eq!(
            resolve_effective_proxy("http://global:8080", "socks5://127.0.0.1:9050").as_deref(),
            Some("socks5://127.0.0.1:9050")
        );
        assert_eq!(
            resolve_effective_proxy("http://global:8080", "").as_deref(),
            Some("http://global:8080")
        );
    }

    #[test]
    fn test_escape_csv_field_rfc4180_and_formula_guard() {
        assert_eq!(escape_csv_field("cdn.example.com"), "cdn.example.com");
        assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape_csv_field("=cmd|' /C calc'!A0"), "'=cmd|' /C calc'!A0");
        assert_eq!(escape_csv_field("+1+1"), "'+1+1");
        assert_eq!(escape_csv_field("@SUM(A1:A2)"), "'@SUM(A1:A2)");
    }

    #[test]
    fn test_normalize_schedule_days_and_window() {
        assert_eq!(normalize_schedule_days("fri, mon, wed, mon"), "Mon,Wed,Fri");
        assert_eq!(normalize_schedule_days(""), "Mon,Tue,Wed,Thu,Fri,Sat,Sun");
        assert!(is_within_schedule_days_and_window("Mon,Tue,Wed,Thu,Fri,Sat,Sun", "00:00", "23:59"));
    }

    #[test]
    fn test_validate_conflict_policy() {
        assert_eq!(validate_conflict_policy("rename"), "rename");
        assert_eq!(validate_conflict_policy("OVERWRITE"), "overwrite");
        assert_eq!(validate_conflict_policy("replace"), "overwrite");
        assert_eq!(validate_conflict_policy("skip"), "skip");
        assert_eq!(validate_conflict_policy("bogus"), "rename");
    }

    #[test]
    fn test_parse_curl_command_bash_and_cmd() {
        let bash_curl = "curl 'https://cdn.example.org/file.mp4?sig=abc123' \\\n  -H 'referer: https://www.example.org/watch' \\\n  -H 'accept-language: en-US,en;q=0.9' \\\n  -b 'sid=fresh_tok' \\\n  -A 'Mozilla/5.0 Test' \\\n  -o 'clip.mp4' --compressed";
        let parsed = parse_curl_command(bash_curl).unwrap();
        assert_eq!(parsed.url, "https://cdn.example.org/file.mp4?sig=abc123");
        assert_eq!(parsed.output_filename.as_deref(), Some("clip.mp4"));
        assert_eq!(parsed.headers.get("referer").map(String::as_str), Some("https://www.example.org/watch"));
        assert_eq!(parsed.headers.get("cookie").map(String::as_str), Some("sid=fresh_tok"));
        assert_eq!(parsed.headers.get("user-agent").map(String::as_str), Some("Mozilla/5.0 Test"));

        let cmd_curl = "curl.exe ^\"https://files.example.net/doc.pdf^\" ^\n  -H ^\"Cookie: a=1; b=2^\"";
        let parsed2 = parse_curl_command(cmd_curl).unwrap();
        assert_eq!(parsed2.url, "https://files.example.net/doc.pdf");
        assert_eq!(parsed2.headers.get("cookie").map(String::as_str), Some("a=1; b=2"));

        let cmd_full = "curl ^\"https://cdn.example.net/video.mp4?a=1^&b=2^%^3D3^\" ^\r\n  -H ^\"sec-ch-ua: ^\\^\"Chromium^\\^\";v=^\\^\"145^\\^\"^\" ^\r\n  -b ^\"sid=xyz^\"";
        let parsed3 = parse_curl_command(cmd_full).unwrap();
        assert_eq!(parsed3.url, "https://cdn.example.net/video.mp4?a=1&b=2%3D3");
        assert_eq!(parsed3.headers.get("sec-ch-ua").map(String::as_str), Some(r#""Chromium";v="145""#));
        assert_eq!(parsed3.headers.get("cookie").map(String::as_str), Some("sid=xyz"));

        assert!(parse_curl_command("https://cdn.example.org/file.mp4").is_err());
    }

    #[test]
    fn test_parse_netscape_cookies_txt_filters_expired_and_httponly() {
        let raw = "# Netscape HTTP Cookie File\n\
#HttpOnly_.example.com\tTRUE\t/\tTRUE\t2000000000\tsid\tabc123\n\
.example.com\tTRUE\t/\tFALSE\t0\ttheme\tdark\n\
.example.com\tTRUE\t/\tFALSE\t100\told_tok\texpired_val\n\
cdn.media.org\tFALSE\t/\tTRUE\t2000000000\tkey\txyz\n";
        let map = parse_netscape_cookies_txt(raw, 1_700_000_000);
        assert_eq!(map.len(), 2);
        let (cnt, val) = map.get("example.com").unwrap();
        assert_eq!(*cnt, 2);
        assert!(val.contains("sid=abc123"));
        assert!(val.contains("theme=dark"));
        assert!(!val.contains("old_tok"));
        assert_eq!(map.get("cdn.media.org").unwrap().1, "key=xyz");
    }

    #[test]
    fn test_parse_idm_ef2_batch_blocks() {
        let ef2 = "<\r\nhttps://cdn.example.org/movie.mp4\r\ncookie: sid=fresh1\r\nreferer: https://example.org/watch\r\nUser-Agent: Mozilla/5.0 IDM\r\ndescription: Holiday Clip\r\n>\r\n<\r\nftp://files.example.net/pub/iso.zip\r\n>\r\n";
        let items = parse_idm_ef2(ef2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].url, "https://cdn.example.org/movie.mp4");
        assert_eq!(items[0].headers.get("cookie").map(String::as_str), Some("sid=fresh1"));
        assert_eq!(items[0].headers.get("referer").map(String::as_str), Some("https://example.org/watch"));
        assert_eq!(items[0].description.as_deref(), Some("Holiday Clip"));
        assert_eq!(items[1].url, "ftp://files.example.net/pub/iso.zip");
    }

    #[test]
    fn test_parse_checksum_manifest_gnu_and_bsd() {
        let manifest = "# Release hashes\n\
ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  ./dist/app_v10.zip\n\
900150983cd24fb0d6963f7d28e17f72 *readme.pdf\n\
SHA256 (archive.tar.gz) = ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n";
        let entries = parse_checksum_manifest(manifest);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].filename, "app_v10.zip");
        assert!(entries[0].checksum.starts_with("SHA-256:"));
        assert_eq!(entries[1].filename, "readme.pdf");
        assert!(entries[1].checksum.starts_with("MD5:"));
        assert_eq!(entries[2].filename, "archive.tar.gz");
        assert!(entries[2].checksum.starts_with("SHA-256:"));
    }

    #[test]
    fn test_format_and_parse_idm_ef2_roundtrip() {
        let mut h = HashMap::new();
        h.insert("referer".into(), "https://example.org/page".into());
        h.insert("cookie".into(), "sid=tok42".into());
        h.insert("authorization".into(), "Basic secret_must_not_export".into());
        let ef2 = format_idm_ef2(&[(
            "https://cdn.example.org/video.mp4".into(),
            h,
            Some("Test Video".into()),
        )]);
        assert!(!ef2.contains("secret_must_not_export"));
        let parsed = parse_idm_ef2(&ef2);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].url, "https://cdn.example.org/video.mp4");
        assert_eq!(parsed[0].headers.get("cookie").map(String::as_str), Some("sid=tok42"));
        assert_eq!(parsed[0].description.as_deref(), Some("Test Video"));
    }

    #[test]
    fn test_sanitize_queue_id() {
        assert_eq!(sanitize_queue_id("Overnight 4K!"), "overnight-4k");
        assert_eq!(sanitize_queue_id("  MAIN "), "main");
        assert_eq!(sanitize_queue_id("media_queue"), "media_queue");
        assert_eq!(sanitize_queue_id("!!!"), "main");
    }

    #[test]
    fn test_normalize_webdav_url_schemes() {
        assert_eq!(normalize_webdav_url("webdavs://nas.local/files/a.mp4"), "https://nas.local/files/a.mp4");
        assert_eq!(normalize_webdav_url("WEBDAV://nas.local:8080/share/"), "http://nas.local:8080/share/");
        assert_eq!(normalize_webdav_url("davs://cloud.example.org/dav/"), "https://cloud.example.org/dav/");
        assert_eq!(normalize_webdav_url("dav://192.168.1.5/pub/"), "http://192.168.1.5/pub/");
        assert_eq!(normalize_webdav_url("https://example.org/x.zip"), "https://example.org/x.zip");
    }

    #[test]
    fn test_validate_sponsorblock_mode() {
        assert_eq!(validate_sponsorblock_mode("mark"), "mark");
        assert_eq!(validate_sponsorblock_mode("REMOVE"), "remove");
        assert_eq!(validate_sponsorblock_mode("none"), "none");
        assert_eq!(validate_sponsorblock_mode("invalid"), "none");
    }

    #[test]
    fn test_is_newer_semver() {
        assert!(is_newer_semver("11.0.0", "v11.0.1"));
        assert!(is_newer_semver("11.0.0", "11.1.0"));
        assert!(is_newer_semver("10.7.1", "v11.0.0"));
        assert!(!is_newer_semver("11.0.0", "v11.0.0"));
        assert!(!is_newer_semver("11.0.0", "10.9.9"));
        assert!(!is_newer_semver("11.0.0", "not-a-version"));
    }
}
