use crate::db::{AppSettings, Database, HostRule, PersistedJob, PersistedSegment};
use crate::extractor::{
    download_via_extractor, get_cached_stream_pair, is_webpage_video_site, probe_via_extractor,
    CachedStreamPair, DiscoveredFormat, ProbeResponse, YtDlpMediaOpts,
};
use crate::activity_log::activity_log;
use crate::archive_extract::{extract_archive_safe, is_extractable_archive};
use crate::ftp_client::download_ftp_file;
use crate::hooks::spawn_post_download_hooks;
use crate::media_convert::{convert_audio_file, convert_ts_to_mp4, mux_dash_streams};
use crate::security::{
    apply_mark_of_the_web, check_disk_space_available, dpapi_unprotect, is_within_schedule_window,
    mark_file_sparse,
    percent_decode, safe_destination_path, sanitize_filename_stem,
    sanitize_headers, scan_with_defender, validate_url_ssrf, verify_file_checksum,
    DefenderScanResult,
};
use crate::stream_dash::{download_dash_stream, probe_dash_variants};
use crate::stream_hls::{download_hls_stream, probe_hls_variants};
use crate::torrent::run_torrent_download;
use anyhow::{anyhow, Context, Result};
use bytes::{Bytes, BytesMut};
use futures_util::StreamExt;
use parking_lot::{Mutex, RwLock};
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, ACCEPT_RANGES,
    CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, COOKIE, ETAG, LAST_MODIFIED,
    RANGE, REFERER, RETRY_AFTER, SET_COOKIE,
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinSet;

const MIN_STEAL_BYTES: u64 = 256 * 1024;      // 256 KB micro-tail bisection -> zero slow-tail drag
const LANE_COALESCE_BYTES: usize = 512 * 1024; // 512 KB per-lane write coalescing (32x fewer Win32 syscalls & AV hooks!)
const WRITE_BUF_SIZE: usize = 2 * 1024 * 1024; // 2 MB single-stream sequential write buffer
const DISK_QUEUE_CHUNKS: usize = 256;          // 256 x 512 KB = 128 MB non-blocking write-behind RAM buffer
const MAX_RETRIES_PER_LANE: u32 = 8;
const STALL_CHUNK_TIMEOUT_SECS: u64 = 7;      // Drop & recover any stalled socket in 7s (not 30s!)

const SEG_WAITING: u8 = 0;
const SEG_CONNECTING: u8 = 1;
const SEG_RECEIVING: u8 = 2;
const SEG_DONE: u8 = 3;
const SEG_YIELDED: u8 = 4;
const SEG_STALLED: u8 = 5;
const SEG_PAUSED: u8 = 6;

fn seg_state_label(code: u8) -> String {
    match code {
        SEG_CONNECTING => "Connecting".into(),
        SEG_RECEIVING => "Receiving".into(),
        SEG_DONE => "Done".into(),
        SEG_YIELDED => "Yielded".into(),
        SEG_STALLED => "Stalled".into(),
        SEG_PAUSED => "Paused".into(),
        _ => "Waiting".into(),
    }
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}


// ==============================================================================
// ADAPTIVE PER-HOST RATE-LIMIT GOVERNOR (ANTI-429 / ANTI-BAN IDM PARITY)
// ==============================================================================
#[derive(Debug, Clone)]
struct HostThrottleEntry {
    max_safe_lanes: usize,
    cooldown_until_ms: u64,
    consecutive_429: u32,
    updated_at_ms: u64,
    prefer_h2: bool,
    h2_reason: String,
    h2_until_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostGovernorSnapshot {
    pub host: String,
    pub max_safe_lanes: usize,
    pub prefer_h2: bool,
    pub h2_reason: String,
    pub cooldown_remaining_secs: u64,
    pub consecutive_429: u32,
}

pub struct HostRateGovernor {
    hosts: RwLock<HashMap<String, HostThrottleEntry>>,
}

static GLOBAL_HOST_GOVERNOR: OnceLock<HostRateGovernor> = OnceLock::new();

pub fn host_governor() -> &'static HostRateGovernor {
    GLOBAL_HOST_GOVERNOR.get_or_init(HostRateGovernor::new)
}

// ==============================================================================
// PHASE G: LIVE GLOBAL SPEED CAP (HOT-SWITCHABLE DAY/NIGHT BANDWIDTH SCHEDULE)
// ==============================================================================
static GLOBAL_SPEED_CAP_BPS: AtomicU64 = AtomicU64::new(0);

pub fn set_live_global_speed_cap_bps(bps: u64) {
    GLOBAL_SPEED_CAP_BPS.store(bps, Ordering::Relaxed);
}

pub fn live_global_speed_cap_bps() -> u64 {
    GLOBAL_SPEED_CAP_BPS.load(Ordering::Relaxed)
}

/// Evaluates whether the scheduled alternate bandwidth cap is active right now.
/// Returns `(effective_cap_bps, is_alt_window_active, active_mbps)`.
pub fn compute_active_speed_cap(settings: &AppSettings) -> (u64, bool, f64) {
    let in_alt = settings.alt_speed_enabled
        && is_within_schedule_window(&settings.alt_speed_start, &settings.alt_speed_stop);
    let mbps = if in_alt {
        settings.alt_speed_limit_mbps.max(0.0)
    } else {
        settings.speed_limit_mbps.max(0.0)
    };
    let bps = if mbps.is_finite() && mbps > 0.0 {
        (mbps * 1_048_576.0) as u64
    } else {
        0
    };
    (bps, in_alt, mbps)
}

/// Pure helper for combining static/live global cap & per-job cap cleanly across active sockets.
pub fn combine_effective_lane_cap(live_global_bps: u64, job_cap_bps: u64, active_sockets: usize) -> u64 {
    let n = active_sockets.max(1) as u64;
    let g_lane = if live_global_bps > 0 {
        (live_global_bps / n).max(16 * 1024)
    } else {
        0
    };
    let j_lane = if job_cap_bps > 0 {
        (job_cap_bps / n).max(8 * 1024)
    } else {
        0
    };
    match (g_lane, j_lane) {
        (0, b) => b,
        (a, 0) => a,
        (a, b) => a.min(b),
    }
}

// ==============================================================================
// PHASE G: BUILT-IN DIAGNOSTIC CONNECTION TESTER (H1 vs H2 / WAF / PROXY / RANGE)
// ==============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticProbeStep {
    pub protocol_label: String,
    pub ok: bool,
    pub status_code: u16,
    pub latency_ms: u64,
    pub negotiated_version: String,
    pub supports_ranges: bool,
    pub content_length: u64,
    pub content_type: String,
    pub final_url: String,
    pub challenge_hint: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConnectionDiagnosticReport {
    pub url: String,
    pub host: String,
    pub ssrf_ok: bool,
    pub ssrf_message: String,
    pub matched_rule_domain: Option<String>,
    pub effective_protocol_mode: String,
    pub effective_proxy: String,
    pub connect_delay_ms: u64,
    pub governor_max_lanes: usize,
    pub governor_prefer_h2: bool,
    pub h1_probe: Option<DiagnosticProbeStep>,
    pub h2_probe: Option<DiagnosticProbeStep>,
    pub recommendation: String,
}

async fn run_single_diag_probe(
    client: &Client,
    protocol_label: &str,
    url: &str,
    headers: &HeaderMap,
) -> DiagnosticProbeStep {
    let t0 = Instant::now();
    let res = tokio::time::timeout(
        Duration::from_secs(12),
        client
            .get(url)
            .headers(headers.clone())
            .header(RANGE, "bytes=0-0")
            .send(),
    )
    .await;

    let latency_ms = t0.elapsed().as_millis().max(1) as u64;
    match res {
        Ok(Ok(resp)) => {
            let status = resp.status();
            let negotiated = match resp.version() {
                reqwest::Version::HTTP_2 => "HTTP/2",
                reqwest::Version::HTTP_11 => "HTTP/1.1",
                reqwest::Version::HTTP_10 => "HTTP/1.0",
                reqwest::Version::HTTP_3 => "HTTP/3",
                _ => "HTTP",
            }
            .to_string();
            let challenge_hint = detect_block_or_challenge(status, resp.headers());
            let info = extract_probe_info(&resp);
            DiagnosticProbeStep {
                protocol_label: protocol_label.into(),
                ok: status.is_success(),
                status_code: status.as_u16(),
                latency_ms,
                negotiated_version: negotiated,
                supports_ranges: info.supports_ranges,
                content_length: info.total_size,
                content_type: info.content_type,
                final_url: info.final_url.unwrap_or_else(|| url.to_string()),
                challenge_hint,
                error: if status.is_success() {
                    None
                } else {
                    Some(format!("HTTP {}", status))
                },
            }
        }
        Ok(Err(e)) => DiagnosticProbeStep {
            protocol_label: protocol_label.into(),
            ok: false,
            status_code: 0,
            latency_ms,
            negotiated_version: "Failed".into(),
            supports_ranges: false,
            content_length: 0,
            content_type: String::new(),
            final_url: url.to_string(),
            challenge_hint: None,
            error: Some(e.to_string()),
        },
        Err(_) => DiagnosticProbeStep {
            protocol_label: protocol_label.into(),
            ok: false,
            status_code: 0,
            latency_ms,
            negotiated_version: "Timeout".into(),
            supports_ranges: false,
            content_length: 0,
            content_type: String::new(),
            final_url: url.to_string(),
            challenge_hint: None,
            error: Some("Timed out after 12s".into()),
        },
    }
}

pub fn summarize_diagnostic_recommendation(
    h1: &DiagnosticProbeStep,
    h2: &DiagnosticProbeStep,
) -> String {
    if !h1.ok && h2.ok {
        return format!(
            "HTTP/1.1 blocked ({}) while HTTP/2 browser profile succeeded ({} in {} ms) — Auto H2 Fallback handles this host automatically!",
            h1.challenge_hint.as_deref().unwrap_or(h1.error.as_deref().unwrap_or("blocked")),
            h2.status_code,
            h2.latency_ms
        );
    }
    if h1.ok && h2.ok {
        if h1.supports_ranges {
            return format!(
                "Healthy on both HTTP/1.1 ({} ms) and HTTP/2 ({} ms) with Byte-Range support — full Turbo-TCP multi-socket acceleration ready.",
                h1.latency_ms, h2.latency_ms
            );
        }
        return "Server reachable on HTTP/1.1 & HTTP/2, but does not advertise Range support — will download cleanly on 1 resilient socket.".into();
    }
    if h1.status_code == 429 || h2.status_code == 429 {
        return "Host returned HTTP 429 Too Many Requests — add a Per-Host Rule with 2-4 max lanes and 250 ms connect delay.".into();
    }
    if h1.challenge_hint.is_some() || h2.challenge_hint.is_some() {
        return "WAF / anti-bot challenge detected on both HTTP/1.1 and HTTP/2 — start the download from your browser extension (so fresh cookies transfer) or use Capture Refresh Link.".into();
    }
    "Connection failed on both HTTP/1.1 and HTTP/2 — verify the URL, proxy settings, or network firewall.".into()
}

pub async fn diagnose_url_connection(
    client_h1: &Client,
    client_h2: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
    matched_rule: Option<&HostRule>,
    effective_proxy: Option<&str>,
) -> ConnectionDiagnosticReport {
    let trimmed = raw_url.trim().to_string();
    let host = extract_host_from_url(&trimmed);
    let matched_rule_domain = matched_rule.map(|r| r.domain.clone());
    let effective_protocol_mode = matched_rule
        .map(|r| r.protocol.clone())
        .unwrap_or_else(|| "auto".into());
    let connect_delay_ms = matched_rule.map(|r| r.connect_delay_ms).unwrap_or(0);
    let proxy_label = effective_proxy
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Direct".into());
    let gov_lanes = host_governor().effective_lanes(&host, 64);
    let gov_h2 = host_governor().should_prefer_h2(&host);

    let validated = match validate_url_ssrf(&trimmed, allow_lan).await {
        Ok(u) => u,
        Err(e) => {
            return ConnectionDiagnosticReport {
                url: trimmed,
                host,
                ssrf_ok: false,
                ssrf_message: format!("Blocked by SSRF / URL guard: {e}"),
                matched_rule_domain,
                effective_protocol_mode,
                effective_proxy: proxy_label,
                connect_delay_ms,
                governor_max_lanes: gov_lanes,
                governor_prefer_h2: gov_h2,
                h1_probe: None,
                h2_probe: None,
                recommendation: "URL failed SSRF or syntax validation. Enable 'Allow LAN' in Settings only if targeting a trusted local device.".into(),
            };
        }
    };

    let h1_headers = build_header_map(raw_headers);
    let mut h2_headers = h1_headers.clone();
    let cat = infer_category_from_url_or_name(validated.as_str());
    apply_browser_profile_headers(&mut h2_headers, validated.as_str(), cat);

    let (h1_probe, h2_probe) = tokio::join!(
        run_single_diag_probe(client_h1, "HTTP/1.1", validated.as_str(), &h1_headers),
        run_single_diag_probe(client_h2, "HTTP/2 (Browser Profile)", validated.as_str(), &h2_headers),
    );
    let recommendation = summarize_diagnostic_recommendation(&h1_probe, &h2_probe);

    ConnectionDiagnosticReport {
        url: validated.to_string(),
        host,
        ssrf_ok: true,
        ssrf_message: "Passed DNS & SSRF validation".into(),
        matched_rule_domain,
        effective_protocol_mode,
        effective_proxy: proxy_label,
        connect_delay_ms,
        governor_max_lanes: gov_lanes,
        governor_prefer_h2: gov_h2,
        h1_probe: Some(h1_probe),
        h2_probe: Some(h2_probe),
        recommendation,
    }
}


impl HostRateGovernor {
    pub fn new() -> Self {
        Self {
            hosts: RwLock::new(HashMap::new()),
        }
    }

    /// Returns the safe concurrent lane ceiling for `host` (auto-expires after 10 minutes).
    pub fn effective_lanes(&self, host: &str, requested: usize) -> usize {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return requested.clamp(1, 64);
        }
        let now = now_epoch_ms();
        let guard = self.hosts.read();
        if let Some(entry) = guard.get(&key) {
            if now.saturating_sub(entry.updated_at_ms) < 600_000 {
                return requested.min(entry.max_safe_lanes).max(1);
            }
        }
        requested.clamp(1, 64)
    }

    /// Returns true if `host` is currently rate-limited or restricted to <= 2 lanes (used by queue fairness).
    pub fn is_host_constrained(&self, host: &str) -> bool {
        let key = host.trim().to_ascii_lowercase();
        let now = now_epoch_ms();
        let guard = self.hosts.read();
        if let Some(entry) = guard.get(&key) {
            if now.saturating_sub(entry.updated_at_ms) < 600_000 {
                return entry.cooldown_until_ms > now || entry.max_safe_lanes <= 2;
            }
        }
        false
    }

    /// Records a 429/503 hit, halves safe concurrency (down to 1), and computes shared cooldown wait.
    pub fn record_rate_limit(
        &self,
        host: &str,
        retry_after_secs: Option<u64>,
        active_sockets_now: usize,
    ) -> Duration {
        let key = host.trim().to_ascii_lowercase();
        let now = now_epoch_ms();
        let mut guard = self.hosts.write();
        let entry = guard.entry(key).or_insert(HostThrottleEntry {
            max_safe_lanes: 16,
            cooldown_until_ms: 0,
            consecutive_429: 0,
            updated_at_ms: now,
            prefer_h2: false,
            h2_reason: String::new(),
            h2_until_ms: 0,
        });

        entry.consecutive_429 = entry.consecutive_429.saturating_add(1);
        entry.updated_at_ms = now;

        // Immediately dial down concurrency to what the server actually accepts!
        let next_cap = if active_sockets_now >= 2 {
            active_sockets_now.min(entry.max_safe_lanes)
        } else if entry.max_safe_lanes > 4 {
            entry.max_safe_lanes / 2
        } else if entry.max_safe_lanes > 1 {
            entry.max_safe_lanes - 1
        } else {
            1
        };
        entry.max_safe_lanes = next_cap.max(1);

        let wait_ms = if let Some(ra) = retry_after_secs {
            (ra.clamp(1, 25)) * 1000
        } else {
            // Smooth escalating backoff: 1.5s -> 3s -> 6s -> 10s -> 15s
            match entry.consecutive_429 {
                1 => 1500,
                2 => 3000,
                3 => 6000,
                4 => 10_000,
                _ => 15_000,
            }
        };
        let target_until = now.saturating_add(wait_ms);
        if target_until > entry.cooldown_until_ms {
            entry.cooldown_until_ms = target_until;
        }
        Duration::from_millis(entry.cooldown_until_ms.saturating_sub(now).min(25_000))
    }

    /// Resets consecutive 429 counter on a healthy 200/206 response.
    pub fn record_success(&self, host: &str) {
        let key = host.trim().to_ascii_lowercase();
        let mut guard = self.hosts.write();
        if let Some(entry) = guard.get_mut(&key) {
            entry.consecutive_429 = 0;
            entry.updated_at_ms = now_epoch_ms();
        }
    }

    /// Returns remaining shared cooldown wait duration for `host` (if any).
    pub fn remaining_cooldown(&self, host: &str) -> Duration {
        let key = host.trim().to_ascii_lowercase();
        let now = now_epoch_ms();
        let guard = self.hosts.read();
        if let Some(entry) = guard.get(&key) {
            if entry.cooldown_until_ms > now {
                return Duration::from_millis((entry.cooldown_until_ms - now).min(25_000));
            }
        }
        Duration::ZERO
    }

    pub fn mark_prefer_h2(&self, host: &str, reason: &str) -> bool {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let now = now_epoch_ms();
        let mut guard = self.hosts.write();
        let entry = guard.entry(key).or_insert(HostThrottleEntry {
            max_safe_lanes: 4,
            cooldown_until_ms: 0,
            consecutive_429: 0,
            updated_at_ms: now,
            prefer_h2: false,
            h2_reason: String::new(),
            h2_until_ms: 0,
        });
        let was_active = entry.prefer_h2 && entry.h2_until_ms > now;
        entry.prefer_h2 = true;
        entry.h2_reason = reason.chars().take(60).collect();
        entry.h2_until_ms = now.saturating_add(1_800_000);
        entry.updated_at_ms = now;
        !was_active
    }

    pub fn should_prefer_h2(&self, host: &str) -> bool {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let now = now_epoch_ms();
        let guard = self.hosts.read();
        if let Some(entry) = guard.get(&key) {
            return entry.prefer_h2 && entry.h2_until_ms > now;
        }
        false
    }

    pub fn snapshots(&self) -> Vec<HostGovernorSnapshot> {
        let now = now_epoch_ms();
        let mut guard = self.hosts.write();
        guard.retain(|_, e| {
            now.saturating_sub(e.updated_at_ms) < 600_000 || (e.prefer_h2 && e.h2_until_ms > now)
        });
        let mut out: Vec<HostGovernorSnapshot> = guard
            .iter()
            .map(|(h, e)| {
                let h2_on = e.prefer_h2 && e.h2_until_ms > now;
                let cd_ms = e.cooldown_until_ms.saturating_sub(now);
                HostGovernorSnapshot {
                    host: h.clone(),
                    max_safe_lanes: e.max_safe_lanes,
                    prefer_h2: h2_on,
                    h2_reason: if h2_on { e.h2_reason.clone() } else { String::new() },
                    cooldown_remaining_secs: if cd_ms > 0 { (cd_ms + 999) / 1000 } else { 0 },
                    consecutive_429: e.consecutive_429,
                }
            })
            .collect();
        out.sort_by(|a, b| a.host.cmp(&b.host));
        out
    }

    /// Clears cooldown and consecutive 429 count for a single host (e.g. after manual Refresh Address).
    pub fn clear_cooldown(&self, host: &str) {
        let key = host.trim().to_ascii_lowercase();
        let mut guard = self.hosts.write();
        if let Some(entry) = guard.get_mut(&key) {
            entry.cooldown_until_ms = 0;
            entry.consecutive_429 = 0;
            entry.updated_at_ms = now_epoch_ms();
        }
    }

    pub fn clear_all(&self) {
        self.hosts.write().clear();
    }
}

pub fn detect_block_or_challenge(status: reqwest::StatusCode, headers: &HeaderMap) -> Option<String> {
    let cf_mitigated = headers
        .get("cf-mitigated")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let server = headers
        .get("server")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let has_cf_ray = headers.contains_key("cf-ray");
    let has_sucuri = headers.contains_key("x-sucuri-id");
    let has_datadome = headers.contains_key("x-datadome");

    if cf_mitigated.contains("challenge") {
        return Some("Cloudflare challenge".into());
    }
    if status == reqwest::StatusCode::FORBIDDEN || status.as_u16() == 503 {
        if has_datadome {
            return Some("DataDome challenge".into());
        }
        if has_sucuri {
            return Some("Sucuri WAF".into());
        }
        if server.contains("ddos-guard") {
            return Some("DDoS-Guard".into());
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            if server.contains("cloudflare") || has_cf_ray {
                return Some("Cloudflare HTTP 403".into());
            }
            return Some("HTTP 403 Forbidden".into());
        }
    }
    None
}

pub fn is_403_error_text(msg: &str) -> bool {
    let low = msg.to_ascii_lowercase();
    low.contains("http 403")
        || low.contains("403 forbidden")
        || low.contains("cloudflare challenge")
        || low.contains("ddos-guard")
        || low.contains("sucuri waf")
        || low.contains("datadome challenge")
}

fn registrable_tail(host: &str) -> String {
    let lower = host.trim().to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        lower
    }
}

pub fn apply_browser_profile_headers(headers: &mut HeaderMap, target_url: &str, category: &str) {
    let accept_val = match category {
        "Video" => "video/webm,video/ogg,video/*;q=0.9,application/ogg;q=0.7,audio/*;q=0.6,*/*;q=0.5",
        "Audio" => "audio/webm,audio/ogg,audio/wav,audio/*;q=0.9,*/*;q=0.5",
        "Images" => "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
        "Documents" => "text/html,application/xhtml+xml,application/xml;q=0.9,application/pdf,*/*;q=0.8",
        _ => "*/*",
    };
    let should_upgrade_accept = headers
        .get(ACCEPT)
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "*/*")
        .unwrap_or(true);
    if should_upgrade_accept && accept_val != "*/*" {
        headers.insert(ACCEPT, HeaderValue::from_static(accept_val));
    }
    if !headers.contains_key(ACCEPT_LANGUAGE) {
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    }
    if !headers.contains_key("sec-ch-ua") {
        headers.insert(
            HeaderName::from_static("sec-ch-ua"),
            HeaderValue::from_static(r#""Chromium";v="145", "Not:A-Brand";v="24", "Google Chrome";v="145""#),
        );
    }
    if !headers.contains_key("sec-ch-ua-mobile") {
        headers.insert(HeaderName::from_static("sec-ch-ua-mobile"), HeaderValue::from_static("?0"));
    }
    if !headers.contains_key("sec-ch-ua-platform") {
        headers.insert(HeaderName::from_static("sec-ch-ua-platform"), HeaderValue::from_static(r#""Windows""#));
    }

    let (dest, mode) = match category {
        "Video" => ("video", "no-cors"),
        "Audio" => ("audio", "no-cors"),
        "Images" => ("image", "no-cors"),
        "Documents" => ("document", "navigate"),
        _ => ("empty", "cors"),
    };
    if !headers.contains_key("sec-fetch-dest") {
        headers.insert(HeaderName::from_static("sec-fetch-dest"), HeaderValue::from_static(dest));
    }
    if !headers.contains_key("sec-fetch-mode") {
        headers.insert(HeaderName::from_static("sec-fetch-mode"), HeaderValue::from_static(mode));
    }
    if !headers.contains_key("sec-fetch-site") {
        let site = if let Some(ref_str) = headers.get(REFERER).and_then(|v| v.to_str().ok()) {
            let t_host = extract_host_from_url(target_url);
            let r_host = extract_host_from_url(ref_str);
            if !t_host.is_empty() && t_host == r_host {
                "same-origin"
            } else if !t_host.is_empty() && !r_host.is_empty() && registrable_tail(&t_host) == registrable_tail(&r_host) {
                "same-site"
            } else {
                "cross-site"
            }
        } else {
            "none"
        };
        headers.insert(HeaderName::from_static("sec-fetch-site"), HeaderValue::from_static(site));
    }
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
}

pub fn parse_retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(secs.clamp(1, 25));
    }
    None
}

fn extract_host_from_url(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_ascii_lowercase()))
        .unwrap_or_default()
}

pub fn merge_set_cookies(headers: &mut HeaderMap, set_cookies: &[String]) {
    if set_cookies.is_empty() {
        return;
    }
    let mut pairs: Vec<(String, String)> = Vec::new();
    if let Some(existing) = headers.get(COOKIE).and_then(|v| v.to_str().ok()) {
        for part in existing.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                pairs.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    for raw_sc in set_cookies {
        let first = raw_sc.split(';').next().unwrap_or("").trim();
        if let Some((k, v)) = first.split_once('=') {
            let kn = k.trim().to_string();
            let kv = v.trim().to_string();
            if let Some(slot) = pairs.iter_mut().find(|(ek, _)| ek == &kn) {
                slot.1 = kv;
            } else if !kn.is_empty() {
                pairs.push((kn, kv));
            }
        }
    }
    if !pairs.is_empty() {
        let joined = pairs
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        if let Ok(hv) = HeaderValue::from_str(&joined) {
            headers.insert(COOKIE, hv);
        }
    }
}

async fn sleep_interruptible(dur: Duration, job: &DownloadJob) {
    let mut rem_ms = dur.as_millis() as u64;
    while rem_ms > 0 {
        if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
            break;
        }
        let step = rem_ms.min(200);
        tokio::time::sleep(Duration::from_millis(step)).await;
        rem_ms -= step;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    pub filename: Option<String>,
    pub page_title: Option<String>,
    pub category: Option<String>,
    pub headers: Option<HashMap<String, String>>,
    pub max_connections: Option<usize>,
    pub incognito: Option<bool>,
    pub quality: Option<String>,
    pub format_id: Option<String>,
    pub output_format: Option<String>,
    pub audio_url: Option<String>,
    pub known_size: Option<u64>,
    pub known_mime: Option<String>,
    pub sequential: Option<bool>,
    pub expected_checksum: Option<String>,
    pub tags: Option<Vec<String>>,
    pub custom_save_dir: Option<String>,
    pub mirrors: Option<Vec<String>>,
    pub torrent_select_files: Option<String>,
    pub force_duplicate: Option<bool>,
    pub priority: Option<u8>,
    pub queue_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SegmentSnapshot {
    pub lane_id: usize,
    pub start: u64,
    pub current: u64,
    pub end: u64,
    pub active: bool,
    pub speed_bps: u64,
    pub state: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct JobSnapshot {
    pub id: String,
    pub created_at: u64,
    pub url: String,
    pub filename: String,
    pub dest_path: String,
    pub host: String,
    pub category: String,
    pub media_type: String,
    pub incognito: bool,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub peak_bps: u64,
    pub speed_limit_bps: u64,
    pub active_sockets: usize,
    pub dispatch_ms: u64,
    pub status: String,
    pub detail: String,
    pub sha256: Option<String>,
    pub expected_checksum: Option<String>,
    pub checksum_status: String,
    pub sequential: bool,
    pub tags: Vec<String>,
    pub mirrors: Vec<String>,
    pub is_live_dvr: bool,
    pub protocol_used: String,
    pub h2_fallback_active: bool,
    pub priority: u8,
    pub queue_order: i64,
    pub queue_id: String,
    pub retry_count: u32,
    pub next_retry_at_ms: u64,
    pub max_connections: usize,
    pub segments: Vec<SegmentSnapshot>,
}

pub struct SharedSegment {
    pub lane_id: usize,
    pub start: u64,
    pub current: AtomicU64,
    pub end: AtomicU64,
    pub active: AtomicBool,
    pub last_byte_ms: AtomicU64,
    pub speed_bps: AtomicU64,
    pub state_code: AtomicU8,
}

pub struct DownloadJob {
    pub id: String,
    pub created_at: u64,
    pub url: Mutex<String>,
    pub filename: Mutex<String>,
    pub page_title: Option<String>,
    pub dest_path: Mutex<String>,
    pub host: String,
    pub category: String,
    pub quality: String,
    pub format_id: Option<String>,
    pub output_format: Option<String>,
    pub audio_url: Option<String>,
    pub known_size: Option<u64>,
    pub known_mime: Option<String>,
    pub dispatch_ms: AtomicU64,
    pub media_type: Mutex<String>,
    pub incognito: bool,
    pub headers: Mutex<HashMap<String, String>>,
    pub max_connections: AtomicUsize,
    pub sequential: AtomicBool,
    pub expected_checksum: Mutex<Option<String>>,
    pub checksum_status: Mutex<String>,
    pub tags: Mutex<Vec<String>>,
    pub custom_save_dir: Mutex<Option<String>>,
    pub mirrors: Mutex<Vec<String>>,
    pub torrent_select_files: Option<String>,
    pub is_live_dvr: AtomicBool,
    pub stop_dvr_flag: AtomicBool,
    pub protocol_used: Mutex<String>,
    pub h2_fallback_active: AtomicBool,
    pub priority: AtomicU8,
    pub queue_order: AtomicI64,
    pub queue_id: Mutex<String>,
    pub retry_count: AtomicU32,
    pub next_retry_at_ms: AtomicU64,
    pub lanes_notify: Arc<Notify>,
    pub total_bytes: AtomicU64,
    pub downloaded_bytes: AtomicU64,
    pub bytes_transferred_meter: AtomicU64,
    pub speed_bps: AtomicU64,
    pub peak_bps: AtomicU64,
    pub speed_limit_bps: AtomicU64,
    pub active_sockets: AtomicUsize,
    pub status: Mutex<String>,
    pub detail: Mutex<String>,
    pub etag: Mutex<Option<String>>,
    pub last_modified: Mutex<Option<String>>,
    pub sha256: Mutex<Option<String>>,
    pub pause_flag: AtomicBool,
    pub cancel_flag: AtomicBool,
    pub running: AtomicBool,
    pub segments: Mutex<Vec<Arc<SharedSegment>>>,
}

impl DownloadJob {
    pub fn from_persisted(p: PersistedJob) -> Arc<Self> {
        let segs: Vec<Arc<SharedSegment>> = p
            .segments
            .into_iter()
            .map(|s| {
                Arc::new(SharedSegment {
                    lane_id: s.lane_id,
                    start: s.start,
                    current: AtomicU64::new(s.current),
                    end: AtomicU64::new(s.end),
                    active: AtomicBool::new(false),
                    last_byte_ms: AtomicU64::new(0),
                    speed_bps: AtomicU64::new(0),
                    state_code: AtomicU8::new(if s.current > s.end { SEG_DONE } else { SEG_PAUSED }),
                })
            })
            .collect();

        Arc::new(Self {
            id: p.id,
            created_at: 0,
            url: Mutex::new(p.url),
            filename: Mutex::new(p.filename),
            page_title: None,
            dest_path: Mutex::new(p.dest_path),
            host: p.host,
            category: p.category,
            quality: "best".to_string(),
            format_id: p.format_id,
            output_format: p.output_format,
            audio_url: None,
            known_size: None,
            known_mime: None,
            dispatch_ms: AtomicU64::new(0),
            media_type: Mutex::new(p.media_type),
            incognito: false,
            headers: Mutex::new(p.headers),
            max_connections: AtomicUsize::new(p.max_connections.clamp(1, 64)),
            sequential: AtomicBool::new(p.sequential),
            expected_checksum: Mutex::new(p.expected_checksum),
            checksum_status: Mutex::new(p.checksum_status),
            tags: Mutex::new(p.tags),
            custom_save_dir: Mutex::new(p.custom_save_dir),
            mirrors: Mutex::new(p.mirrors),
            torrent_select_files: None,
            is_live_dvr: AtomicBool::new(false),
            stop_dvr_flag: AtomicBool::new(false),
            protocol_used: Mutex::new("HTTP/1.1".into()),
            h2_fallback_active: AtomicBool::new(false),
            priority: AtomicU8::new(p.priority.min(2)),
            queue_order: AtomicI64::new(p.queue_order),
            queue_id: Mutex::new(if p.queue_id.trim().is_empty() { "main".into() } else { p.queue_id }),
            retry_count: AtomicU32::new(0),
            next_retry_at_ms: AtomicU64::new(0),
            lanes_notify: Arc::new(Notify::new()),
            total_bytes: AtomicU64::new(p.total_bytes),
            downloaded_bytes: AtomicU64::new(p.downloaded_bytes),
            bytes_transferred_meter: AtomicU64::new(p.downloaded_bytes),
            speed_bps: AtomicU64::new(0),
            peak_bps: AtomicU64::new(0),
            speed_limit_bps: AtomicU64::new(0),
            active_sockets: AtomicUsize::new(0),
            status: Mutex::new(p.status),
            detail: Mutex::new(String::new()),
            etag: Mutex::new(p.etag),
            last_modified: Mutex::new(p.last_modified),
            sha256: Mutex::new(p.sha256),
            pause_flag: AtomicBool::new(false),
            cancel_flag: AtomicBool::new(false),
            running: AtomicBool::new(false),
            segments: Mutex::new(segs),
        })
    }

    pub fn to_persisted(&self) -> PersistedJob {
        let segs: Vec<PersistedSegment> = self
            .segments
            .lock()
            .iter()
            .map(|s| PersistedSegment {
                lane_id: s.lane_id,
                start: s.start,
                current: s.current.load(Ordering::Acquire),
                end: s.end.load(Ordering::Acquire),
            })
            .collect();

        PersistedJob {
            id: self.id.clone(),
            url: self.url.lock().clone(),
            filename: self.filename.lock().clone(),
            dest_path: self.dest_path.lock().clone(),
            host: self.host.clone(),
            category: self.category.clone(),
            total_bytes: self.total_bytes.load(Ordering::Relaxed),
            downloaded_bytes: self.downloaded_bytes.load(Ordering::Relaxed),
            status: self.status.lock().clone(),
            etag: self.etag.lock().clone(),
            last_modified: self.last_modified.lock().clone(),
            sha256: self.sha256.lock().clone(),
            max_connections: self.max_connections.load(Ordering::Relaxed),
            media_type: self.media_type.lock().clone(),
            format_id: self.format_id.clone(),
            output_format: self.output_format.clone(),
            sequential: self.sequential.load(Ordering::Relaxed),
            expected_checksum: self.expected_checksum.lock().clone(),
            checksum_status: self.checksum_status.lock().clone(),
            tags: self.tags.lock().clone(),
            custom_save_dir: self.custom_save_dir.lock().clone(),
            mirrors: self.mirrors.lock().clone(),
            priority: self.priority.load(Ordering::Relaxed).min(2),
            queue_order: self.queue_order.load(Ordering::Relaxed),
            queue_id: self.queue_id.lock().clone(),
            headers: self.headers.lock().clone(),
            segments: segs,
        }
    }

    pub fn snapshot(&self) -> JobSnapshot {
        let segs = self.segments.lock();
        JobSnapshot {
            id: self.id.clone(),
            created_at: self.created_at,
            url: self.url.lock().clone(),
            filename: self.filename.lock().clone(),
            dest_path: self.dest_path.lock().clone(),
            host: self.host.clone(),
            category: self.category.clone(),
            media_type: self.media_type.lock().clone(),
            incognito: self.incognito,
            total_bytes: self.total_bytes.load(Ordering::Relaxed),
            downloaded_bytes: self.downloaded_bytes.load(Ordering::Relaxed),
            speed_bps: self.speed_bps.load(Ordering::Relaxed),
            peak_bps: self.peak_bps.load(Ordering::Relaxed),
            speed_limit_bps: self.speed_limit_bps.load(Ordering::Relaxed),
            active_sockets: self.active_sockets.load(Ordering::Relaxed),
            dispatch_ms: self.dispatch_ms.load(Ordering::Relaxed),
            status: self.status.lock().clone(),
            detail: self.detail.lock().clone(),
            sha256: self.sha256.lock().clone(),
            expected_checksum: self.expected_checksum.lock().clone(),
            checksum_status: self.checksum_status.lock().clone(),
            sequential: self.sequential.load(Ordering::Relaxed),
            tags: self.tags.lock().clone(),
            mirrors: self.mirrors.lock().clone(),
            is_live_dvr: self.is_live_dvr.load(Ordering::Relaxed),
            protocol_used: self.protocol_used.lock().clone(),
            h2_fallback_active: self.h2_fallback_active.load(Ordering::Relaxed),
            priority: self.priority.load(Ordering::Relaxed).min(2),
            queue_order: self.queue_order.load(Ordering::Relaxed),
            queue_id: self.queue_id.lock().clone(),
            retry_count: self.retry_count.load(Ordering::Relaxed),
            next_retry_at_ms: self.next_retry_at_ms.load(Ordering::Relaxed),
            max_connections: self.max_connections.load(Ordering::Relaxed),
            segments: segs
                .iter()
                .map(|s| {
                    let cur = s.current.load(Ordering::Relaxed);
                    let end = s.end.load(Ordering::Relaxed);
                    let active = s.active.load(Ordering::Relaxed);
                    let raw_state = s.state_code.load(Ordering::Relaxed);
                    let effective_state = if cur > end { SEG_DONE } else { raw_state };
                    let spd = if active { s.speed_bps.load(Ordering::Relaxed) } else { 0 };
                    SegmentSnapshot {
                        lane_id: s.lane_id,
                        start: s.start,
                        current: cur,
                        end,
                        active,
                        speed_bps: spd,
                        state: seg_state_label(effective_state),
                    }
                })
                .collect(),
        }
    }
}

/// Builds a TRUE MULTI-SOCKET HTTP/1.1 download client:
/// Forces every concurrent lane onto its OWN independent TCP socket (N x cwnd, N x server limit_rate buckets,
/// zero HTTP/2 single-socket multiplexing collapse & zero TCP head-of-line blocking!).
pub fn build_high_speed_client(proxy_url: Option<&str>) -> Result<Client> {
    let mut builder = Client::builder()
        .use_rustls_tls()
        .http1_only()
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(128)
        .pool_idle_timeout(Duration::from_secs(90))
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36");

    if let Some(px) = proxy_url {
        if !px.trim().is_empty() {
            builder = builder.proxy(reqwest::Proxy::all(px.trim())?);
        }
    }
    Ok(builder.build()?)
}


/// Builds an HTTP/2-enabled client with large 4 MB/16 MB BDP windows for hosts configured with HTTP/2 override.
pub fn build_http2_client(proxy_url: Option<&str>) -> Result<Client> {
    let mut builder = Client::builder()
        .use_rustls_tls()
        .http2_adaptive_window(true)
        .http2_initial_stream_window_size(8 * 1024 * 1024u32)
        .http2_initial_connection_window_size(32 * 1024 * 1024u32)
        .http2_keep_alive_interval(Duration::from_secs(20))
        .http2_keep_alive_while_idle(false)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .pool_max_idle_per_host(64)
        .pool_idle_timeout(Duration::from_secs(90))
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/145.0.0.0 Safari/537.36");

    if let Some(px) = proxy_url {
        if !px.trim().is_empty() {
            builder = builder.proxy(reqwest::Proxy::all(px.trim())?);
        }
    }
    Ok(builder.build()?)
}

pub(crate) fn build_header_map(raw: &HashMap<String, String>) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (k, v) in sanitize_headers(raw) {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(&v),
        ) {
            map.insert(name, val);
        }
    }
    if !map.contains_key(ACCEPT) {
        map.insert(ACCEPT, HeaderValue::from_static("*/*"));
    }
    if !map.contains_key(ACCEPT_LANGUAGE) {
        map.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    }
    // Always request raw uncompressed identity bytes so CDNs/Nginx use zero-copy kernel sendfile()!
    map.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    map
}

// ==============================================================================
// DEDICATED NON-BLOCKING ASYNC DISK WRITER (ZERO BLOCKING SYSCALLS ON TOKIO!)
// ==============================================================================
struct DiskWriter {
    tx: Option<mpsc::Sender<(u64, Bytes)>>,
    handle: Option<std::thread::JoinHandle<Result<()>>>,
}

impl DiskWriter {
    fn open(path: &Path) -> Result<Self> {
        let mut file = OpenOptions::new()
            .create(true)
            .write(true)
            .open(path)
            .context("Failed to open destination file for async disk writer")?;

        let (tx, mut rx) = mpsc::channel::<(u64, Bytes)>(DISK_QUEUE_CHUNKS);
        let handle = std::thread::Builder::new()
            .name("hp-disk-writer".into())
            .spawn(move || -> Result<()> {
                while let Some((offset, data)) = rx.blocking_recv() {
                    write_all_at(&file, offset, &data)?;
                }
                file.flush().ok();
                Ok(())
            })
            .context("Failed to spawn dedicated disk writer thread")?;

        Ok(Self {
            tx: Some(tx),
            handle: Some(handle),
        })
    }

    fn sender(&self) -> mpsc::Sender<(u64, Bytes)> {
        self.tx.as_ref().expect("disk writer active").clone()
    }

    async fn finish(mut self) -> Result<()> {
        // Close sender so disk thread drains remaining queued buffers and exits cleanly
        self.tx.take();
        if let Some(h) = self.handle.take() {
            tokio::task::spawn_blocking(move || h.join())
                .await
                .map_err(|e| anyhow!("Disk writer task join error: {e}"))?
                .map_err(|_| anyhow!("Disk writer thread panicked"))??;
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, offset)?;
        if n == 0 {
            return Err(anyhow!("Disk write returned 0 bytes"));
        }
        offset += n as u64;
        buf = &buf[n..];
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn write_all_at(mut file: &File, offset: u64, buf: &[u8]) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset))?;
    file.write_all(buf)?;
    Ok(())
}

pub(crate) struct ProbeInfo {
    pub(crate) total_size: u64,
    pub(crate) supports_ranges: bool,
    pub(crate) cd_name: Option<String>,
    pub(crate) content_type: String,
    pub(crate) etag: Option<String>,
    pub(crate) last_modified: Option<String>,
    pub(crate) final_url: Option<String>,
    pub(crate) set_cookies: Vec<String>,
    pub(crate) saw_403: bool,
    pub(crate) challenge_hint: Option<String>,
    pub(crate) negotiated_h2: bool,
}

pub(crate) async fn probe_target(client: &Client, url: &str, headers: &HeaderMap) -> Result<ProbeInfo> {
    probe_target_interruptible(client, url, headers, None).await
}

pub(crate) async fn probe_target_interruptible(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    job_opt: Option<&DownloadJob>,
) -> Result<ProbeInfo> {
    let host = extract_host_from_url(url);
    let mut try_head_fallback = false;
    let mut saw_403 = false;
    let mut challenge_hint: Option<String> = None;

    for attempt in 0..3u32 {
        if let Some(j) = job_opt {
            if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                break;
            }
        }
        let wait = host_governor().remaining_cooldown(&host).min(Duration::from_secs(4));
        if !wait.is_zero() {
            if let Some(j) = job_opt {
                *j.detail.lock() = format!("Waiting {:.1}s before probing (click Refresh Address to swap URL)...", wait.as_secs_f64());
                sleep_interruptible(wait, j).await;
                if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                    break;
                }
            } else {
                tokio::time::sleep(wait).await;
            }
        }

        match client
            .get(url)
            .headers(headers.clone())
            .header(RANGE, "bytes=0-0")
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => {
                host_governor().record_success(&host);
                return Ok(extract_probe_info(&resp));
            }
            Ok(resp) if detect_block_or_challenge(resp.status(), resp.headers()).is_some() => {
                let hint = detect_block_or_challenge(resp.status(), resp.headers());
                saw_403 = true;
                let explicit_waf = hint
                    .as_deref()
                    .map(|s| s.contains("challenge") || s.contains("Sucuri") || s.contains("DDoS-Guard") || s.contains("DataDome"))
                    .unwrap_or(false);
                challenge_hint = hint;
                if !explicit_waf {
                    try_head_fallback = true;
                }
                break;
            }
            Ok(resp) if resp.status().as_u16() == 429 || resp.status().as_u16() == 503 => {
                let ra = parse_retry_after_secs(resp.headers());
                let backoff = host_governor().record_rate_limit(&host, ra, 0).min(Duration::from_secs(4));
                if attempt < 1 {
                    if let Some(j) = job_opt {
                        *j.detail.lock() = format!(
                            "Probe hit HTTP {} — retrying in {:.1}s (or click Refresh Address)...",
                            resp.status().as_u16(),
                            backoff.as_secs_f64()
                        );
                        sleep_interruptible(backoff, j).await;
                    } else {
                        tokio::time::sleep(backoff).await;
                    }
                    continue;
                }
                break;
            }
            Ok(resp) if matches!(resp.status().as_u16(), 400 | 405 | 416 | 501) => {
                try_head_fallback = true;
                break;
            }
            Ok(_) => {
                try_head_fallback = true;
                break;
            }
            Err(_) => {
                if attempt < 1 {
                    let pause = Duration::from_millis(400 * (attempt as u64 + 1));
                    if let Some(j) = job_opt {
                        sleep_interruptible(pause, j).await;
                    } else {
                        tokio::time::sleep(pause).await;
                    }
                    continue;
                }
                break;
            }
        }
    }

    if let Some(j) = job_opt {
        if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
            return Ok(ProbeInfo {
                total_size: 0,
                supports_ranges: false,
                cd_name: None,
                content_type: String::new(),
                etag: None,
                last_modified: None,
                final_url: None,
                set_cookies: Vec::new(),
                saw_403: false,
                challenge_hint: None,
                negotiated_h2: false,
            });
        }
    }

    if try_head_fallback {
        if let Ok(resp) = client.head(url).headers(headers.clone()).send().await {
            if resp.status().is_success() {
                host_governor().record_success(&host);
                return Ok(extract_probe_info(&resp));
            }
            if let Some(hint) = detect_block_or_challenge(resp.status(), resp.headers()) {
                saw_403 = true;
                if challenge_hint.is_none() {
                    challenge_hint = Some(hint);
                }
            }
        }
    }

    Ok(ProbeInfo {
        total_size: 0,
        supports_ranges: false,
        cd_name: None,
        content_type: String::new(),
        etag: None,
        last_modified: None,
        final_url: None,
        set_cookies: Vec::new(),
        saw_403,
        challenge_hint,
        negotiated_h2: false,
    })
}

pub async fn probe_remote_size(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<(u64, bool)> {
    let parsed = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let hdrs = build_header_map(raw_headers);
    let info = probe_target(client, parsed.as_str(), &hdrs).await?;
    Ok((info.total_size, info.supports_ranges))
}

fn extract_probe_info(resp: &reqwest::Response) -> ProbeInfo {
    let status = resp.status();
    let negotiated_h2 = resp.version() == reqwest::Version::HTTP_2;
    let final_url = Some(resp.url().to_string());
    let set_cookies: Vec<String> = resp
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(|s| s.to_string()))
        .collect();
    let cd_name = resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(parse_content_disposition);

    let content_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();

    let etag = resp
        .headers()
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    let last_modified = resp
        .headers()
        .get(LAST_MODIFIED)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if status == reqwest::StatusCode::PARTIAL_CONTENT {
        if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(total_str) = cr.split('/').nth(1) {
                if let Ok(total) = total_str.trim().parse::<u64>() {
                    return ProbeInfo {
                        total_size: total,
                        supports_ranges: true,
                        cd_name,
                        content_type,
                        etag,
                        last_modified,
                        final_url,
                        set_cookies,
                        saw_403: false,
                        challenge_hint: None,
                        negotiated_h2,
                    };
                }
            }
        }
    }

    let total_size = resp
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let supports_ranges = resp
        .headers()
        .get(ACCEPT_RANGES)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("bytes"))
        .unwrap_or(false);

    ProbeInfo {
        total_size,
        supports_ranges,
        cd_name,
        content_type,
        etag,
        last_modified,
        final_url,
        set_cookies,
        saw_403: false,
        challenge_hint: None,
        negotiated_h2,
    }
}

fn parse_content_disposition(header: &str) -> Option<String> {
    let mut fallback = None;
    for part in header.split(';') {
        let p = part.trim();
        let lower = p.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let raw = &p[10..].trim().trim_matches('"');
            if let Some(idx) = raw.find("''") {
                return Some(percent_decode(&raw[idx + 2..]));
            }
            return Some(percent_decode(raw));
        } else if lower.starts_with("filename=") {
            fallback = Some(percent_decode(p[9..].trim().trim_matches('"')));
        }
    }
    fallback
}

fn ext_from_content_type(ct: &str) -> Option<&'static str> {
    let base = ct.split(';').next().unwrap_or("").trim();
    match base {
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/x-matroska" => Some("mkv"),
        "video/mp2t" => Some("ts"),
        "video/quicktime" => Some("mov"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" | "audio/aac" => Some("m4a"),
        "audio/webm" | "audio/opus" => Some("opus"),
        "audio/ogg" => Some("ogg"),
        "audio/flac" => Some("flac"),
        "audio/wav" => Some("wav"),
        "image/jpeg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/svg+xml" => Some("svg"),
        "application/pdf" => Some("pdf"),
        "application/msword" => Some("doc"),
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => Some("docx"),
        "application/vnd.ms-excel" => Some("xls"),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx"),
        "application/vnd.ms-powerpoint" => Some("ppt"),
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => Some("pptx"),
        "application/vnd.oasis.opendocument.text" => Some("odt"),
        "application/vnd.oasis.opendocument.spreadsheet" => Some("ods"),
        "application/vnd.oasis.opendocument.presentation" => Some("odp"),
        "application/epub+zip" => Some("epub"),
        "application/x-mobipocket-ebook" => Some("mobi"),
        "application/rtf" | "text/rtf" => Some("rtf"),
        "text/csv" | "application/csv" => Some("csv"),
        "text/tab-separated-values" => Some("tsv"),
        "text/markdown" => Some("md"),
        "text/plain" => Some("txt"),
        "application/json" => Some("json"),
        "application/xml" | "text/xml" => Some("xml"),
        "application/x-tex" => Some("tex"),
        "image/vnd.djvu" | "image/x-djvu" => Some("djvu"),
        "application/zip" => Some("zip"),
        "application/x-7z-compressed" => Some("7z"),
        "application/x-rar-compressed" => Some("rar"),
        "model/gltf-binary" => Some("glb"),
        "model/gltf+json" => Some("gltf"),
        "model/obj" => Some("obj"),
        "model/stl" | "application/sla" | "application/vnd.ms-pki.stl" => Some("stl"),
        "model/vnd.usdz+zip" => Some("usdz"),
        "model/3mf" => Some("3mf"),
        "model/step" => Some("step"),
        "model/iges" => Some("iges"),
        "model/vrml" => Some("wrl"),
        "model/x3d+xml" => Some("x3d"),
        _ => None,
    }
}


pub fn is_document_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "pps" | "ppsx"
            | "odt" | "ods" | "odp" | "rtf" | "txt" | "md" | "csv" | "tsv"
            | "epub" | "mobi" | "azw3" | "djvu" | "cbz" | "cbr" | "tex"
            | "json" | "xml" | "yaml" | "yml" | "parquet" | "srt" | "vtt"
            | "ass" | "ssa" | "ttml" | "pages" | "numbers" | "key" | "ics" | "log"
    )
}

pub fn is_document_mime(ct: &str) -> bool {
    let base = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    matches!(
        base.as_str(),
        "application/pdf"
            | "application/msword"
            | "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
            | "application/vnd.ms-excel"
            | "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
            | "application/vnd.ms-powerpoint"
            | "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            | "application/vnd.oasis.opendocument.text"
            | "application/vnd.oasis.opendocument.spreadsheet"
            | "application/vnd.oasis.opendocument.presentation"
            | "application/epub+zip"
            | "application/x-mobipocket-ebook"
            | "application/rtf"
            | "text/rtf"
            | "text/csv"
            | "application/csv"
            | "text/tab-separated-values"
            | "text/markdown"
            | "text/plain"
            | "application/json"
            | "application/xml"
            | "text/xml"
            | "application/x-tex"
            | "image/vnd.djvu"
    )
}

pub fn infer_category_from_url_or_name(url_or_name: &str) -> &'static str {
    let clean = url_or_name
        .split('?')
        .next()
        .unwrap_or(url_or_name)
        .split('#')
        .next()
        .unwrap_or(url_or_name);
    let ext = Path::new(clean)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext.is_empty() {
        return "General";
    }
    if is_document_ext(&ext) {
        return "Documents";
    }
    match ext.as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m3u8" | "mpd" | "ts" | "m2ts" | "mts" | "flv" | "3gp" | "ogv" | "m4v" | "wmv" => "Video",
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "opus" | "ogg" | "wma" | "aif" | "aiff" | "alac" | "oga" | "mid" | "midi" => "Audio",
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "apng" | "svg" | "bmp" | "heic" | "tif" | "tiff" | "psd" | "raw" | "cr2" | "nef" | "dng" => "Images",
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "dae" | "3ds" | "blend" | "usdz" | "usd" | "step" | "stp" | "3mf" | "vrm" | "hdr" | "exr" => "3D Models",
        "zip" | "7z" | "rar" | "tar" | "gz" | "zst" | "xz" | "bz2" | "cab" | "dmg" => "Archives",
        "exe" | "msi" | "apk" | "deb" | "rpm" | "iso" | "appimage" | "whl" | "vsix" => "Software",
        _ => "General",
    }
}

fn is_generic_url_leaf(name: &str) -> bool {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "" | "videoplayback"
            | "master"
            | "index"
            | "playlist"
            | "chunklist"
            | "manifest"
            | "stream"
            | "video"
            | "audio"
            | "media"
            | "watch"
            | "download"
            | "file"
            | "get"
            | "get_file"
            | "remote_control"
            | "player"
            | "play"
            | "serve"
            | "cdn"
            | "proxy"
    ) || (stem.len() >= 24 && stem.chars().all(|c| c.is_ascii_hexdigit() || c == '-' || c == '_'))
}

pub fn decode_html_entities(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&#8217;", "'")
        .replace("&#x2019;", "'")
        .replace("&rsquo;", "'")
        .replace("&#8216;", "'")
        .replace("&lsquo;", "'")
        .replace("&#8211;", "-")
        .replace("&#8212;", "-")
        .replace("&ndash;", "-")
        .replace("&mdash;", "-")
        .replace("&nbsp;", " ")
        .replace("&laquo;", "")
        .replace("&raquo;", "")
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn alnum_lower(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn is_generic_seo_tail(segment_lower: &str) -> bool {
    let s = segment_lower.trim();
    if s.is_empty() {
        return true;
    }
    if [".com", ".net", ".org", ".tv", ".io", ".cc", ".co", ".me", ".to", ".gg", ".xyz", ".info"]
        .iter()
        .any(|tld| s.ends_with(tld))
    {
        return true;
    }
    const SEO_PHRASES: &[&str] = &[
        "youtube", "vimeo", "twitch", "reddit", "dailymotion", "tiktok", "instagram",
        "watch", "watch online", "watch free", "watch online free", "watch hd",
        "free", "free video", "free videos", "free hd", "free streaming", "free download",
        "hd", "hd video", "hd videos", "full video", "full hd", "full movie",
        "online", "online free", "streaming", "download", "videos", "video",
        "clips", "movies", "official", "official site", "home",
    ];
    if SEO_PHRASES.contains(&s) {
        return true;
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    if !words.is_empty() && words.len() <= 4 {
        const SEO_WORDS: &[&str] = &[
            "watch", "free", "online", "hd", "4k", "full", "video", "videos",
            "movie", "movies", "stream", "streaming", "download", "official", "site", "clip", "clips",
        ];
        if words.iter().all(|w| SEO_WORDS.contains(w)) {
            return true;
        }
    }
    false
}

/// Cleans a page/video title by stripping notification prefixes, site branding,
/// domain suffixes, and generic trailing SEO segments while preserving the exact title.
pub fn clean_page_title_with_host(title: &str, host: &str, site_name: Option<&str>) -> String {
    let decoded = decode_html_entities(title);
    let mut t = collapse_spaces(&decoded);

    if let Some(rest) = t.strip_prefix('(') {
        if let Some(close) = rest.find(')') {
            let inside = &rest[..close];
            if !inside.is_empty() && inside.chars().all(|c| c.is_ascii_digit()) {
                t = rest[close + 1..].trim().to_string();
            }
        }
    }

    if t.is_empty() {
        return String::new();
    }

    let mut brand_tokens: Vec<String> = Vec::new();
    let h_clean = host.trim().to_ascii_lowercase();
    let h_stripped = h_clean
        .strip_prefix("www.")
        .or_else(|| h_clean.strip_prefix("m."))
        .or_else(|| h_clean.strip_prefix("mobile."))
        .unwrap_or(&h_clean);
    let h_parts: Vec<&str> = h_stripped.split('.').collect();
    if h_parts.len() >= 2 {
        let core = h_parts[h_parts.len() - 2];
        if core.len() >= 3 {
            brand_tokens.push(core.to_string());
            let flat = alnum_lower(core);
            if !flat.is_empty() {
                brand_tokens.push(flat);
            }
        }
    }
    if let Some(sn) = site_name {
        let sn_low = collapse_spaces(sn).to_ascii_lowercase();
        if sn_low.len() >= 2 {
            brand_tokens.push(sn_low.clone());
            let flat = alnum_lower(&sn_low);
            if flat.len() >= 2 {
                brand_tokens.push(flat);
            }
        }
    }

    const SEPS: &[&str] = &[" - ", " | ", " :: ", " — ", " – ", " • ", " » "];
    for _ in 0..3 {
        let mut best_split: Option<(usize, usize)> = None;
        for sep in SEPS {
            if let Some(pos) = t.rfind(sep) {
                if best_split.map(|(bp, _)| pos > bp).unwrap_or(true) {
                    best_split = Some((pos, sep.len()));
                }
            }
        }
        let Some((pos, sep_len)) = best_split else {
            break;
        };
        let left = t[..pos].trim();
        let right = t[pos + sep_len..].trim();
        if left.chars().count() < 3 {
            break;
        }
        let r_low = right.to_ascii_lowercase();
        let r_flat = alnum_lower(right);
        let is_brand = brand_tokens.iter().any(|bt| {
            !bt.is_empty()
                && (r_low == *bt
                    || r_flat == *bt
                    || (bt.len() >= 4 && r_flat.contains(bt.as_str()) && r_flat.len() <= bt.len() + 6))
        });
        if is_brand || is_generic_seo_tail(&r_low) {
            t = left.to_string();
        } else {
            break;
        }
    }

    t.chars().take(130).collect()
}

pub fn clean_page_title(title: &str) -> String {
    clean_page_title_with_host(title, "", None)
}

pub async fn probe_url_universal(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    settings: &AppSettings,
) -> Result<ProbeResponse> {
    let parsed = validate_url_ssrf(raw_url.trim(), settings.allow_lan).await?;

    if is_webpage_video_site(&parsed) {
        return probe_via_extractor(parsed.as_str(), &settings.proxy_url, &settings.ytdlp_cookies_browser).await;
    }

    let headers = build_header_map(raw_headers);
    let url_low = parsed.as_str().to_ascii_lowercase();

    if url_low.contains(".m3u8") {
        let variants = probe_hls_variants(client, parsed.as_str(), &headers, settings.allow_lan).await?;
        let title = parsed
            .path_segments()
            .and_then(|s| s.last())
            .map(percent_decode)
            .unwrap_or_else(|| "HLS Stream".into());
        return Ok(ProbeResponse {
            url: parsed.to_string(),
            title,
            uploader: parsed.host_str().map(|s| s.to_string()),
            duration_secs: None,
            thumbnail: None,
            source_kind: "HLS".into(),
            formats: variants,
        });
    }

    if url_low.contains(".mpd") {
        let variants = probe_dash_variants(client, parsed.as_str(), &headers, settings.allow_lan).await?;
        let title = parsed
            .path_segments()
            .and_then(|s| s.last())
            .map(percent_decode)
            .unwrap_or_else(|| "DASH Stream".into());
        return Ok(ProbeResponse {
            url: parsed.to_string(),
            title,
            uploader: parsed.host_str().map(|s| s.to_string()),
            duration_secs: None,
            thumbnail: None,
            source_kind: "DASH".into(),
            formats: variants,
        });
    }

    let probe = probe_target(client, parsed.as_str(), &headers).await?;

    if probe.content_type.contains("text/html") {
        if let Ok((html_title, found_urls)) = fast_scan_html_media(client, parsed.as_str(), &headers).await {
            if !found_urls.is_empty() {
                let mut fmts = Vec::new();
                for (idx, murl) in found_urls.into_iter().enumerate() {
                    let ext = murl
                        .split('?')
                        .next()
                        .and_then(|p| p.rsplit('.').next())
                        .unwrap_or("mp4")
                        .to_ascii_lowercase();
                    let label = format!(
                        "Instant Direct Stream #{} ({})",
                        idx + 1,
                        if ext == "m3u8" { "HLS -> MP4".into() } else { ext.to_uppercase() }
                    );
                    fmts.push(DiscoveredFormat {
                        format_id: "html_direct".into(),
                        kind: "video".into(),
                        label,
                        ext: if ext == "m3u8" { "mp4".into() } else { ext.clone() },
                        resolution: "Instant Native".into(),
                        fps: None,
                        vcodec: ext.to_uppercase(),
                        acodec: String::new(),
                        filesize: 0,
                        direct_url: Some(murl),
                        audio_url: None,
                        stream_headers: None,
                        output_format: if ext == "m3u8" { "mp4".into() } else { ext },
                    });
                }
                return Ok(ProbeResponse {
                    url: parsed.to_string(),
                    title: html_title.unwrap_or_else(|| parsed.host_str().unwrap_or("Video").to_string()),
                    uploader: parsed.host_str().map(|s| s.to_string()),
                    duration_secs: None,
                    thumbnail: None,
                    source_kind: "DIRECT".into(),
                    formats: fmts,
                });
            }
        }

        if crate::media_convert::find_ytdlp().is_some() {
            if let Ok(ext_probe) = probe_via_extractor(parsed.as_str(), &settings.proxy_url, &settings.ytdlp_cookies_browser).await {
                if !ext_probe.formats.is_empty() {
                    return Ok(ext_probe);
                }
            }
        }
    }

    let name = probe
        .cd_name
        .or_else(|| {
            parsed
                .path_segments()
                .and_then(|s| s.last())
                .filter(|s| !s.is_empty())
                .map(percent_decode)
        })
        .unwrap_or_else(|| "download.bin".into());

    let ext = Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| ext_from_content_type(&probe.content_type).map(|s| s.to_string()))
        .unwrap_or_else(|| "bin".into());

    let is_3d_ext = [
        "glb", "gltf", "obj", "fbx", "stl", "ply", "dae", "3ds", "blend",
        "usdz", "usd", "step", "stp", "iges", "igs", "3mf", "vrm", "hdr", "exr",
    ]
    .contains(&ext.as_str());
    let kind = if probe.content_type.starts_with("model/") || is_3d_ext {
        "3d"
    } else if probe.content_type.starts_with("image/") || matches!(ext.as_str(), "gif" | "png" | "jpg" | "jpeg" | "webp" | "avif" | "svg") {
        "image"
    } else if probe.content_type.starts_with("video/") {
        "video"
    } else if probe.content_type.starts_with("audio/") {
        "audio"
    } else if is_document_ext(&ext) || is_document_mime(&probe.content_type) {
        "document"
    } else {
        "direct"
    };

    let fmt = DiscoveredFormat {
        format_id: "direct".into(),
        kind: kind.into(),
        label: format!("Direct File ({}) • {}", ext.to_uppercase(), probe.content_type),
        ext: ext.clone(),
        resolution: if probe.supports_ranges { "Multi-TCP Ready".into() } else { "Single Stream".into() },
        fps: None,
        vcodec: kind.to_uppercase(),
        acodec: String::new(),
        filesize: probe.total_size,
        direct_url: Some(parsed.to_string()),
        audio_url: None,
        stream_headers: None,
        output_format: ext,
    };

    Ok(ProbeResponse {
        url: parsed.to_string(),
        title: name,
        uploader: parsed.host_str().map(|s| s.to_string()),
        duration_secs: None,
        thumbnail: if kind == "image" { Some(parsed.to_string()) } else { None },
        source_kind: if url_low.contains(".mpd") || probe.content_type.contains("dash+xml") {
            "DASH".into()
        } else {
            "DIRECT".into()
        },
        formats: vec![fmt],
    })
}

fn is_ts_video_file(path: &Path, content_type: &str) -> bool {
    if content_type.contains("video/mp2t") {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| matches!(e.to_ascii_lowercase().as_str(), "ts" | "m2ts" | "mts"))
        .unwrap_or(false)
}

fn persist_if_allowed(db: &Database, job: &DownloadJob) {
    if !job.incognito {
        let _ = db.upsert_job(&job.to_persisted());
    }
}

fn spawn_speed_meter(job: Arc<DownloadJob>, db: Arc<Database>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut samples: VecDeque<(Instant, u64)> = VecDeque::with_capacity(6);
        let mut lane_samples: HashMap<usize, VecDeque<(Instant, u64)>> = HashMap::new();
        let init_bytes = job.bytes_transferred_meter.load(Ordering::Relaxed);
        samples.push_back((Instant::now(), init_bytes));
        let mut ticks = 0u32;

        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if !job.running.load(Ordering::Relaxed) {
                job.speed_bps.store(0, Ordering::Relaxed);
                job.active_sockets.store(0, Ordering::Relaxed);
                let segs_done = job.segments.lock().clone();
                for s in segs_done {
                    s.speed_bps.store(0, Ordering::Relaxed);
                }
                break;
            }
            let now = Instant::now();
            let cur_bytes = job.bytes_transferred_meter.load(Ordering::Relaxed);
            samples.push_back((now, cur_bytes));
            while samples.len() > 5 {
                samples.pop_front();
            }
            if let Some(&(old_t, old_b)) = samples.front() {
                let dt = now.duration_since(old_t).as_secs_f64().max(0.05);
                let bps = ((cur_bytes.saturating_sub(old_b)) as f64 / dt) as u64;
                job.speed_bps.store(bps, Ordering::Relaxed);
                let prev_peak = job.peak_bps.load(Ordering::Relaxed);
                if bps > prev_peak {
                    job.peak_bps.store(bps, Ordering::Relaxed);
                }
            }

            let segs = job.segments.lock().clone();
            for s in &segs {
                if !s.active.load(Ordering::Relaxed) {
                    s.speed_bps.store(0, Ordering::Relaxed);
                    continue;
                }
                let lane_cur = s.current.load(Ordering::Relaxed);
                let hist = lane_samples.entry(s.lane_id).or_insert_with(|| {
                    let mut dq = VecDeque::with_capacity(6);
                    dq.push_back((now, lane_cur));
                    dq
                });
                hist.push_back((now, lane_cur));
                while hist.len() > 5 {
                    hist.pop_front();
                }
                if let Some(&(lt, lb)) = hist.front() {
                    let dt = now.duration_since(lt).as_secs_f64().max(0.05);
                    let lbps = ((lane_cur.saturating_sub(lb)) as f64 / dt) as u64;
                    s.speed_bps.store(lbps, Ordering::Relaxed);
                }
            }

            ticks += 1;
            if ticks % 8 == 0 {
                persist_if_allowed(&db, &job);
            }
        }
    })
}


/// Returns true if an error message represents a transient network/server failure suitable for auto-retry.
pub fn is_retryable_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    let permanent = [
        "cancelled",
        "paused",
        "http 400",
        "http 401",
        "http 404",
        "http 405",
        "http 410",
        "http 451",
        "insufficient disk space",
        "ssrf guard",
        "blocked unsupported url scheme",
        "invalid url",
        "not found",
        "checksum mismatch",
    ];
    !permanent.iter().any(|p| low.contains(p))
}

/// Computes exponential retry backoff seconds (clamped between 5s and 600s).
pub fn compute_retry_backoff_secs(base_delay_secs: u64, attempt_1based: u32) -> u64 {
    let base = base_delay_secs.clamp(5, 300);
    let shift = attempt_1based.saturating_sub(1).min(5);
    base.saturating_mul(1u64 << shift).min(600)
}

#[allow(clippy::too_many_arguments)]
pub async fn run_download_job(
    client_h1: Client,
    client_h2: Client,
    db: Arc<Database>,
    settings: AppSettings,
    base_dir: PathBuf,
    job: Arc<DownloadJob>,
    is_resume: bool,
    host_protocol: String,
    connect_delay_ms: u64,
) -> Result<()> {
    if job.running.swap(true, Ordering::AcqRel) {
        return Ok(());
    }

    let auto_retry_max = settings.auto_retry_max.min(10);
    let auto_retry_delay_secs = settings.auto_retry_delay_secs.clamp(5, 300);
    let forced_h1 = host_protocol == "http1";
    let forced_h2 = host_protocol == "http2";
    let learned_h2 = !forced_h1 && host_governor().should_prefer_h2(&job.host);
    let initial_h2 = forced_h2 || learned_h2;
    let initial_client = if initial_h2 {
        client_h2.clone()
    } else {
        client_h1.clone()
    };
    let h2_opt = if !forced_h1 {
        Some(client_h2.clone())
    } else {
        None
    };

    job.h2_fallback_active.store(learned_h2 && !forced_h2, Ordering::Release);
    *job.protocol_used.lock() = if learned_h2 && !forced_h2 {
        "H2 AUTO".into()
    } else if forced_h2 {
        "HTTP/2".into()
    } else {
        "HTTP/1.1".into()
    };

    let mut result = run_download_inner(
        initial_client,
        h2_opt,
        initial_h2,
        learned_h2 && !forced_h2,
        forced_h1,
        connect_delay_ms,
        db.clone(),
        settings.clone(),
        base_dir.clone(),
        job.clone(),
        is_resume,
    )
    .await;

    let retry_h2_reason: Option<String> = match &result {
        Err(err)
            if !initial_h2
                && !forced_h1
                && !job.pause_flag.load(Ordering::Acquire)
                && !job.cancel_flag.load(Ordering::Acquire) =>
        {
            let msg = err.to_string();
            if is_403_error_text(&msg) {
                Some(msg)
            } else {
                None
            }
        }
        _ => None,
    };

    if let Some(err_msg) = retry_h2_reason {
        host_governor().mark_prefer_h2(&job.host, &err_msg);
        activity_log().record("WARN", "H2_FALLBACK", format!("{} blocked on HTTP/1.1 ({}) — switched to HTTP/2 browser profile", job.host, err_msg));
        job.h2_fallback_active.store(true, Ordering::Release);
        *job.protocol_used.lock() = "H2 AUTO".into();
        *job.detail.lock() = "HTTP 403 blocked on HTTP/1.1 — auto-retrying via HTTP/2 browser profile...".into();

        sleep_interruptible(Duration::from_millis(connect_delay_ms.max(350)), &job).await;
        if !job.pause_flag.load(Ordering::Acquire) && !job.cancel_flag.load(Ordering::Acquire) {
            let can_partial_resume = is_resume
                || (!job.dest_path.lock().is_empty() && job.downloaded_bytes.load(Ordering::Relaxed) > 0);
            result = run_download_inner(
                client_h2,
                None,
                true,
                true,
                false,
                connect_delay_ms.max(150),
                db.clone(),
                settings,
                base_dir,
                job.clone(),
                can_partial_resume,
            )
            .await;
        }
    }

    job.running.store(false, Ordering::Release);
    job.speed_bps.store(0, Ordering::Relaxed);
    job.active_sockets.store(0, Ordering::Relaxed);

    match result {
        Ok(()) => {
            job.retry_count.store(0, Ordering::Relaxed);
            job.next_retry_at_ms.store(0, Ordering::Relaxed);
            let fn_done = job.filename.lock().clone();
            let peak_mb = job.peak_bps.load(Ordering::Relaxed) as f64 / 1_048_576.0;
            activity_log().record("OK", "ENGINE", format!("Completed {} (Peak {:.2} MB/s)", fn_done, peak_mb));
            persist_if_allowed(&db, &job);
            Ok(())
        }
        Err(err) => {
            if job.cancel_flag.load(Ordering::Acquire) {
                job.next_retry_at_ms.store(0, Ordering::Relaxed);
                *job.status.lock() = "Cancelled".into();
                *job.detail.lock() = "Cancelled by user".into();
            } else if job.pause_flag.load(Ordering::Acquire) {
                job.next_retry_at_ms.store(0, Ordering::Relaxed);
                *job.status.lock() = "Paused".into();
                *job.detail.lock() = "Paused — click Resume anytime".into();
                persist_if_allowed(&db, &job);
            } else {
                let err_str = err.to_string();
                let prev_retries = job.retry_count.load(Ordering::Relaxed);
                if auto_retry_max > 0 && prev_retries < auto_retry_max && is_retryable_error(&err_str) {
                    let next_attempt = prev_retries + 1;
                    let delay_s = compute_retry_backoff_secs(auto_retry_delay_secs, next_attempt);
                    let target_ms = now_epoch_ms().saturating_add(delay_s * 1000);
                    job.retry_count.store(next_attempt, Ordering::Relaxed);
                    job.next_retry_at_ms.store(target_ms, Ordering::Relaxed);
                    let short_err: String = err_str.chars().take(90).collect();
                    activity_log().record("WARN", "RETRY", format!("Scheduled auto-retry {next_attempt}/{auto_retry_max} in {delay_s}s for {} ({short_err})", job.filename.lock()));
                    *job.status.lock() = "Retry Scheduled".into();
                    *job.detail.lock() = format!(
                        "Auto-retry {next_attempt}/{auto_retry_max} in {delay_s}s • Last error: {short_err}"
                    );
                    persist_if_allowed(&db, &job);
                } else {
                    job.next_retry_at_ms.store(0, Ordering::Relaxed);
                    activity_log().record("ERR", "ENGINE", format!("Failed {}: {err}", job.filename.lock()));
                    *job.status.lock() = format!("Error: {err}");
                    *job.detail.lock() = format!("{err}");
                    persist_if_allowed(&db, &job);
                }
            }
            Err(err)
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_download_inner(
    mut client: Client,
    fallback_h2: Option<Client>,
    mut using_h2: bool,
    mut is_h2_auto: bool,
    forced_h1: bool,
    connect_delay_ms: u64,
    db: Arc<Database>,
    settings: AppSettings,
    base_dir: PathBuf,
    job: Arc<DownloadJob>,
    is_resume: bool,
) -> Result<()> {
    let start_instant = Instant::now();
    let job_url_str = job.url.lock().clone();
    let job_headers_map = job.headers.lock().clone();
    let job_lanes_init = job.max_connections.load(Ordering::Relaxed).clamp(1, 64);

    if job_url_str.starts_with("magnet:?")
        || (job_url_str.to_ascii_lowercase().ends_with(".torrent") && Path::new(&job_url_str).is_file())
    {
        let out_path = run_torrent_download(
            &job_url_str,
            &base_dir,
            job.torrent_select_files.as_deref(),
            settings.torrent_seed_ratio,
            &settings.proxy_url,
            job.clone(),
        )
        .await?;
        let peak_mb = job.peak_bps.load(Ordering::Relaxed) as f64 / 1_048_576.0;
        *job.dest_path.lock() = out_path.to_string_lossy().to_string();
        *job.status.lock() = "Completed".into();
        *job.detail.lock() = format!(
            "BitTorrent completed -> {} • Peak {:.2} MB/s",
            out_path.display(),
            peak_mb
        );
        if !job.incognito {
            let _ = db.record_transfer_stat(
                &job.id,
                &job.host,
                &job.category,
                job.total_bytes.load(Ordering::Relaxed),
                job.peak_bps.load(Ordering::Relaxed),
                start_instant.elapsed().as_secs_f64(),
            );
        }
        spawn_post_download_hooks(
            client.clone(),
            settings.clone(),
            &out_path,
            job.id.clone(),
            job.category.clone(),
            job_url_str.clone(),
            job.total_bytes.load(Ordering::Relaxed),
            job.peak_bps.load(Ordering::Relaxed),
            String::new(),
        );
        return Ok(());
    }

    if job_url_str.to_ascii_lowercase().starts_with("ftp://") {
        *job.protocol_used.lock() = "FTP".into();
        let meter_handle = spawn_speed_meter(job.clone(), db.clone());
        let (speed_cap_bps, _, _) = compute_active_speed_cap(&settings);
        let ftp_res = download_ftp_file(
            &job_url_str,
            &base_dir,
            &db,
            settings.allow_lan,
            settings.min_free_disk_mb,
            speed_cap_bps,
            is_resume,
            &job,
        )
        .await;
        meter_handle.abort();
        let final_path = ftp_res?;
        return finalize_completed_file(&client, &final_path, &job_url_str, &settings, &db, start_instant, &job).await;
    }

    let parsed_url = validate_url_ssrf(&job_url_str, settings.allow_lan).await?;

    // ULTRA-FAST PATH A (<10ms): Browser sniffer captured paired Video + Audio (YouTube googlevideo!)
    if let Some(aurl) = &job.audio_url {
        if !aurl.is_empty() {
            let _ = validate_url_ssrf(aurl, settings.allow_lan).await?;
            let target_dir = PathBuf::from(&settings.download_dir).join("Video");
            let ext = job
                .output_format
                .as_deref()
                .filter(|s| !s.is_empty() && *s != "auto")
                .unwrap_or("mp4")
                .to_string();
            let title = job
                .page_title
                .clone()
                .unwrap_or_else(|| job.filename.lock().clone());
            let pair = CachedStreamPair {
                title,
                video_url: parsed_url.to_string(),
                audio_url: Some(aurl.clone()),
                headers: job_headers_map.clone(),
                ext,
                created: Instant::now(),
            };
            job.dispatch_ms.store(start_instant.elapsed().as_millis().max(1) as u64, Ordering::Relaxed);
            let native_path = download_cached_stream_pair(
                &client,
                &db,
                &settings,
                &target_dir,
                &pair,
                job.output_format.as_deref(),
                &job,
            )
            .await?;
            return finalize_completed_file(&client, &native_path, parsed_url.as_str(), &settings, &db, start_instant, &job).await;
        }
    }

    // Route YouTube & 1,000+ video/audio sites via cached native multi-TCP fast path or yt-dlp
    if is_webpage_video_site(&parsed_url) {
        let is_audio_out = job.category == "Audio"
            || job.quality == "audio"
            || matches!(
                job.output_format.as_deref(),
                Some("mp3" | "m4a" | "flac" | "wav" | "opus" | "aac" | "ogg")
            );
        let target_dir = if is_audio_out {
            PathBuf::from(&settings.download_dir).join("Audio")
        } else {
            PathBuf::from(&settings.download_dir).join("Video")
        };

        let lookup_fid = job
            .format_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(if is_audio_out { "bestaudio/best" } else { "bestvideo+bestaudio/best" });

        if let Some(pair) = get_cached_stream_pair(parsed_url.as_str(), lookup_fid) {
            job.dispatch_ms.store(start_instant.elapsed().as_millis().max(1) as u64, Ordering::Relaxed);
            if let Ok(native_path) = download_cached_stream_pair(
                &client,
                &db,
                &settings,
                &target_dir,
                &pair,
                job.output_format.as_deref(),
                &job,
            )
            .await
            {
                return finalize_completed_file(&client, &native_path, parsed_url.as_str(), &settings, &db, start_instant, &job).await;
            }
            if job.cancel_flag.load(Ordering::Acquire) {
                return Err(anyhow!("Cancelled"));
            }
            if job.pause_flag.load(Ordering::Acquire) {
                return Err(anyhow!("Paused"));
            }
        }

        let final_path = download_via_extractor(
            parsed_url.as_str(),
            &job.quality,
            job.format_id.as_deref(),
            job.output_format.as_deref(),
            &target_dir,
            job_lanes_init,
            &settings.proxy_url,
            &settings.ytdlp_cookies_browser,
            &job_headers_map,
            &YtDlpMediaOpts {
                embed_subs: settings.ytdlp_embed_subs,
                embed_thumbnail: settings.ytdlp_embed_thumbnail,
                embed_chapters: settings.ytdlp_embed_chapters,
                sponsorblock_mode: settings.ytdlp_sponsorblock.clone(),
            },
            job.clone(),
        )
        .await?;

        return finalize_completed_file(&client, &final_path, parsed_url.as_str(), &settings, &db, start_instant, &job).await;
    }

    let mut headers = build_header_map(&job_headers_map);
    let mut parsed_url = parsed_url;
    if using_h2 {
        apply_browser_profile_headers(&mut headers, parsed_url.as_str(), &job.category);
    }

    // ULTRA-FAST PATH B (<5ms): Browser webRequest already captured exact Content-Length & Content-Type!
    let mut probe = if let (Some(ks), Some(km)) = (job.known_size.filter(|&s| s > 0), job.known_mime.as_deref()) {
        job.dispatch_ms.store(start_instant.elapsed().as_millis().max(1) as u64, Ordering::Relaxed);
        ProbeInfo {
            total_size: ks,
            supports_ranges: true,
            cd_name: None,
            content_type: km.to_ascii_lowercase(),
            etag: None,
            last_modified: None,
            final_url: None,
            set_cookies: Vec::new(),
            saw_403: false,
            challenge_hint: None,
            negotiated_h2: false,
        }
    } else {
        {
            *job.status.lock() = "Probing".into();
            *job.detail.lock() = if using_h2 {
                "Probing remote headers (HTTP/2 browser profile)...".into()
            } else {
                "Probing remote headers...".into()
            };
        }
        let p = probe_target_interruptible(&client, parsed_url.as_str(), &headers, Some(&job)).await?;
        if job.cancel_flag.load(Ordering::Acquire) { return Err(anyhow!("Cancelled")); }
        if job.pause_flag.load(Ordering::Acquire) { return Err(anyhow!("Paused")); }
        job.dispatch_ms.store(start_instant.elapsed().as_millis().max(1) as u64, Ordering::Relaxed);
        p
    };

    if !using_h2 && !forced_h1 && probe.saw_403 {
        if let Some(ref h2_cli) = fallback_h2 {
            let reason = probe.challenge_hint.clone().unwrap_or_else(|| "HTTP 403".into());
            let target_h = parsed_url.host_str().unwrap_or(&job.host);
            host_governor().mark_prefer_h2(target_h, &reason);
            host_governor().mark_prefer_h2(&job.host, &reason);
            client = h2_cli.clone();
            using_h2 = true;
            is_h2_auto = true;
            job.h2_fallback_active.store(true, Ordering::Release);
            *job.protocol_used.lock() = "H2 AUTO".into();
            apply_browser_profile_headers(&mut headers, parsed_url.as_str(), &job.category);
            *job.detail.lock() = format!("{reason} on HTTP/1.1 — retrying via HTTP/2 browser profile...");
            sleep_interruptible(Duration::from_millis(connect_delay_ms.max(250)), &job).await;
            probe = probe_target_interruptible(&client, parsed_url.as_str(), &headers, Some(&job)).await?;
            if job.cancel_flag.load(Ordering::Acquire) { return Err(anyhow!("Cancelled")); }
            if job.pause_flag.load(Ordering::Acquire) { return Err(anyhow!("Paused")); }
        }
    } else if using_h2 && probe.negotiated_h2 && !is_h2_auto {
        *job.protocol_used.lock() = "HTTP/2".into();
    }

    // Lock onto the post-redirect CDN URL & merge any Set-Cookie tokens from the probe ONCE
    // so parallel lanes never hammer rate-limited PHP redirectors!
    if !probe.set_cookies.is_empty() {
        merge_set_cookies(&mut headers, &probe.set_cookies);
    }
    if let Some(ref resolved_u) = probe.final_url {
        if resolved_u != parsed_url.as_str() {
            if let Ok(validated_final) = validate_url_ssrf(resolved_u, settings.allow_lan).await {
                parsed_url = validated_final;
            }
        }
    }

    if probe.content_type.contains("text/html") {
        let mut switched_to_direct = false;
        if let Ok((html_title, found_urls)) = fast_scan_html_media(&client, parsed_url.as_str(), &headers).await {
            if let Some(best_media) = found_urls.into_iter().next() {
                if let Ok(media_parsed) = validate_url_ssrf(&best_media, settings.allow_lan).await {
                    if let Ok(ref_hv) = HeaderValue::from_str(parsed_url.as_str()) {
                        headers.insert(reqwest::header::REFERER, ref_hv);
                    }
                    if let Some(t) = html_title {
                        let cur = job.filename.lock().clone();
                        if cur.is_empty() || cur.starts_with("Resolving ") || cur == "Initializing..." {
                            *job.filename.lock() = format!("{}.mp4", sanitize_filename_stem(&clean_page_title(&t)));
                        }
                    }
                    parsed_url = media_parsed;
                    probe = probe_target(&client, parsed_url.as_str(), &headers).await?;
                    switched_to_direct = !probe.content_type.contains("text/html");
                }
            }
        }

        if !switched_to_direct {
            if crate::media_convert::find_ytdlp().is_some() {
                let video_dir = PathBuf::from(&settings.download_dir).join("Video");
                match download_via_extractor(
                    parsed_url.as_str(),
                    &job.quality,
                    job.format_id.as_deref(),
                    job.output_format.as_deref(),
                    &video_dir,
                    job_lanes_init,
                    &settings.proxy_url,
                    &settings.ytdlp_cookies_browser,
                    &job_headers_map,
                    &YtDlpMediaOpts {
                        embed_subs: settings.ytdlp_embed_subs,
                        embed_thumbnail: settings.ytdlp_embed_thumbnail,
                        embed_chapters: settings.ytdlp_embed_chapters,
                        sponsorblock_mode: settings.ytdlp_sponsorblock.clone(),
                    },
                    job.clone(),
                )
                .await
                {
                    Ok(extracted) => {
                        return finalize_completed_file(&client, &extracted, parsed_url.as_str(), &settings, &db, start_instant, &job).await;
                    }
                    Err(e) => {
                        return Err(anyhow!("Webpage contains no direct file and extractor failed: {e}"));
                    }
                }
            } else {
                return Err(anyhow!("URL returned an HTML webpage with no direct media link"));
            }
        }
    }

    let url_lower = parsed_url.as_str().to_ascii_lowercase();
    let is_3d = probe.content_type.starts_with("model/")
        || [
            ".glb", ".gltf", ".obj", ".fbx", ".stl", ".ply", ".dae", ".3ds",
            ".blend", ".usdz", ".usd", ".step", ".stp", ".iges", ".igs", ".3mf",
            ".vrm", ".abc", ".c4d", ".x3d", ".wrl", ".hdr", ".exr", ".ktx2",
        ]
        .iter()
        .any(|ext| url_lower.split('?').next().unwrap_or("").ends_with(ext));

    let known_mime_low = job
        .known_mime
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut detected_manifest: Option<&'static str> = if url_lower.contains(".m3u8")
        || probe.content_type.contains("mpegurl")
        || known_mime_low.contains("mpegurl")
    {
        Some("HLS")
    } else if url_lower.contains(".mpd")
        || probe.content_type.contains("dash+xml")
        || known_mime_low.contains("dash+xml")
    {
        Some("DASH")
    } else {
        None
    };

    if detected_manifest.is_none()
        && probe.total_size < 512 * 1024
        && (probe.content_type.is_empty()
            || probe.content_type.contains("text/plain")
            || probe.content_type.contains("octet-stream")
            || probe.content_type.contains("xml"))
    {
        if let Ok(peek_resp) = client
            .get(parsed_url.as_str())
            .headers(headers.clone())
            .header(reqwest::header::RANGE, "bytes=0-1023")
            .send()
            .await
        {
            if peek_resp.status().is_success() {
                if let Ok(peek_bytes) = peek_resp.bytes().await {
                    let head_txt = String::from_utf8_lossy(&peek_bytes);
                    let trimmed = head_txt.trim_start_matches('\u{feff}').trim_start();
                    if trimmed.starts_with("#EXTM3U") {
                        detected_manifest = Some("HLS");
                    } else if trimmed.contains("<MPD") && trimmed.contains("dash:schema:mpd") {
                        detected_manifest = Some("DASH");
                    }
                }
            }
        }
    }

    let media_type = if let Some(m) = detected_manifest {
        m
    } else if is_3d {
        "3D MODEL"
    } else if probe.content_type == "image/gif" || url_lower.split('?').next().unwrap_or("").ends_with(".gif") {
        "GIF"
    } else if probe.content_type.starts_with("image/") {
        "IMAGE"
    } else if is_document_mime(&probe.content_type)
        || url_lower
            .split('?')
            .next()
            .and_then(|p| Path::new(p).extension())
            .and_then(|e| e.to_str())
            .map(is_document_ext)
            .unwrap_or(false)
    {
        "DOCUMENT"
    } else {
        "DIRECT"
    };
    {
        *job.media_type.lock() = media_type.into();
    }

    let has_custom_dir = job
        .custom_save_dir
        .lock()
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let effective_base_dir = if has_custom_dir {
        base_dir
    } else if media_type == "3D MODEL" {
        PathBuf::from(&settings.download_dir).join("3D_Models")
    } else if media_type == "IMAGE" || media_type == "GIF" {
        PathBuf::from(&settings.download_dir).join("Images")
    } else if media_type == "DOCUMENT" {
        PathBuf::from(&settings.download_dir).join("Documents")
    } else {
        base_dir
    };

    let existing_dest = job.dest_path.lock().clone();
    let dest_path = if is_resume && !existing_dest.is_empty() {
        PathBuf::from(existing_dest)
    } else {
        let url_leaf = parsed_url
            .path_segments()
            .and_then(|s| s.last())
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .unwrap_or_default();

        let mime_ext = ext_from_content_type(&probe.content_type);
        let cur_fn = job.filename.lock().clone();

        let mut derived = if !cur_fn.is_empty() && cur_fn != "Initializing..." && !cur_fn.starts_with("Resolving ") && !is_generic_url_leaf(&cur_fn) {
            cur_fn
        } else if let Some(cd) = probe.cd_name.clone().filter(|s| !is_generic_url_leaf(s)) {
            cd
        } else if let Some(pt) = job
            .page_title
            .as_deref()
            .map(|t| {
                let ref_host = job_headers_map
                    .get("referer")
                    .and_then(|r| url::Url::parse(r).ok())
                    .and_then(|u| u.host_str().map(|s| s.to_string()))
                    .unwrap_or_else(|| job.host.clone());
                sanitize_filename_stem(&clean_page_title_with_host(t, &ref_host, None))
            })
            .filter(|s| !s.is_empty())
        {
            let hls_want_ts = media_type == "HLS"
                && job
                    .output_format
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case("ts"))
                    .unwrap_or(false);
            let ext = if media_type == "HLS" || media_type == "DASH" {
                if hls_want_ts { "ts" } else { "mp4" }
            } else {
                Path::new(&url_leaf)
                    .extension()
                    .and_then(|e| e.to_str())
                    .filter(|e| e.len() <= 5 && !matches!(e.to_ascii_lowercase().as_str(), "php" | "asp" | "aspx" | "jsp"))
                    .or(mime_ext)
                    .unwrap_or(if job.category == "Video" { "mp4" } else { "bin" })
            };
            format!("{pt}.{ext}")
        } else if !url_leaf.is_empty() {
            url_leaf
        } else {
            format!("download.{}", mime_ext.unwrap_or("bin"))
        };

        if media_type == "HLS" || media_type == "DASH" {
            let want_ext = if media_type == "HLS"
                && job
                    .output_format
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case("ts"))
                    .unwrap_or(false)
            {
                "ts"
            } else {
                "mp4"
            };
            let suffix = format!(".{want_ext}");
            if !derived.to_ascii_lowercase().ends_with(&suffix) {
                let cleaned_base = derived
                    .trim_end_matches(".m3u8")
                    .trim_end_matches(".mpd")
                    .trim_end_matches(".txt")
                    .trim_end_matches(".mp4")
                    .trim_end_matches(".ts");
                derived = format!("{cleaned_base}.{want_ext}");
            }
        } else {
            let cur_ext = Path::new(&derived)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if cur_ext.is_empty() || matches!(cur_ext.as_str(), "php" | "asp" | "aspx" | "jsp" | "cgi") {
                let target_ext = mime_ext.unwrap_or(if job.category == "Video" { "mp4" } else if job.category == "Audio" { "mp3" } else { "bin" });
                let base_no_cgi = if cur_ext.is_empty() {
                    derived.as_str()
                } else {
                    derived.rsplit_once('.').map(|(s, _)| s).unwrap_or(&derived)
                };
                let stem_clean = sanitize_filename_stem(base_no_cgi);
                derived = format!("{stem_clean}.{target_ext}");
            } else {
                // Sanitize slashes inside any title-derived filename while preserving the real extension
                if let Some((stem_part, ext_part)) = derived.rsplit_once('.') {
                    if stem_part.contains('/') || stem_part.contains('\\') {
                        derived = format!("{}.{ext_part}", sanitize_filename_stem(stem_part));
                    }
                }
            }
        }

        let avoid_overwrite = settings.file_conflict_policy != "overwrite";
        if settings.file_conflict_policy == "skip" {
            let probe_p = safe_destination_path(&effective_base_dir, &derived, false)?;
            if probe_p.exists() {
                return Err(anyhow!(
                    "Skipped: '{}' already exists (Conflict Policy = Skip)",
                    probe_p.display()
                ));
            }
        }
        let safe_p = safe_destination_path(&effective_base_dir, &derived, avoid_overwrite)?;
        {
            *job.dest_path.lock() = safe_p.to_string_lossy().to_string();
            *job.filename.lock() = safe_p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download.bin")
                .to_string();
        }
        safe_p
    };

    let meter_handle = spawn_speed_meter(job.clone(), db.clone());

    let mut final_path = if media_type == "HLS" {
        *job.detail.lock() = "Downloading HLS segments across parallel HTTP/1.1 sockets...".into();
        let res = download_hls_stream(
            &client,
            parsed_url.as_str(),
            &headers,
            &dest_path,
            job_lanes_init,
            settings.allow_lan,
            settings.auto_compress_ts,
            job.clone(),
        )
        .await;
        meter_handle.abort();
        res?
    } else if media_type == "DASH" {
        *job.detail.lock() = "Downloading MPEG-DASH video + audio segments...".into();
        let res = download_dash_stream(
            &client,
            parsed_url.as_str(),
            &headers,
            &dest_path,
            job_lanes_init,
            settings.allow_lan,
            job.clone(),
        )
        .await;
        meter_handle.abort();
        res?
    } else {
        let total_size = probe.total_size;
        let prev_etag = job.etag.lock().clone();
        let etag_changed = match (&prev_etag, &probe.etag) {
            (Some(old), Some(new)) => old != new,
            _ => false,
        };

        let can_resume_existing = is_resume
            && probe.supports_ranges
            && !etag_changed
            && total_size > 0
            && dest_path.exists()
            && std::fs::metadata(&dest_path)
                .map(|m| m.len() == total_size)
                .unwrap_or(false)
            && !job.segments.lock().is_empty();

        {
            *job.etag.lock() = probe.etag.clone();
            *job.last_modified.lock() = probe.last_modified.clone();
        }
        job.total_bytes.store(total_size, Ordering::Relaxed);

        if !can_resume_existing {
            check_disk_space_available(&dest_path, total_size, settings.min_free_disk_mb)?;
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&dest_path)
                .context("Failed to create target file")?;
            if total_size > 0 {
                mark_file_sparse(&f);
                f.set_len(total_size)
                    .context("Failed to pre-allocate disk space")?;
            }
            job.downloaded_bytes.store(0, Ordering::Relaxed);
            job.bytes_transferred_meter.store(0, Ordering::Relaxed);
        }

        let target_host = parsed_url.host_str().unwrap_or(&job.host);
        let effective_delay_ms = if connect_delay_ms > 0 {
            connect_delay_ms
        } else if is_h2_auto {
            140
        } else {
            0
        };
        let lane_count = if probe.supports_ranges && total_size >= 1024 * 1024 {
            let desired = job
                .max_connections
                .load(Ordering::Relaxed)
                .clamp(1, 64)
                .min((total_size / (256 * 1024)) as usize)
                .max(1);
            let capped = if is_h2_auto { desired.min(4) } else { desired };
            host_governor().effective_lanes(target_host, capped)
        } else {
            1
        };

        {
            *job.status.lock() = "Downloading".into();
            *job.detail.lock() = if is_h2_auto {
                format!(
                    "HTTP/2 Browser Profile Auto-Fallback ({lane_count} stream{})",
                    if lane_count == 1 { "" } else { "s" }
                )
            } else if using_h2 {
                format!(
                    "Turbo HTTP/2 Multiplexed ({lane_count} stream{})",
                    if lane_count == 1 { "" } else { "s" }
                )
            } else {
                format!(
                    "Turbo-TCP HTTP/1.1 ({lane_count} dedicated socket{})",
                    if lane_count == 1 { "" } else { "s" }
                )
            };
        }
        persist_if_allowed(&db, &job);

        let (speed_cap_bps, _, _) = compute_active_speed_cap(&settings);

        let dl_res = if lane_count == 1 {
            download_single_stream(
                &client,
                parsed_url.as_str(),
                &headers,
                &dest_path,
                &job,
                speed_cap_bps,
            )
            .await
        } else {
            run_turbo_multi_socket_download(
                &client,
                parsed_url.as_str(),
                &headers,
                &dest_path,
                total_size,
                lane_count,
                can_resume_existing,
                settings.allow_lan,
                effective_delay_ms,
                &job,
                speed_cap_bps,
            )
            .await
        };

        meter_handle.abort();
        dl_res?;

        if job.cancel_flag.load(Ordering::Acquire) {
            let _ = std::fs::remove_file(&dest_path);
            return Err(anyhow!("Cancelled"));
        }
        if job.pause_flag.load(Ordering::Acquire) {
            return Err(anyhow!("Paused"));
        }
        dest_path
    };

    if media_type == "DIRECT" && settings.auto_compress_ts && is_ts_video_file(&final_path, &probe.content_type) {
        {
            *job.status.lock() = "Compressing MP4".into();
            *job.detail.lock() = "Converting .TS to compact high-quality MP4...".into();
        }
        let mp4_target = final_path.with_extension("mp4");
        if let Ok(converted) = convert_ts_to_mp4(&final_path, &mp4_target, true).await {
            if converted != final_path {
                let _ = std::fs::remove_file(&final_path);
            }
            final_path = converted;
            if let Ok(meta) = std::fs::metadata(&final_path) {
                job.total_bytes.store(meta.len(), Ordering::Relaxed);
                job.downloaded_bytes.store(meta.len(), Ordering::Relaxed);
            }
            *job.media_type.lock() = "TS->MP4".into();
        }
    }

    finalize_completed_file(&client, &final_path, parsed_url.as_str(), &settings, &db, start_instant, &job).await
}

pub fn build_sequential_segments(total_size: u64, initial_active_lanes: usize) -> Vec<Arc<SharedSegment>> {
    if total_size == 0 {
        return Vec::new();
    }
    let block_size = (total_size / 180).clamp(2 * 1024 * 1024, 8 * 1024 * 1024);
    let mut raw_ranges: Vec<(u64, u64)> = Vec::new();
    let mut off = 0u64;
    while off < total_size {
        let end = (off + block_size - 1).min(total_size - 1);
        raw_ranges.push((off, end));
        off = end + 1;
    }

    let mut ordered: Vec<(u64, u64)> = Vec::with_capacity(raw_ranges.len());
    if raw_ranges.len() >= 2 {
        let head = raw_ranges[0];
        let tail = raw_ranges[raw_ranges.len() - 1];
        ordered.push(head);
        ordered.push(tail);
        for &r in &raw_ranges[1..raw_ranges.len() - 1] {
            ordered.push(r);
        }
    } else {
        ordered = raw_ranges;
    }

    let now_ms = now_epoch_ms();
    ordered
        .into_iter()
        .enumerate()
        .map(|(i, (start, end))| {
            let start_active = i < initial_active_lanes;
            Arc::new(SharedSegment {
                lane_id: i,
                start,
                current: AtomicU64::new(start),
                end: AtomicU64::new(end),
                active: AtomicBool::new(start_active),
                last_byte_ms: AtomicU64::new(now_ms),
                speed_bps: AtomicU64::new(0),
                state_code: AtomicU8::new(SEG_WAITING),
            })
        })
        .collect()
}


/// Multi-Mirror / Multi-Source Turbo Pool:
/// Distributes lanes round-robin across healthy CDN mirrors and automatically shifts
/// lanes away from any mirror returning 429/5xx or stalling (30s cooldown).
pub struct MirrorPool {
    urls: Vec<String>,
    failures: Vec<AtomicU64>,
    cooldown_until_ms: Vec<AtomicU64>,
}

impl MirrorPool {
    pub fn new(primary: String, extra_mirrors: Vec<String>) -> Self {
        let mut urls = Vec::with_capacity(1 + extra_mirrors.len());
        urls.push(primary);
        for m in extra_mirrors {
            let t = m.trim().to_string();
            if !t.is_empty() && !urls.contains(&t) {
                urls.push(t);
            }
        }
        let n = urls.len();
        Self {
            urls,
            failures: (0..n).map(|_| AtomicU64::new(0)).collect(),
            cooldown_until_ms: (0..n).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.urls.len()
    }

    pub fn pick_for_lane(&self, lane_id: usize, attempt: u32) -> (usize, &str) {
        let n = self.urls.len();
        if n <= 1 {
            return (0, &self.urls[0]);
        }
        let now = now_epoch_ms();
        let start = (lane_id + attempt as usize) % n;
        for step in 0..n {
            let idx = (start + step) % n;
            if self.cooldown_until_ms[idx].load(Ordering::Relaxed) <= now {
                return (idx, &self.urls[idx]);
            }
        }
        // If all mirrors are on cooldown, pick the one with fewest recorded failures
        let mut best_idx = 0usize;
        let mut best_f = u64::MAX;
        for i in 0..n {
            let f = self.failures[i].load(Ordering::Relaxed);
            if f < best_f {
                best_f = f;
                best_idx = i;
            }
        }
        (best_idx, &self.urls[best_idx])
    }

    pub fn mark_failed(&self, idx: usize) {
        if idx < self.urls.len() {
            self.failures[idx].fetch_add(1, Ordering::Relaxed);
            self.cooldown_until_ms[idx].store(now_epoch_ms().saturating_add(30_000), Ordering::Relaxed);
        }
    }

    pub fn mark_healthy(&self, idx: usize) {
        if idx < self.urls.len() {
            self.cooldown_until_ms[idx].store(0, Ordering::Relaxed);
        }
    }
}


/// Computes per-worker ramp-up delay so fast CDNs reach full line rate in <250ms while
/// rate-limited or custom-delay hosts still respect polite socket spacing.
pub fn compute_worker_stagger_ms(worker_idx: usize, connect_delay_ms: u64, host_constrained: bool) -> u64 {
    if worker_idx == 0 {
        return 0;
    }
    if connect_delay_ms > 0 {
        return (worker_idx as u64).saturating_mul(connect_delay_ms).min(15_000);
    }
    if host_constrained {
        return (worker_idx as u64).saturating_mul(55).min(1_500);
    }
    // Fast CDN burst: 8ms spacing capped at 220ms total spread across 16-64 lanes
    ((worker_idx as u64).saturating_mul(8)).min(220)
}

#[allow(clippy::too_many_arguments)]
async fn run_turbo_multi_socket_download(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    dest_path: &Path,
    total_size: u64,
    lane_count: usize,
    can_resume_existing: bool,
    allow_lan: bool,
    connect_delay_ms: u64,
    job: &Arc<DownloadJob>,
    speed_cap_bps: u64,
) -> Result<()> {
    // Validate every extra mirror URL through SSRF guard before pooling!
    let raw_mirrors = job.mirrors.lock().clone();
    let mut safe_mirrors = Vec::new();
    for m in raw_mirrors {
        if let Ok(valid) = validate_url_ssrf(&m, allow_lan).await {
            safe_mirrors.push(valid.to_string());
        }
    }
    let mirror_pool = Arc::new(MirrorPool::new(url.to_string(), safe_mirrors));
    if mirror_pool.len() > 1 {
        *job.detail.lock() = format!(
            "Multi-Mirror Turbo-TCP ({} mirrors • {} sockets)",
            mirror_pool.len(),
            lane_count
        );
    }
    let disk_writer = DiskWriter::open(dest_path)?;
    let disk_tx = disk_writer.sender();
    let is_sequential = job.sequential.load(Ordering::Acquire);

    let initial_segs: Vec<Arc<SharedSegment>> = if can_resume_existing {
        let existing = job.segments.lock().clone();
        let mut to_launch = Vec::new();
        for s in existing {
            if s.current.load(Ordering::Acquire) <= s.end.load(Ordering::Acquire) {
                if to_launch.len() < lane_count {
                    s.active.store(true, Ordering::Release);
                    s.last_byte_ms.store(now_epoch_ms(), Ordering::Relaxed);
                    to_launch.push(s);
                } else {
                    s.active.store(false, Ordering::Release);
                }
            }
        }
        to_launch
    } else if is_sequential && total_size >= 4 * 1024 * 1024 {
        let all_seq = build_sequential_segments(total_size, lane_count);
        *job.segments.lock() = all_seq.clone();
        all_seq.into_iter().take(lane_count).collect()
    } else {
        let chunk_size = total_size / lane_count as u64;
        let mut init_segs = Vec::with_capacity(lane_count);
        let now_ms = now_epoch_ms();
        for i in 0..lane_count {
            let start = i as u64 * chunk_size;
            let end = if i == lane_count - 1 {
                total_size - 1
            } else {
                (i as u64 + 1) * chunk_size - 1
            };
            init_segs.push(Arc::new(SharedSegment {
                lane_id: i,
                start,
                current: AtomicU64::new(start),
                end: AtomicU64::new(end),
                active: AtomicBool::new(true),
                last_byte_ms: AtomicU64::new(now_ms),
                speed_bps: AtomicU64::new(0),
                state_code: AtomicU8::new(SEG_WAITING),
            }));
        }
        *job.segments.lock() = init_segs.clone();
        init_segs
    };

    if is_sequential {
        *job.detail.lock() = format!(
            "Preview Mode (Sequential Head+Tail • {} TCP sockets)",
            initial_segs.len()
        );
    }

    let range_rejected = Arc::new(AtomicBool::new(false));
    let live_workers = Arc::new(AtomicUsize::new(0));
    let first_lane_ready = Arc::new(Notify::new());
    let first_lane_ok = Arc::new(AtomicBool::new(false));
    let primary_host = Arc::new(extract_host_from_url(url));
    let mut join_set: JoinSet<Result<()>> = JoinSet::new();

    let spawn_worker = |js: &mut JoinSet<Result<()>>,
                        seg: Arc<SharedSegment>,
                        worker_idx: usize,
                        stagger_ms: u64| {
        let c = client.clone();
        let mp = mirror_pool.clone();
        let h = headers.clone();
        let dtx = disk_tx.clone();
        let j = job.clone();
        let rr = range_rejected.clone();
        let lw = live_workers.clone();
        let flr = first_lane_ready.clone();
        let flok = first_lane_ok.clone();
        let phost = primary_host.clone();

        lw.fetch_add(1, Ordering::AcqRel);
        js.spawn(async move {
            // Connection-0-First warm ramp-up: let Lane 0 verify 206 before bursting Lanes 1..N!
            if worker_idx > 0 {
                if !flok.load(Ordering::Acquire) {
                    let _ = tokio::time::timeout(Duration::from_millis(250), flr.notified()).await;
                }
                if stagger_ms > 0 {
                    sleep_interruptible(Duration::from_millis(stagger_ms), &j).await;
                }
                // If Lane 0 hit a 429 cap while we waited, yield cleanly without hammering the host!
                let allowed_now = host_governor().effective_lanes(&phost, 64);
                if worker_idx >= allowed_now {
                    seg.active.store(false, Ordering::Release);
                    seg.state_code.store(SEG_YIELDED, Ordering::Relaxed);
                    lw.fetch_sub(1, Ordering::AcqRel);
                    return Ok(());
                }
            }
            let mut cur_seg = seg;

            let outcome: Result<()> = loop {
                if j.pause_flag.load(Ordering::Acquire)
                    || j.cancel_flag.load(Ordering::Acquire)
                    || rr.load(Ordering::Acquire)
                {
                    cur_seg.active.store(false, Ordering::Release);
                    break Ok(());
                }

                let cur_workers = lw.load(Ordering::Relaxed).max(1) as u64;
                let per_lane_cap = if speed_cap_bps > 0 {
                    (speed_cap_bps / cur_workers).max(16 * 1024)
                } else {
                    0
                };

                match download_range_lane(
                    &c,
                    &mp,
                    &h,
                    &dtx,
                    &j,
                    &cur_seg,
                    per_lane_cap,
                    worker_idx == 0,
                    &lw,
                    Some((&flok, &flr)),
                )
                .await
                {
                    Ok(LaneOutcome::Completed) => {
                        cur_seg.active.store(false, Ordering::Release);
                    }
                    Ok(LaneOutcome::YieldedToServerCap) => {
                        cur_seg.active.store(false, Ordering::Release);
                        break Ok(());
                    }
                    Ok(LaneOutcome::RangeIgnored) => {
                        rr.store(true, Ordering::Release);
                        cur_seg.active.store(false, Ordering::Release);
                        break Ok(());
                    }
                    Err(e) => {
                        cur_seg.active.store(false, Ordering::Release);
                        if j.active_sockets.load(Ordering::Acquire) >= 2 {
                            break Ok(());
                        }
                        break Err(e);
                    }
                }

                if j.pause_flag.load(Ordering::Acquire)
                    || j.cancel_flag.load(Ordering::Acquire)
                    || rr.load(Ordering::Acquire)
                {
                    break Ok(());
                }

                let target_max = j.max_connections.load(Ordering::Relaxed).clamp(1, 64);
                if lw.load(Ordering::Acquire) > target_max {
                    break Ok(());
                }

                if let Some(next_seg) = claim_or_steal_work(&j) {
                    cur_seg = next_seg;
                } else {
                    break Ok(());
                }
            };

            lw.fetch_sub(1, Ordering::AcqRel);
            outcome
        });
    };

    let host_constrained = host_governor().is_host_constrained(&primary_host);
    for (idx, seg) in initial_segs.into_iter().enumerate() {
        let stagger = compute_worker_stagger_ms(idx, connect_delay_ms, host_constrained);
        spawn_worker(&mut join_set, seg, idx, stagger);
    }

    let mut first_err = None;
    loop {
        if join_set.is_empty() {
            break;
        }
        tokio::select! {
            res = join_set.join_next() => {
                match res {
                    Some(Ok(Ok(()))) => {}
                    Some(Ok(Err(e))) => {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    }
                    Some(Err(e)) => {
                        if first_err.is_none() {
                            first_err = Some(anyhow!("Worker join error: {e}"));
                        }
                    }
                    None => break,
                }
            }
            _ = job.lanes_notify.notified() => {
                if !job.pause_flag.load(Ordering::Acquire)
                    && !job.cancel_flag.load(Ordering::Acquire)
                    && !range_rejected.load(Ordering::Acquire)
                {
                    let target = job.max_connections.load(Ordering::Relaxed).clamp(1, 64);
                    let current = live_workers.load(Ordering::Acquire);
                    if target > current {
                        let to_add = target - current;
                        let mut spawned = 0usize;
                        for k in 0..to_add {
                            if let Some(extra_seg) = claim_or_steal_work(job) {
                                let extra_stagger = compute_worker_stagger_ms(k, connect_delay_ms, host_governor().is_host_constrained(&primary_host));
                                spawn_worker(&mut join_set, extra_seg, current + k, extra_stagger);
                                spawned += 1;
                            } else {
                                break;
                            }
                        }
                        if spawned > 0 {
                            *job.detail.lock() = format!(
                                "Live-scaled to {} TCP sockets (+{} added)",
                                current + spawned,
                                spawned
                            );
                        }
                    }
                }
            }
        }
    }

    drop(disk_tx);
    disk_writer.finish().await?;

    if range_rejected.load(Ordering::Acquire) {
        job.segments.lock().clear();
        job.downloaded_bytes.store(0, Ordering::Relaxed);
        *job.detail.lock() = "Server ignored Range — downloading single stream...".into();
        return download_single_stream(client, url, headers, dest_path, job, speed_cap_bps).await;
    }

    if let Some(e) = first_err {
        return Err(e);
    }

    if !job.pause_flag.load(Ordering::Acquire) && !job.cancel_flag.load(Ordering::Acquire) {
        if let Some(leftover) = claim_unclaimed_segment(job) {
            let cleanup_writer = DiskWriter::open(dest_path)?;
            let cleanup_tx = cleanup_writer.sender();
            let mut cur = leftover;
            loop {
                let one_w = AtomicUsize::new(1);
                match download_range_lane(client, &mirror_pool, headers, &cleanup_tx, job, &cur, speed_cap_bps, true, &one_w, None).await {
                    Ok(LaneOutcome::Completed) => {
                        cur.active.store(false, Ordering::Release);
                    }
                    Ok(LaneOutcome::RangeIgnored) => {
                        drop(cleanup_tx);
                        cleanup_writer.finish().await?;
                        return download_single_stream(client, url, headers, dest_path, job, speed_cap_bps).await;
                    }
                    Ok(LaneOutcome::YieldedToServerCap) => {
                        cur.active.store(false, Ordering::Release);
                        break;
                    }
                    Err(e) => {
                        cur.active.store(false, Ordering::Release);
                        drop(cleanup_tx);
                        let _ = cleanup_writer.finish().await;
                        return Err(e);
                    }
                }
                if let Some(more) = claim_unclaimed_segment(job) {
                    cur = more;
                } else {
                    break;
                }
            }
            drop(cleanup_tx);
            cleanup_writer.finish().await?;
        }
    }

    Ok(())
}

enum LaneOutcome {
    Completed,
    YieldedToServerCap,
    RangeIgnored,
}

fn claim_unclaimed_segment(job: &DownloadJob) -> Option<Arc<SharedSegment>> {
    let segs = job.segments.lock();
    for s in segs.iter() {
        if !s.active.load(Ordering::Acquire) {
            let cur = s.current.load(Ordering::Acquire);
            let end = s.end.load(Ordering::Acquire);
            if cur <= end {
                if s.active
                    .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    s.last_byte_ms.store(now_epoch_ms(), Ordering::Relaxed);
                    return Some(s.clone());
                }
            }
        }
    }
    None
}

/// Priority work scheduler:
/// 1. Claim any unclaimed/yielded segment immediately (left by rate-limited excess lanes).
/// 2. Rescue any stalled active lane (0 bytes for > 5 seconds) by stealing its remaining range.
/// 3. Bisect the largest remaining active lane down to MIN_STEAL_BYTES (256 KB).
fn claim_or_steal_work(job: &DownloadJob) -> Option<Arc<SharedSegment>> {
    // Priority 1: Unclaimed segment
    if let Some(unclaimed) = claim_unclaimed_segment(job) {
        return Some(unclaimed);
    }

    let mut segs = job.segments.lock();
    let now_ms = now_epoch_ms();
    let mut stalled_idx = None;
    let mut stalled_rem = MIN_STEAL_BYTES;
    let mut best_idx = None;
    let mut best_rem = MIN_STEAL_BYTES * 2;

    for (idx, s) in segs.iter().enumerate() {
        if !s.active.load(Ordering::Acquire) {
            continue;
        }
        let cur = s.current.load(Ordering::Acquire);
        let end = s.end.load(Ordering::Acquire);
        if end <= cur {
            continue;
        }
        let rem = end - cur;
        let idle_ms = now_ms.saturating_sub(s.last_byte_ms.load(Ordering::Relaxed));

        if idle_ms > 5_000 && rem > stalled_rem {
            stalled_rem = rem;
            stalled_idx = Some(idx);
        } else if rem > best_rem {
            best_rem = rem;
            best_idx = Some(idx);
        }
    }

    let idx = stalled_idx.or(best_idx)?;
    let victim = &segs[idx];
    let cur = victim.current.load(Ordering::Acquire);
    let old_end = victim.end.load(Ordering::Acquire);
    if old_end <= cur + MIN_STEAL_BYTES {
        return None;
    }

    // If rescuing a stalled lane, steal 75% of its tail; otherwise bisect 50/50
    let split = if stalled_idx.is_some() {
        cur + (old_end - cur) / 4
    } else {
        cur + (old_end - cur) / 2
    };

    if victim
        .end
        .compare_exchange(old_end, split, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return None;
    }

    let new_seg = Arc::new(SharedSegment {
        lane_id: segs.len(),
        start: split + 1,
        current: AtomicU64::new(split + 1),
        end: AtomicU64::new(old_end),
        active: AtomicBool::new(true),
        last_byte_ms: AtomicU64::new(now_ms),
        speed_bps: AtomicU64::new(0),
        state_code: AtomicU8::new(SEG_CONNECTING),
    });
    segs.push(new_seg.clone());
    Some(new_seg)
}

#[allow(clippy::too_many_arguments)]
async fn download_range_lane(
    client: &Client,
    mirrors: &MirrorPool,
    headers: &HeaderMap,
    disk_tx: &mpsc::Sender<(u64, Bytes)>,
    job: &DownloadJob,
    seg: &SharedSegment,
    speed_cap_bps: u64,
    is_leader: bool,
    live_workers: &AtomicUsize,
    first_ready: Option<(&AtomicBool, &Notify)>,
) -> Result<LaneOutcome> {
    let mut attempt = 0u32;

    loop {
        if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
            seg.state_code.store(SEG_PAUSED, Ordering::Relaxed);
            seg.speed_bps.store(0, Ordering::Relaxed);
            return Ok(LaneOutcome::Completed);
        }
        let cur = seg.current.load(Ordering::Acquire);
        let end = seg.end.load(Ordering::Acquire);
        if cur > end {
            seg.state_code.store(SEG_DONE, Ordering::Relaxed);
            seg.speed_bps.store(0, Ordering::Relaxed);
            return Ok(LaneOutcome::Completed);
        }

        let (mirror_idx, target_url) = mirrors.pick_for_lane(seg.lane_id, attempt);
        let req_host = extract_host_from_url(target_url);

        // Wait out any shared per-host cooldown before opening another socket
        let cooldown = host_governor().remaining_cooldown(&req_host);
        if !cooldown.is_zero() {
            if !is_leader && live_workers.load(Ordering::Acquire) > host_governor().effective_lanes(&req_host, 64) {
                seg.state_code.store(SEG_YIELDED, Ordering::Relaxed);
                seg.speed_bps.store(0, Ordering::Relaxed);
                return Ok(LaneOutcome::YieldedToServerCap);
            }
            sleep_interruptible(cooldown, job).await;
            if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
                return Ok(LaneOutcome::Completed);
            }
        }

        seg.state_code.store(SEG_CONNECTING, Ordering::Relaxed);
        let range_hdr = format!("bytes={cur}-{end}");
        let resp_res = client
            .get(target_url)
            .headers(headers.clone())
            .header(RANGE, range_hdr)
            .send()
            .await;

        let resp = match resp_res {
            Ok(r) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT => {
                mirrors.mark_healthy(mirror_idx);
                host_governor().record_success(&req_host);
                if let Some((ok_flag, notify)) = first_ready {
                    if !ok_flag.swap(true, Ordering::AcqRel) {
                        notify.notify_waiters();
                    }
                }
                r
            }
            Ok(r) if r.status() == reqwest::StatusCode::OK => {
                if mirrors.len() > 1 {
                    mirrors.mark_failed(mirror_idx);
                    attempt += 1;
                    if attempt <= MAX_RETRIES_PER_LANE {
                        continue;
                    }
                }
                if let Some((ok_flag, notify)) = first_ready {
                    if !ok_flag.swap(true, Ordering::AcqRel) {
                        notify.notify_waiters();
                    }
                }
                return Ok(LaneOutcome::RangeIgnored);
            }
            Ok(r) if r.status().as_u16() == 503 && detect_block_or_challenge(r.status(), r.headers()).is_some() => {
                let hint = detect_block_or_challenge(r.status(), r.headers()).unwrap_or_else(|| "challenge".into());
                return Err(anyhow!("HTTP 503 ({hint}) on lane {}", seg.lane_id));
            }
            Ok(r) if r.status().as_u16() == 429 || r.status().as_u16() == 503 || r.status().is_server_error() => {
                let status_code = r.status();
                let ra = parse_retry_after_secs(r.headers());
                mirrors.mark_failed(mirror_idx);
                if mirrors.len() > 1 && attempt < MAX_RETRIES_PER_LANE {
                    attempt += 1;
                    continue;
                }
                let active_now = job.active_sockets.load(Ordering::Acquire);
                let wait_dur = host_governor().record_rate_limit(&req_host, ra, active_now);
                let safe_cap = host_governor().effective_lanes(&req_host, 64);

                // Non-leader lanes yield IMMEDIATELY when server enforces a lower socket limit!
                if !is_leader && (active_now >= 1 || live_workers.load(Ordering::Acquire) > safe_cap) {
                    *job.detail.lock() = format!(
                        "Auto-tuned to {safe_cap} optimal socket{} (HTTP {} rate-limit handled)",
                        if safe_cap == 1 { "" } else { "s" },
                        status_code.as_u16()
                    );
                    seg.state_code.store(SEG_YIELDED, Ordering::Relaxed);
                    seg.speed_bps.store(0, Ordering::Relaxed);
                    return Ok(LaneOutcome::YieldedToServerCap);
                }

                // Leader lane ALWAYS waits out Retry-After / backoff cleanly so the download succeeds!
                attempt += 1;
                if attempt > MAX_RETRIES_PER_LANE {
                    return Err(anyhow!("HTTP {} after {} retries", status_code, MAX_RETRIES_PER_LANE));
                }
                *job.detail.lock() = format!(
                    "Rate-limited (HTTP {}) — auto-throttled to {} socket{}, retrying in {:.1}s ({}/{})...",
                    status_code.as_u16(),
                    safe_cap,
                    if safe_cap == 1 { "" } else { "s" },
                    wait_dur.as_secs_f64(),
                    attempt,
                    MAX_RETRIES_PER_LANE
                );
                sleep_interruptible(wait_dur, job).await;
                continue;
            }
            Ok(r) => {
                let st = r.status();
                let block_hint = detect_block_or_challenge(st, r.headers());
                if mirrors.len() > 1 && attempt < MAX_RETRIES_PER_LANE {
                    mirrors.mark_failed(mirror_idx);
                    attempt += 1;
                    continue;
                }
                if let Some(hint) = block_hint {
                    if !is_leader && job.active_sockets.load(Ordering::Acquire) >= 1 {
                        seg.state_code.store(SEG_YIELDED, Ordering::Relaxed);
                        seg.speed_bps.store(0, Ordering::Relaxed);
                        return Ok(LaneOutcome::YieldedToServerCap);
                    }
                    return Err(anyhow!("HTTP {} ({hint}) on lane {}", st.as_u16(), seg.lane_id));
                }
                return Err(anyhow!("HTTP {} on lane {}", st, seg.lane_id));
            }
            Err(e) => {
                mirrors.mark_failed(mirror_idx);
                attempt += 1;
                if mirrors.len() > 1 && attempt <= MAX_RETRIES_PER_LANE {
                    continue;
                }
                if !is_leader && attempt >= 2 && job.active_sockets.load(Ordering::Acquire) >= 2 {
                    seg.state_code.store(SEG_YIELDED, Ordering::Relaxed);
                    return Ok(LaneOutcome::YieldedToServerCap);
                }
                if attempt > MAX_RETRIES_PER_LANE {
                    return Err(e.into());
                }
                sleep_interruptible(Duration::from_millis(350 * 2u64.pow(attempt.min(4))), job).await;
                continue;
            }
        };

        // Mark this independent TCP socket as healthy & actively transferring
        seg.state_code.store(SEG_RECEIVING, Ordering::Relaxed);
        job.active_sockets.fetch_add(1, Ordering::AcqRel);
        let mut stream = resp.bytes_stream();
        let mut offset = cur;
        let mut window_start = Instant::now();
        let mut window_bytes = 0u64;
        let mut stalled_out = false;

        // Per-lane 512 KB contiguous write-coalescing buffer:
        // Cuts channel sends, Win32 seek_write() syscalls, and real-time AV write hooks by ~32x!
        let mut coalesce_buf = BytesMut::with_capacity(LANE_COALESCE_BYTES + 65_536);
        let mut coalesce_start = offset;
        let mut unclocked_bytes = 0u64;

        loop {
            if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
                if !coalesce_buf.is_empty() {
                    let block = coalesce_buf.split().freeze();
                    let _ = disk_tx.send((coalesce_start, block)).await;
                }
                job.active_sockets.fetch_sub(1, Ordering::AcqRel);
                return Ok(LaneOutcome::Completed);
            }

            let next_chunk = tokio::time::timeout(
                Duration::from_secs(STALL_CHUNK_TIMEOUT_SECS),
                stream.next(),
            )
            .await;

            let chunk = match next_chunk {
                Ok(Some(Ok(c))) => c,
                Ok(Some(Err(_))) => break,
                Ok(None) => break,
                Err(_) => {
                    seg.state_code.store(SEG_STALLED, Ordering::Relaxed);
                    seg.speed_bps.store(0, Ordering::Relaxed);
                    mirrors.mark_failed(mirror_idx);
                    stalled_out = true;
                    break;
                }
            };

            let live_end = seg.end.load(Ordering::Acquire);
            if offset > live_end {
                break;
            }
            let allowed = ((live_end - offset) + 1) as usize;
            let to_write = chunk.len().min(allowed);
            if to_write == 0 {
                break;
            }

            if coalesce_buf.is_empty() {
                coalesce_start = offset;
            }
            coalesce_buf.extend_from_slice(&chunk[..to_write]);

            offset += to_write as u64;
            unclocked_bytes += to_write as u64;
            seg.current.store(offset, Ordering::Release);
            job.downloaded_bytes.fetch_add(to_write as u64, Ordering::Relaxed);
            job.bytes_transferred_meter.fetch_add(to_write as u64, Ordering::Relaxed);

            if unclocked_bytes >= 131_072 {
                seg.last_byte_ms.store(now_epoch_ms(), Ordering::Relaxed);
                unclocked_bytes = 0;
            }

            if coalesce_buf.len() >= LANE_COALESCE_BYTES {
                let block = coalesce_buf.split().freeze();
                if disk_tx.send((coalesce_start, block)).await.is_err() {
                    job.active_sockets.fetch_sub(1, Ordering::AcqRel);
                    return Err(anyhow!("Disk writer closed unexpectedly"));
                }
                coalesce_start = offset;
                seg.last_byte_ms.store(now_epoch_ms(), Ordering::Relaxed);
                unclocked_bytes = 0;
            }

            let live_global = live_global_speed_cap_bps();
            let job_cap = job.speed_limit_bps.load(Ordering::Relaxed);
            let active_cnt = job.active_sockets.load(Ordering::Relaxed).max(1);
            let dyn_cap = combine_effective_lane_cap(live_global, job_cap, active_cnt);
            let eff_cap = if live_global > 0 {
                dyn_cap
            } else {
                match (speed_cap_bps, dyn_cap) {
                    (0, b) => b,
                    (a, 0) => a,
                    (a, b) => a.min(b),
                }
            };
            if eff_cap > 0 {
                window_bytes += to_write as u64;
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

            if to_write < allowed && offset > seg.end.load(Ordering::Acquire) {
                break;
            }
            if offset > live_end {
                break;
            }
        }

        // Flush any trailing coalesced bytes before exiting the socket stream!
        if !coalesce_buf.is_empty() {
            let block = coalesce_buf.split().freeze();
            if disk_tx.send((coalesce_start, block)).await.is_err() {
                job.active_sockets.fetch_sub(1, Ordering::AcqRel);
                return Err(anyhow!("Disk writer closed unexpectedly"));
            }
            seg.last_byte_ms.store(now_epoch_ms(), Ordering::Relaxed);
        }

        job.active_sockets.fetch_sub(1, Ordering::AcqRel);

        if seg.current.load(Ordering::Acquire) > seg.end.load(Ordering::Acquire) {
            seg.state_code.store(SEG_DONE, Ordering::Relaxed);
            seg.speed_bps.store(0, Ordering::Relaxed);
            return Ok(LaneOutcome::Completed);
        }
        if stalled_out && job.active_sockets.load(Ordering::Acquire) >= 4 {
            return Ok(LaneOutcome::YieldedToServerCap);
        }
        attempt += 1;
        if attempt > MAX_RETRIES_PER_LANE {
            return Err(anyhow!("Lane {} stalled after retries", seg.lane_id));
        }
    }
}

async fn download_single_stream(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    dest_path: &Path,
    job: &DownloadJob,
    speed_cap_bps: u64,
) -> Result<()> {
    use std::io::{Seek, SeekFrom};

    const MAX_SINGLE_RETRIES: u32 = 7;
    let mut attempt = 0u32;
    let mut active_url = url.to_string();
    let mut offset = 0u64;
    let mut expected_total = job.total_bytes.load(Ordering::Relaxed);

    loop {
        if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
            job.active_sockets.store(0, Ordering::Relaxed);
            return Ok(());
        }

        let host = extract_host_from_url(&active_url);
        let cooldown = host_governor().remaining_cooldown(&host);
        if !cooldown.is_zero() {
            *job.detail.lock() = format!(
                "Waiting {:.1}s for host rate-limit window...",
                cooldown.as_secs_f64()
            );
            sleep_interruptible(cooldown, job).await;
            if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
                return Ok(());
            }
        }

        let mut req_builder = client.get(&active_url).headers(headers.clone());
        if offset > 0 {
            req_builder = req_builder.header(RANGE, format!("bytes={offset}-"));
        }

        let resp = match req_builder.send().await {
            Ok(r) if r.status().is_success() => {
                host_governor().record_success(&host);
                let final_u = r.url().to_string();
                if !final_u.is_empty() {
                    active_url = final_u;
                }
                r
            }
            Ok(r) if detect_block_or_challenge(r.status(), r.headers()).is_some() => {
                let st = r.status();
                let hint = detect_block_or_challenge(st, r.headers()).unwrap_or_else(|| "HTTP 403 Forbidden".into());
                return Err(anyhow!("HTTP {} ({hint})", st.as_u16()));
            }
            Ok(r) if r.status().as_u16() == 429 || r.status().as_u16() == 503 || r.status().is_server_error() => {
                let st = r.status();
                let ra = parse_retry_after_secs(r.headers());
                let wait_dur = host_governor().record_rate_limit(&host, ra, 0);
                attempt += 1;
                if attempt > MAX_SINGLE_RETRIES {
                    return Err(anyhow!("HTTP {} after {} retries", st, MAX_SINGLE_RETRIES));
                }
                *job.detail.lock() = format!(
                    "Rate-limited (HTTP {}) — retrying in {:.1}s ({}/{}) • click Refresh Address to swap link...",
                    st.as_u16(),
                    wait_dur.as_secs_f64(),
                    attempt,
                    MAX_SINGLE_RETRIES
                );
                sleep_interruptible(wait_dur, job).await;
                continue;
            }
            Ok(r) => return Err(anyhow!("HTTP {}", r.status())),
            Err(e) => {
                attempt += 1;
                if attempt > MAX_SINGLE_RETRIES {
                    return Err(e.into());
                }
                let wait = Duration::from_millis(600 * 2u64.pow(attempt.min(4)));
                *job.detail.lock() = format!(
                    "Network hiccup — reconnecting in {:.1}s ({}/{})...",
                    wait.as_secs_f64(),
                    attempt,
                    MAX_SINGLE_RETRIES
                );
                sleep_interruptible(wait, job).await;
                continue;
            }
        };

        let is_partial = resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if is_partial {
            if let Some(cr) = resp.headers().get(CONTENT_RANGE).and_then(|v| v.to_str().ok()) {
                if let Some(tot) = cr.split('/').nth(1).and_then(|s| s.trim().parse::<u64>().ok()) {
                    expected_total = tot;
                    job.total_bytes.store(tot, Ordering::Relaxed);
                }
            }
        } else {
            // Server returned 200 OK -> reset offset to 0
            offset = 0;
            job.downloaded_bytes.store(0, Ordering::Relaxed);
            if let Some(cl) = resp.content_length() {
                if cl > 0 {
                    expected_total = cl;
                    job.total_bytes.store(cl, Ordering::Relaxed);
                }
            }
        }

        let file = if is_partial && offset > 0 && dest_path.exists() {
            let mut f = OpenOptions::new().write(true).open(dest_path)?;
            f.seek(SeekFrom::Start(offset))?;
            f
        } else {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(dest_path)?
        };
        let mut writer = BufWriter::with_capacity(WRITE_BUF_SIZE, file);
        let mut stream = resp.bytes_stream();
        let mut window_start = Instant::now();
        let mut window_bytes = 0u64;
        let mut stream_broken = false;

        *job.status.lock() = "Downloading".into();
        *job.detail.lock() = "Active (1 resilient socket)".into();
        job.active_sockets.store(1, Ordering::Relaxed);

        while let Some(chunk_res) = stream.next().await {
            if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
                break;
            }
            let data = match chunk_res {
                Ok(d) => d,
                Err(_) => {
                    stream_broken = true;
                    break;
                }
            };
            writer.write_all(&data)?;
            let n = data.len() as u64;
            offset += n;
            job.downloaded_bytes.store(offset, Ordering::Relaxed);
            job.bytes_transferred_meter.fetch_add(n, Ordering::Relaxed);

            let live_global = live_global_speed_cap_bps();
            let job_cap = job.speed_limit_bps.load(Ordering::Relaxed);
            let eff_global = if live_global > 0 { live_global } else { speed_cap_bps };
            let eff_cap = match (eff_global, job_cap) {
                (0, b) => b,
                (a, 0) => a,
                (a, b) => a.min(b),
            };
            if eff_cap > 0 {
                window_bytes += n;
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

        job.active_sockets.store(0, Ordering::Relaxed);
        writer.flush()?;

        if job.pause_flag.load(Ordering::Acquire) || job.cancel_flag.load(Ordering::Acquire) {
            return Ok(());
        }

        if stream_broken && (expected_total == 0 || offset < expected_total) {
            attempt += 1;
            if attempt <= MAX_SINGLE_RETRIES {
                sleep_interruptible(Duration::from_millis(800 * attempt as u64), job).await;
                continue;
            }
            return Err(anyhow!("Connection dropped at {offset} bytes after retries"));
        }

        if expected_total == 0 {
            job.total_bytes.store(offset, Ordering::Relaxed);
        }
        return Ok(());
    }
}

async fn finalize_completed_file(
    client: &Client,
    final_path: &Path,
    source_url: &str,
    settings: &AppSettings,
    db: &Database,
    started_at: Instant,
    job: &Arc<DownloadJob>,
) -> Result<()> {
    {
        *job.status.lock() = "Verifying".into();
        *job.detail.lock() = "Computing SHA-256 checksum & applying security checks...".into();
        *job.dest_path.lock() = final_path.to_string_lossy().to_string();
        if let Some(name) = final_path.file_name().and_then(|n| n.to_str()) {
            *job.filename.lock() = name.to_string();
        }
    }
    apply_mark_of_the_web(final_path, source_url);

    let hash_path = final_path.to_path_buf();
    let digest = tokio::task::spawn_blocking(move || compute_sha256(&hash_path)).await??;
    {
        *job.sha256.lock() = Some(digest);
    }

    let mut checksum_note = String::new();
    let expected_opt = job.expected_checksum.lock().clone();
    if let Some(exp_raw) = expected_opt.filter(|s| !s.trim().is_empty()) {
        let vp = final_path.to_path_buf();
        if let Ok(Ok((matched, algo_lbl, _computed))) =
            tokio::task::spawn_blocking(move || verify_file_checksum(&vp, &exp_raw)).await
        {
            if matched {
                *job.checksum_status.lock() = "Verified".into();
                checksum_note = format!(" • {algo_lbl} Verified ✓");
            } else {
                *job.checksum_status.lock() = "Mismatch".into();
                checksum_note = format!(" • {algo_lbl} MISMATCH ✗");
            }
        }
    }

    let mut scan_note = String::new();
    if settings.auto_defender_scan {
        if let Ok(outcome) = scan_with_defender(final_path).await {
            match outcome {
                DefenderScanResult::Clean => {
                    scan_note = " • Defender Verified Clean".into();
                }
                DefenderScanResult::ThreatFound(msg) => {
                    *job.status.lock() = "Flagged by Defender".into();
                    *job.detail.lock() = msg;
                    return Ok(());
                }
                DefenderScanResult::Skipped(_) => {
                    scan_note = " • Protected by OS/Local AV".into();
                }
            }
        }
    }

    let mut extract_note = String::new();
    if settings.auto_extract_archives && is_extractable_archive(final_path) {
        {
            *job.status.lock() = "Extracting".into();
            *job.detail.lock() = "Auto-extracting archive with Zip-Slip protection & DPAPI Vault...".into();
        }
        let mut pws = Vec::new();
        if let Ok(secrets) = db.list_archive_password_secrets() {
            for s in secrets {
                if let Ok(cipher) = hex::decode(s.password_dpapi_hex.trim()) {
                    if let Ok(plain) = dpapi_unprotect(&cipher) {
                        if let Ok(pw_str) = String::from_utf8(plain) {
                            pws.push(pw_str);
                        }
                    }
                }
            }
        }
        match extract_archive_safe(final_path, &pws, settings.delete_archive_after_extract).await {
            Ok(outcome) => {
                extract_note = format!(
                    " • Extracted ({}{}{})",
                    outcome.tool_used,
                    if outcome.used_password { " + DPAPI PW" } else { "" },
                    if outcome.deleted_source { ", archive cleaned" } else { "" }
                );
            }
            Err(e) => {
                extract_note = format!(" • Extract skipped: {e}");
            }
        }
    }

    let peak_bps = job.peak_bps.load(Ordering::Relaxed);
    let peak_mb = peak_bps as f64 / 1_048_576.0;
    let total_bytes = std::fs::metadata(final_path)
        .map(|m| m.len())
        .unwrap_or_else(|_| job.total_bytes.load(Ordering::Relaxed));
    let sha_str = job.sha256.lock().clone().unwrap_or_default();

    {
        *job.status.lock() = "Completed".into();
        *job.detail.lock() = format!(
            "Saved to {} • Peak {:.2} MB/s{}{}{}",
            final_path.display(),
            peak_mb,
            checksum_note,
            extract_note,
            scan_note
        );
    }

    if !job.incognito {
        let _ = db.record_transfer_stat(
            &job.id,
            &job.host,
            &job.category,
            total_bytes,
            peak_bps,
            started_at.elapsed().as_secs_f64(),
        );
    }

    spawn_post_download_hooks(
        client.clone(),
        settings.clone(),
        final_path,
        job.id.clone(),
        job.category.clone(),
        source_url.to_string(),
        total_bytes,
        peak_bps,
        sha_str,
    );
    Ok(())
}

fn compute_sha256(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

/// Instant native-Rust multi-TCP downloader for pre-probed YouTube/Vimeo/etc. stream URLs.
async fn download_cached_stream_pair(
    client: &Client,
    db: &Arc<Database>,
    settings: &AppSettings,
    target_dir: &Path,
    pair: &CachedStreamPair,
    requested_out_fmt: Option<&str>,
    job: &Arc<DownloadJob>,
) -> Result<PathBuf> {
    let headers = build_header_map(&pair.headers);
    let out_ext = match requested_out_fmt {
        Some(f) if !f.is_empty() && f != "auto" => f.to_string(),
        _ => pair.ext.clone(),
    };
    let raw_title = if !pair.title.trim().is_empty() && pair.title.trim().to_ascii_lowercase() != "youtube" {
        pair.title.as_str()
    } else {
        job.page_title.as_deref().unwrap_or("video")
    };
    let clean_title = sanitize_filename_stem(&clean_page_title_with_host(raw_title, "youtube.com", Some("YouTube")));
    let final_dest = safe_destination_path(target_dir, &format!("{clean_title}.{out_ext}"), true)?;

    {
        *job.filename.lock() = final_dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("video.mp4")
            .to_string();
        *job.dest_path.lock() = final_dest.to_string_lossy().to_string();
        *job.media_type.lock() = format!("TURBO {}", out_ext.to_uppercase());
        *job.status.lock() = "Downloading".into();
        *job.detail.lock() = "Direct multi-TCP native Rust stream (HTTP/1.1)...".into();
    }

    let meter_handle = spawn_speed_meter(job.clone(), db.clone());

    let (speed_cap_bps, _, _) = compute_active_speed_cap(&settings);

    let res: Result<PathBuf> = if let Some(aurl) = &pair.audio_url {
        let v_tmp = final_dest.with_extension("v_part.tmp");
        let a_tmp = final_dest.with_extension("a_part.tmp");

        let (vp, ap) = tokio::try_join!(
            probe_target(client, &pair.video_url, &headers),
            probe_target(client, aurl, &headers)
        )?;

        if vp.total_size == 0 || ap.total_size == 0 {
            let _ = std::fs::remove_file(&v_tmp);
            let _ = std::fs::remove_file(&a_tmp);
            return Err(anyhow!("Direct stream probe returned zero length"));
        }

        job.total_bytes.store(vp.total_size + ap.total_size, Ordering::Relaxed);
        job.downloaded_bytes.store(0, Ordering::Relaxed);
        job.bytes_transferred_meter.store(0, Ordering::Relaxed);

        let v_lanes = job.max_connections.load(Ordering::Relaxed).clamp(4, 48).saturating_sub(4).max(4);
        let a_lanes = 4usize;

        let dl_res = tokio::try_join!(
            download_fast_multi_lane(client, &pair.video_url, &headers, &v_tmp, vp.total_size, vp.supports_ranges, v_lanes, job, speed_cap_bps),
            download_fast_multi_lane(client, aurl, &headers, &a_tmp, ap.total_size, ap.supports_ranges, a_lanes, job, 0)
        );

        match dl_res {
            Ok(_) => {
                if job.cancel_flag.load(Ordering::Acquire) {
                    let _ = std::fs::remove_file(&v_tmp);
                    let _ = std::fs::remove_file(&a_tmp);
                    Err(anyhow!("Cancelled"))
                } else if job.pause_flag.load(Ordering::Acquire) {
                    Err(anyhow!("Paused"))
                } else {
                *job.status.lock() = "Muxing".into();
                *job.detail.lock() = "Lossless FFmpeg video + audio merge...".into();
                let muxed = mux_dash_streams(&v_tmp, &a_tmp, &final_dest).await;
                let _ = std::fs::remove_file(&v_tmp);
                let _ = std::fs::remove_file(&a_tmp);
                let out_p = muxed?;
                if let Ok(m) = std::fs::metadata(&out_p) {
                    job.total_bytes.store(m.len(), Ordering::Relaxed);
                    job.downloaded_bytes.store(m.len(), Ordering::Relaxed);
                }
                Ok(out_p)
                }
            }
            Err(e) => {
                let _ = std::fs::remove_file(&v_tmp);
                let _ = std::fs::remove_file(&a_tmp);
                Err(e)
            }
        }
    } else {
        let vp = probe_target(client, &pair.video_url, &headers).await?;
        if vp.total_size > 0 {
            job.total_bytes.store(vp.total_size, Ordering::Relaxed);
        }
        job.downloaded_bytes.store(0, Ordering::Relaxed);
        job.bytes_transferred_meter.store(0, Ordering::Relaxed);

        let needs_audio_conv = matches!(out_ext.as_str(), "mp3" | "flac" | "wav" | "opus" | "ogg")
            && out_ext != pair.ext;
        let dl_target = if needs_audio_conv {
            final_dest.with_extension("raw_audio.tmp")
        } else {
            final_dest.clone()
        };

        download_fast_multi_lane(
            client,
            &pair.video_url,
            &headers,
            &dl_target,
            vp.total_size,
            vp.supports_ranges,
            job.max_connections.load(Ordering::Relaxed).clamp(1, 48),
            job,
            speed_cap_bps,
        )
        .await?;

        if job.cancel_flag.load(Ordering::Acquire) {
            let _ = std::fs::remove_file(&dl_target);
            Err(anyhow!("Cancelled"))
        } else if job.pause_flag.load(Ordering::Acquire) {
            Err(anyhow!("Paused"))
        } else if needs_audio_conv {
            *job.status.lock() = "Muxing".into();
            *job.detail.lock() = format!("Converting audio to {} via FFmpeg...", out_ext.to_uppercase());
            let conv = convert_audio_file(&dl_target, &final_dest, &out_ext).await;
            let _ = std::fs::remove_file(&dl_target);
            let out_p = conv?;
            if let Ok(m) = std::fs::metadata(&out_p) {
                job.total_bytes.store(m.len(), Ordering::Relaxed);
                job.downloaded_bytes.store(m.len(), Ordering::Relaxed);
            }
            Ok(out_p)
        } else {
            Ok(final_dest)
        }
    };

    meter_handle.abort();
    res
}

async fn download_fast_multi_lane(
    client: &Client,
    url: &str,
    headers: &HeaderMap,
    dest_path: &Path,
    total_size: u64,
    supports_ranges: bool,
    desired_lanes: usize,
    job: &Arc<DownloadJob>,
    speed_cap_bps: u64,
) -> Result<()> {
    let f = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(dest_path)?;
    if total_size > 0 {
        mark_file_sparse(&f);
        f.set_len(total_size)?;
    }
    drop(f);

    let lane_count = if supports_ranges && total_size >= 1024 * 1024 {
        desired_lanes.clamp(1, 48).min((total_size / (256 * 1024)) as usize).max(1)
    } else {
        1
    };

    if lane_count == 1 {
        return download_single_stream(client, url, headers, dest_path, job, speed_cap_bps).await;
    }

    let disk_writer = DiskWriter::open(dest_path)?;
    let disk_tx = disk_writer.sender();

    let chunk_size = total_size / lane_count as u64;
    let now_ms = now_epoch_ms();
    let mut segs = Vec::with_capacity(lane_count);
    for i in 0..lane_count {
        let start = i as u64 * chunk_size;
        let end = if i == lane_count - 1 { total_size - 1 } else { (i as u64 + 1) * chunk_size - 1 };
        segs.push(Arc::new(SharedSegment {
            lane_id: i,
            start,
            current: AtomicU64::new(start),
            end: AtomicU64::new(end),
            active: AtomicBool::new(true),
            last_byte_ms: AtomicU64::new(now_ms),
            speed_bps: AtomicU64::new(0),
            state_code: AtomicU8::new(SEG_WAITING),
        }));
    }
    let local_segs = Arc::new(Mutex::new(segs.clone()));
    {
        let mut lock = job.segments.lock();
        if lock.is_empty() {
            *lock = segs.clone();
        }
    }

    let per_lane_cap = if speed_cap_bps > 0 { (speed_cap_bps / lane_count as u64).max(16 * 1024) } else { 0 };
    let range_rejected = Arc::new(AtomicBool::new(false));
    let live_w = Arc::new(AtomicUsize::new(lane_count));
    let mut handles = Vec::new();

    for (idx, seg) in segs.into_iter().enumerate() {
        let c = client.clone();
        let u = url.to_string();
        let h = headers.clone();
        let dtx = disk_tx.clone();
        let j = job.clone();
        let rr = range_rejected.clone();
        let lw = live_w.clone();
        let lsegs = local_segs.clone();
        handles.push(tokio::spawn(async move {
            let stagger = compute_worker_stagger_ms(idx, 0, false);
            if stagger > 0 {
                tokio::time::sleep(Duration::from_millis(stagger)).await;
            }
            let single_mp = MirrorPool::new(u, Vec::new());
            let mut cur_seg = seg;
            let res: Result<()> = loop {
                if j.pause_flag.load(Ordering::Acquire)
                    || j.cancel_flag.load(Ordering::Acquire)
                    || rr.load(Ordering::Acquire)
                {
                    cur_seg.active.store(false, Ordering::Release);
                    break Ok(());
                }
                match download_range_lane(&c, &single_mp, &h, &dtx, &j, &cur_seg, per_lane_cap, idx == 0, &lw, None).await {
                    Ok(LaneOutcome::Completed) => {
                        cur_seg.active.store(false, Ordering::Release);
                    }
                    Ok(LaneOutcome::YieldedToServerCap) => {
                        cur_seg.active.store(false, Ordering::Release);
                        break Ok(());
                    }
                    Ok(LaneOutcome::RangeIgnored) => {
                        cur_seg.active.store(false, Ordering::Release);
                        rr.store(true, Ordering::Release);
                        break Ok(());
                    }
                    Err(e) => {
                        cur_seg.active.store(false, Ordering::Release);
                        break Err(e);
                    }
                }
                if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                    break Ok(());
                }
                // Dynamic tail work-stealing inside fast multi-lane streams so slow edge sockets never drag!
                let stolen = {
                    let mut guard = lsegs.lock();
                    let mut best_i = None;
                    let mut best_rem = MIN_STEAL_BYTES * 2;
                    for (si, s) in guard.iter().enumerate() {
                        if !s.active.load(Ordering::Acquire) {
                            continue;
                        }
                        let sc = s.current.load(Ordering::Acquire);
                        let se = s.end.load(Ordering::Acquire);
                        if se > sc && (se - sc) > best_rem {
                            best_rem = se - sc;
                            best_i = Some(si);
                        }
                    }
                    if let Some(bi) = best_i {
                        let victim = &guard[bi];
                        let vc = victim.current.load(Ordering::Acquire);
                        let ve = victim.end.load(Ordering::Acquire);
                        let split = vc + (ve - vc) / 2;
                        if ve > vc + MIN_STEAL_BYTES
                            && victim.end.compare_exchange(ve, split, Ordering::AcqRel, Ordering::Acquire).is_ok()
                        {
                            let ns = Arc::new(SharedSegment {
                                lane_id: guard.len(),
                                start: split + 1,
                                current: AtomicU64::new(split + 1),
                                end: AtomicU64::new(ve),
                                active: AtomicBool::new(true),
                                last_byte_ms: AtomicU64::new(now_epoch_ms()),
                                speed_bps: AtomicU64::new(0),
                                state_code: AtomicU8::new(SEG_CONNECTING),
                            });
                            guard.push(ns.clone());
                            Some(ns)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(next_s) = stolen {
                    cur_seg = next_s;
                } else {
                    break Ok(());
                }
            };
            lw.fetch_sub(1, Ordering::AcqRel);
            res
        }));
    }

    drop(disk_tx);

    let mut first_err = None;
    for h in handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => if first_err.is_none() { first_err = Some(e); },
            Err(e) => if first_err.is_none() { first_err = Some(anyhow!("Join error: {e}")); },
        }
    }

    disk_writer.finish().await?;

    if range_rejected.load(Ordering::Acquire) {
        return download_single_stream(client, url, headers, dest_path, job, speed_cap_bps).await;
    }
    if let Some(e) = first_err {
        return Err(e);
    }
    Ok(())
}

async fn fast_scan_html_media(
    client: &Client,
    page_url: &str,
    headers: &HeaderMap,
) -> Result<(Option<String>, Vec<String>)> {
    let resp = client.get(page_url).headers(headers.clone()).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {}", resp.status()));
    }
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::with_capacity(131_072);
    while let Some(chunk) = stream.next().await {
        let data = chunk?;
        let rem = 512 * 1024usize.saturating_sub(buf.len());
        if rem == 0 {
            break;
        }
        buf.extend_from_slice(&data[..data.len().min(rem)]);
    }
    let raw_html = String::from_utf8_lossy(&buf);
    let page_host = url::Url::parse(page_url).ok().and_then(|u| u.host_str().map(|s| s.to_string())).unwrap_or_default();
    let title = extract_html_title(&raw_html, &page_host);
    let unescaped = raw_html.replace("\\/", "/");
    let mut urls = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for token in unescaped.split(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\n' | '\r' | '\t' | ',' | ')' | '(')) {
        if !(token.starts_with("https://") || token.starts_with("http://")) {
            continue;
        }
        let clean = token.trim_end_matches(|c: char| matches!(c, '\\' | ';' | '}'));
        let path_part = clean.split('?').next().unwrap_or("").to_ascii_lowercase();
        let is_video = path_part.ends_with(".mp4")
            || path_part.ends_with(".m3u8")
            || path_part.ends_with(".mpd")
            || path_part.ends_with(".webm")
            || path_part.ends_with(".mkv")
            || path_part.ends_with(".mov");
        if !is_video {
            continue;
        }
        if seen.insert(clean.to_string()) {
            urls.push(clean.to_string());
        }
    }

    urls.sort_by_key(|u| {
        let l = u.to_ascii_lowercase();
        if l.contains("preview") || l.contains("thumb") || l.contains("trailer") {
            2
        } else if l.contains(".mp4") {
            0
        } else {
            1
        }
    });

    Ok((title, urls))
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    collapse_spaces(&decode_html_entities(&out))
}

fn extract_meta_content(html: &str, lower: &str, needle: &str) -> Option<String> {
    let mut cursor = 0usize;
    while let Some(pos) = lower[cursor..].find("<meta") {
        let tag_start = cursor + pos;
        let tag_end = lower[tag_start..].find('>')? + tag_start + 1;
        let tag_low = &lower[tag_start..tag_end];
        if tag_low.contains(needle) {
            if let Some(c_pos) = tag_low.find("content=") {
                let val_area = &html[tag_start + c_pos + 8..tag_end];
                let trimmed = val_area.trim_start();
                let first = trimmed.chars().next()?;
                if first == '"' || first == '\'' {
                    let rest = &trimmed[1..];
                    if let Some(end_q) = rest.find(first) {
                        let clean = collapse_spaces(&decode_html_entities(&rest[..end_q]));
                        if !clean.is_empty() {
                            return Some(clean);
                        }
                    }
                }
            }
        }
        cursor = tag_end;
    }
    None
}

fn extract_html_title(html: &str, host: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let site_name = extract_meta_content(html, &lower, "og:site_name");

    let raw_doc_title = lower.find("<title").and_then(|start| {
        let gt = lower[start..].find('>')? + start + 1;
        let end = lower[gt..].find("</title>")? + gt;
        let clean = collapse_spaces(&decode_html_entities(html[gt..end].trim()));
        if clean.is_empty() { None } else { Some(clean) }
    });

    let og_title = extract_meta_content(html, &lower, "og:title")
        .or_else(|| extract_meta_content(html, &lower, "twitter:title"));

    let reference_norm = raw_doc_title
        .as_deref()
        .or(og_title.as_deref())
        .map(alnum_lower)
        .unwrap_or_default();

    let mut cursor = 0usize;
    let mut first_good_h1: Option<String> = None;
    let host_flat = alnum_lower(host.split('.').rev().nth(1).unwrap_or(host));
    let site_flat = site_name.as_deref().map(alnum_lower).unwrap_or_default();

    while let Some(pos) = lower[cursor..].find("<h1") {
        let start = cursor + pos;
        let Some(gt_rel) = lower[start..].find('>') else { break; };
        let content_start = start + gt_rel + 1;
        let Some(end_rel) = lower[content_start..].find("</h1>") else { break; };
        let h1_text = strip_html_tags(&html[content_start..content_start + end_rel]);
        cursor = content_start + end_rel + 5;

        let len = h1_text.chars().count();
        if len < 3 || len > 180 {
            continue;
        }
        let h1_flat = alnum_lower(&h1_text);
        if h1_flat.is_empty() || h1_flat == host_flat || (!site_flat.is_empty() && h1_flat == site_flat) {
            continue;
        }
        if !reference_norm.is_empty() && h1_flat.len() >= 4 && reference_norm.contains(&h1_flat) {
            return Some(h1_text);
        }
        if first_good_h1.is_none() {
            first_good_h1 = Some(h1_text);
        }
    }

    if let Some(h1) = first_good_h1 {
        return Some(h1);
    }
    if let Some(og) = og_title {
        let cleaned = clean_page_title_with_host(&og, host, site_name.as_deref());
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    raw_doc_title.map(|dt| clean_page_title_with_host(&dt, host, site_name.as_deref()))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_page_title_strips_brand_and_seo() {
        assert_eq!(
            clean_page_title_with_host("(3) Coldplay - Yellow (Official Video) - YouTube", "www.youtube.com", Some("YouTube")),
            "Coldplay - Yellow (Official Video)"
        );
        assert_eq!(
            clean_page_title_with_host("Creator Name - Episode One - Free HD Video - MediaSite", "www.mediasite.com", Some("MediaSite")),
            "Creator Name - Episode One"
        );
        assert_eq!(
            clean_page_title_with_host("Blender 3D Model - Free Download - AssetHub.io", "assethub.io", None),
            "Blender 3D Model"
        );
    }

    #[test]
    fn test_video_title_with_slash_preserves_full_filename() {
        let cleaned = sanitize_filename_stem(&clean_page_title_with_host(
            "Champions League Highlights 2026/27 - YouTube",
            "www.youtube.com",
            Some("YouTube"),
        ));
        assert_eq!(cleaned, "Champions League Highlights 2026-27");
        let tmp = std::env::temp_dir().join("hp_slash_title_test");
        let dest = safe_destination_path(&tmp, &format!("{cleaned}.mkv"), false).unwrap();
        assert_eq!(
            dest.file_name().and_then(|s| s.to_str()),
            Some("Champions League Highlights 2026-27.mkv")
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_extract_html_title_prefers_verified_h1() {
        let html = r##"<html><head>
            <title>Artist - Demo Track Free Streaming - MusicSite</title>
            <meta property="og:site_name" content="MusicSite" />
        </head><body>
            <header><h1>MusicSite</h1></header>
            <main><h1>Artist - Demo Track</h1></main>
        </body></html>"##;
        assert_eq!(
            extract_html_title(html, "www.musicsite.com").as_deref(),
            Some("Artist - Demo Track")
        );
    }

    #[test]
    fn test_parse_content_disposition_rfc5987() {
        let h1 = "attachment; filename=\"fallback.bin\"; filename*=UTF-8''My%20Report%202026.pdf";
        assert_eq!(parse_content_disposition(h1).as_deref(), Some("My Report 2026.pdf"));
        let h2 = "attachment; filename=\"archive_v1.zip\"";
        assert_eq!(parse_content_disposition(h2).as_deref(), Some("archive_v1.zip"));
    }

    #[test]
    fn test_generic_url_leaf_detection() {
        assert!(is_generic_url_leaf("remote_control.php"));
        assert!(is_generic_url_leaf("videoplayback"));
        assert!(!is_generic_url_leaf("ubuntu-24.04-desktop.iso"));
    }

    #[test]
    fn test_sequential_head_tail_allocator_full_coverage() {
        let total = 25 * 1024 * 1024u64;
        let segs = build_sequential_segments(total, 4);
        assert!(segs.len() >= 10);
        assert_eq!(segs[0].start, 0);
        assert_eq!(segs[1].end.load(Ordering::Relaxed), total - 1);
        assert!(segs[0].active.load(Ordering::Relaxed));
        assert!(segs[3].active.load(Ordering::Relaxed));
        assert!(!segs[4].active.load(Ordering::Relaxed));
        let mut ranges: Vec<(u64, u64)> = segs.iter().map(|s| (s.start, s.end.load(Ordering::Relaxed))).collect();
        ranges.sort_by_key(|r| r.0);
        assert_eq!(ranges[0].0, 0);
        for w in ranges.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0);
        }
        assert_eq!(ranges.last().unwrap().1, total - 1);
    }

    #[test]
    fn test_mirror_pool_round_robin_and_failover() {
        let pool = MirrorPool::new(
            "https://m1.example.com/file.iso".into(),
            vec![
                "https://m2.example.com/file.iso".into(),
                "https://m3.example.com/file.iso".into(),
            ],
        );
        assert_eq!(pool.len(), 3);
        assert_eq!(pool.pick_for_lane(0, 0).0, 0);
        assert_eq!(pool.pick_for_lane(1, 0).0, 1);
        assert_eq!(pool.pick_for_lane(2, 0).0, 2);

        // Cooldown mirror 0 -> lane 0 must fail over immediately to mirror 1!
        pool.mark_failed(0);
        assert_eq!(pool.pick_for_lane(0, 0).0, 1);
        pool.mark_healthy(0);
        assert_eq!(pool.pick_for_lane(0, 0).0, 0);
    }

    #[test]
    fn test_document_classification_and_mime_extensions() {
        assert_eq!(infer_category_from_url_or_name("https://arxiv.org/pdf/2501.00001.pdf"), "Documents");
        assert_eq!(infer_category_from_url_or_name("Quarterly_Report.xlsx"), "Documents");
        assert_eq!(infer_category_from_url_or_name("Thesis.docx?dl=1"), "Documents");
        assert_eq!(infer_category_from_url_or_name("Manual.epub"), "Documents");
        assert_eq!(
            ext_from_content_type("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            Some("docx")
        );
        assert_eq!(
            ext_from_content_type("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            Some("xlsx")
        );
        assert!(is_document_mime("application/pdf"));
        assert!(is_document_mime("text/csv; charset=utf-8"));
    }

    #[test]
    fn test_host_rate_governor_halving_and_cooldown() {
        let gov = HostRateGovernor::new();
        assert_eq!(gov.effective_lanes("strict.example.com", 16), 16);
        assert!(!gov.is_host_constrained("strict.example.com"));

        // First 429 with 0 active sockets halves 16 -> 8 and sets Retry-After wait
        let w1 = gov.record_rate_limit("strict.example.com", Some(3), 0);
        assert!(w1.as_secs() >= 2 && w1.as_secs() <= 3);
        assert_eq!(gov.effective_lanes("strict.example.com", 16), 8);
        assert!(gov.is_host_constrained("strict.example.com"));

        // Repeated 429s step down cleanly to 1 (never 0)
        for _ in 0..8 {
            gov.record_rate_limit("strict.example.com", None, 0);
        }
        assert_eq!(gov.effective_lanes("strict.example.com", 16), 1);
    }

    #[test]
    fn test_parse_retry_after_header() {
        let mut h = HeaderMap::new();
        h.insert(RETRY_AFTER, HeaderValue::from_static("5"));
        assert_eq!(parse_retry_after_secs(&h), Some(5));
        h.insert(RETRY_AFTER, HeaderValue::from_static("120"));
        assert_eq!(parse_retry_after_secs(&h), Some(25)); // clamped safely
    }

    #[test]
    fn test_merge_set_cookies_into_header() {
        let mut h = HeaderMap::new();
        h.insert(COOKIE, HeaderValue::from_static("sid=old; theme=dark"));
        merge_set_cookies(
            &mut h,
            &[
                "sid=fresh123; Path=/; HttpOnly".into(),
                "cdn_tok=xyz; Secure".into(),
            ],
        );
        let merged = h.get(COOKIE).unwrap().to_str().unwrap();
        assert!(merged.contains("sid=fresh123"));
        assert!(merged.contains("theme=dark"));
        assert!(merged.contains("cdn_tok=xyz"));
    }

    #[test]
    fn test_build_header_map_browser_defaults() {
        let map = build_header_map(&HashMap::new());
        assert_eq!(map.get(ACCEPT).unwrap().to_str().unwrap(), "*/*");
        assert!(map.get(ACCEPT_LANGUAGE).unwrap().to_str().unwrap().contains("en-US"));
        assert_eq!(map.get(ACCEPT_ENCODING).unwrap().to_str().unwrap(), "identity");
    }

    #[test]
    fn test_host_rate_governor_h2_fallback_and_clear() {
        let gov = HostRateGovernor::new();
        assert!(!gov.should_prefer_h2("cdn403.example.com"));
        assert!(gov.mark_prefer_h2("cdn403.example.com", "Cloudflare HTTP 403"));
        assert!(!gov.mark_prefer_h2("cdn403.example.com", "HTTP 403"));
        assert!(gov.should_prefer_h2("cdn403.example.com"));
        let snaps = gov.snapshots();
        assert_eq!(snaps.len(), 1);
        assert!(snaps[0].prefer_h2);
        assert_eq!(snaps[0].h2_reason, "HTTP 403");
        gov.clear_all();
        assert!(!gov.should_prefer_h2("cdn403.example.com"));
        assert!(gov.snapshots().is_empty());
    }

    #[test]
    fn test_apply_browser_profile_headers_client_hints_and_fetch_site() {
        let mut h = HeaderMap::new();
        h.insert(REFERER, HeaderValue::from_static("https://www.example.com/watch"));
        apply_browser_profile_headers(&mut h, "https://cdn.example.com/media/v.mp4", "Video");
        assert_eq!(h.get("sec-ch-ua-mobile").unwrap().to_str().unwrap(), "?0");
        assert_eq!(h.get("sec-ch-ua-platform").unwrap().to_str().unwrap(), "\"Windows\"");
        assert_eq!(h.get("sec-fetch-dest").unwrap().to_str().unwrap(), "video");
        assert_eq!(h.get("sec-fetch-mode").unwrap().to_str().unwrap(), "no-cors");
        assert_eq!(h.get("sec-fetch-site").unwrap().to_str().unwrap(), "same-site");
        assert_eq!(h.get(ACCEPT_ENCODING).unwrap().to_str().unwrap(), "identity");
    }

    #[test]
    fn test_detect_block_or_challenge_headers() {
        let mut h = HeaderMap::new();
        h.insert("cf-mitigated", HeaderValue::from_static("challenge"));
        assert_eq!(
            detect_block_or_challenge(reqwest::StatusCode::FORBIDDEN, &h).as_deref(),
            Some("Cloudflare challenge")
        );
        assert_eq!(
            detect_block_or_challenge(reqwest::StatusCode::SERVICE_UNAVAILABLE, &h).as_deref(),
            Some("Cloudflare challenge")
        );
        let mut h2 = HeaderMap::new();
        h2.insert("server", HeaderValue::from_static("cloudflare"));
        assert_eq!(
            detect_block_or_challenge(reqwest::StatusCode::FORBIDDEN, &h2).as_deref(),
            Some("Cloudflare HTTP 403")
        );
        assert_eq!(
            detect_block_or_challenge(reqwest::StatusCode::OK, &h2),
            None
        );
    }

    #[test]
    fn test_is_403_error_text() {
        assert!(is_403_error_text("HTTP 403 (Cloudflare HTTP 403) on lane 0"));
        assert!(is_403_error_text("HTTP 503 (Cloudflare challenge)"));
        assert!(!is_403_error_text("HTTP 404 Not Found"));
        assert!(!is_403_error_text("HTTP 429 Too Many Requests"));
    }

    #[test]
    fn test_live_speed_cap_schedule_and_lane_combine() {
        let mut s = AppSettings::default_with_dir(".".into());
        s.speed_limit_mbps = 10.0;
        s.alt_speed_enabled = false;
        let (bps, is_alt, mbps) = compute_active_speed_cap(&s);
        assert!(!is_alt);
        assert_eq!(mbps, 10.0);
        assert_eq!(bps, 10 * 1_048_576);

        s.alt_speed_enabled = true;
        s.alt_speed_limit_mbps = 2.0;
        s.alt_speed_start = "00:00".into();
        s.alt_speed_stop = "23:59".into();
        let (bps2, is_alt2, mbps2) = compute_active_speed_cap(&s);
        assert!(is_alt2);
        assert_eq!(mbps2, 2.0);
        assert_eq!(bps2, 2 * 1_048_576);

        let lane = combine_effective_lane_cap(8 * 1_048_576, 4 * 1_048_576, 4);
        assert_eq!(lane, 1_048_576);
        set_live_global_speed_cap_bps(0);
    }

    #[test]
    fn test_diagnostic_recommendation_summaries() {
        let mk = |ok: bool, code: u16, ranges: bool, hint: Option<&str>| DiagnosticProbeStep {
            protocol_label: "T".into(),
            ok,
            status_code: code,
            latency_ms: 42,
            negotiated_version: "HTTP/2".into(),
            supports_ranges: ranges,
            content_length: 1024,
            content_type: "video/mp4".into(),
            final_url: "https://example.com/v.mp4".into(),
            challenge_hint: hint.map(|s| s.to_string()),
            error: if ok { None } else { Some(format!("HTTP {code}")) },
        };
        let r_h2 = summarize_diagnostic_recommendation(&mk(false, 403, false, Some("Cloudflare HTTP 403")), &mk(true, 206, true, None));
        assert!(r_h2.contains("Auto H2 Fallback"));

        let r_ok = summarize_diagnostic_recommendation(&mk(true, 206, true, None), &mk(true, 206, true, None));
        assert!(r_ok.contains("Turbo-TCP"));

        let r_429 = summarize_diagnostic_recommendation(&mk(false, 429, false, None), &mk(false, 429, false, None));
        assert!(r_429.contains("429"));
    }

    #[test]
    fn test_retryable_error_classification_and_backoff() {
        assert!(is_retryable_error("HTTP 503 Service Unavailable"));
        assert!(is_retryable_error("HTTP 429 Too Many Requests"));
        assert!(is_retryable_error("connection reset by peer"));
        assert!(!is_retryable_error("HTTP 404 Not Found"));
        assert!(!is_retryable_error("Insufficient disk space: need 5.00 GB"));
        assert!(!is_retryable_error("SSRF guard blocked private/internal host"));

        assert_eq!(compute_retry_backoff_secs(15, 1), 15);
        assert_eq!(compute_retry_backoff_secs(15, 2), 30);
        assert_eq!(compute_retry_backoff_secs(15, 3), 60);
        assert_eq!(compute_retry_backoff_secs(200, 5), 600); // clamped at 10 min
    }

    #[test]
    fn test_adaptive_ramp_stagger_fast_vs_constrained() {
        assert_eq!(compute_worker_stagger_ms(0, 0, false), 0);
        // Fast unconstrained CDN caps total ramp spread at 220ms across 64 lanes
        assert_eq!(compute_worker_stagger_ms(4, 0, false), 32);
        assert_eq!(compute_worker_stagger_ms(48, 0, false), 220);
        // Constrained / 429 host uses polite 55ms spacing
        assert_eq!(compute_worker_stagger_ms(4, 0, true), 220);
        // Explicit per-host connect_delay_ms is respected
        assert_eq!(compute_worker_stagger_ms(3, 250, false), 750);
    }

    #[test]
    fn test_host_governor_clear_cooldown_preserves_other_hosts() {
        let gov = HostRateGovernor::new();
        let _ = gov.record_rate_limit("host-a.example.com", Some(20), 0);
        let _ = gov.record_rate_limit("host-b.example.com", Some(20), 0);
        assert!(gov.remaining_cooldown("host-a.example.com").as_secs() >= 1);
        gov.clear_cooldown("host-a.example.com");
        assert!(gov.remaining_cooldown("host-a.example.com").is_zero());
        assert!(gov.remaining_cooldown("host-b.example.com").as_secs() >= 1);
    }

    static E2E_LOOPBACK_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

    fn e2e_lock() -> &'static tokio::sync::Mutex<()> {
        E2E_LOOPBACK_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    async fn spawn_mock_http_server(
        payload: Vec<u8>,
        support_ranges: bool,
        inject_429_hits: usize,
    ) -> (u16, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let data = Arc::new(payload);
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_srv = hits.clone();

        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let d = data.clone();
                let h = hits_srv.clone();
                tokio::spawn(async move {
                    let mut req_buf = vec![0u8; 4096];
                    let mut total_read = 0usize;
                    while total_read < req_buf.len() {
                        match sock.read(&mut req_buf[total_read..]).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                total_read += n;
                                if req_buf[..total_read].windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    let req_str = String::from_utf8_lossy(&req_buf[..total_read]);
                    let is_head = req_str.starts_with("HEAD ");
                    let hit_num = h.fetch_add(1, Ordering::AcqRel);

                    if hit_num < inject_429_hits {
                        let resp = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = sock.write_all(resp.as_bytes()).await;
                        let _ = sock.shutdown().await;
                        return;
                    }

                    let mut range_bounds: Option<(usize, usize)> = None;
                    if support_ranges {
                        for line in req_str.lines() {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("range") {
                                    if let Some(spec) = v.trim().strip_prefix("bytes=") {
                                        if let Some((s_str, e_str)) = spec.split_once('-') {
                                            if let Ok(s) = s_str.trim().parse::<usize>() {
                                                let e = if e_str.trim().is_empty() {
                                                    d.len().saturating_sub(1)
                                                } else {
                                                    e_str.trim().parse::<usize>().unwrap_or(d.len().saturating_sub(1))
                                                };
                                                if s < d.len() {
                                                    range_bounds = Some((s, e.min(d.len().saturating_sub(1))));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if let Some((s, e)) = range_bounds {
                        let slice = &d[s..=e];
                        let hdr = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {s}-{e}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            d.len(),
                            slice.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        if !is_head {
                            let _ = sock.write_all(slice).await;
                        }
                    } else {
                        let ar = if support_ranges { "Accept-Ranges: bytes\r\n" } else { "" };
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n{ar}Content-Length: {}\r\nConnection: close\r\n\r\n",
                            d.len()
                        );
                        let _ = sock.write_all(hdr.as_bytes()).await;
                        if !is_head {
                            let _ = sock.write_all(&d).await;
                        }
                    }
                    let _ = sock.shutdown().await;
                });
            }
        });
        (port, hits)
    }

    fn make_e2e_job(
        id: &str,
        url: &str,
        filename: &str,
        dest_path: &str,
        total_bytes: u64,
        max_connections: usize,
        segments: Vec<PersistedSegment>,
    ) -> Arc<DownloadJob> {
        DownloadJob::from_persisted(PersistedJob {
            id: id.into(),
            url: url.into(),
            filename: filename.into(),
            dest_path: dest_path.into(),
            host: "127.0.0.1".into(),
            category: "General".into(),
            total_bytes,
            downloaded_bytes: 0,
            status: "Queued".into(),
            etag: None,
            last_modified: None,
            sha256: None,
            max_connections,
            media_type: "DIRECT".into(),
            format_id: None,
            output_format: None,
            sequential: false,
            expected_checksum: None,
            checksum_status: "None".into(),
            tags: Vec::new(),
            custom_save_dir: None,
            mirrors: Vec::new(),
            priority: 1,
            queue_order: 0,
            queue_id: "main".into(),
            headers: HashMap::new(),
            segments,
        })
    }

    fn make_e2e_settings(dir: &Path) -> AppSettings {
        let mut s = AppSettings::default_with_dir(dir.to_string_lossy().to_string());
        s.allow_lan = true;
        s.auto_defender_scan = false;
        s.auto_extract_archives = false;
        s.auto_compress_ts = false;
        s.auto_retry_max = 0;
        s.min_free_disk_mb = 0;
        s
    }

    #[tokio::test]
    async fn test_e2e_multi_lane_206_coalescing_and_sha256_integrity() {
        let _guard = e2e_lock().lock().await;
        host_governor().clear_all();

        let payload: Vec<u8> = (0..(2 * 1024 * 1024usize))
            .map(|i| ((i.wrapping_mul(31).wrapping_add(17)) & 0xFF) as u8)
            .collect();
        let expected_sha = hex::encode(Sha256::digest(&payload));

        let (port, hits) = spawn_mock_http_server(payload.clone(), true, 0).await;
        let tmp_dir = std::env::temp_dir().join(format!("hp_e2e_206_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let db = Arc::new(Database::open(&tmp_dir.join("e2e.db")).unwrap());
        let settings = make_e2e_settings(&tmp_dir);
        let url = format!("http://127.0.0.1:{port}/archive_2mb.bin");
        let job = make_e2e_job("e2e_206", &url, "archive_2mb.bin", "", 0, 8, Vec::new());

        let c1 = build_high_speed_client(None).unwrap();
        let c2 = build_http2_client(None).unwrap();
        run_download_job(c1, c2, db.clone(), settings, tmp_dir.clone(), job.clone(), false, "http1".into(), 0)
            .await
            .unwrap();

        assert_eq!(*job.status.lock(), "Completed");
        assert_eq!(job.sha256.lock().as_deref(), Some(expected_sha.as_str()));
        assert!(hits.load(Ordering::Acquire) >= 2);
        let written = std::fs::read(job.dest_path.lock().clone()).unwrap();
        assert_eq!(written.len(), payload.len());
        assert_eq!(written, payload);

        drop(db);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_e2e_single_stream_200_no_range_fallback() {
        let _guard = e2e_lock().lock().await;
        host_governor().clear_all();

        let payload: Vec<u8> = (0..(384 * 1024usize)).map(|i| (i % 251) as u8).collect();
        let (port, _hits) = spawn_mock_http_server(payload.clone(), false, 0).await;
        let tmp_dir = std::env::temp_dir().join(format!("hp_e2e_200_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let db = Arc::new(Database::open(&tmp_dir.join("e2e.db")).unwrap());
        let settings = make_e2e_settings(&tmp_dir);
        let url = format!("http://127.0.0.1:{port}/single.dat");
        let job = make_e2e_job("e2e_200", &url, "single.dat", "", 0, 8, Vec::new());

        let c1 = build_high_speed_client(None).unwrap();
        let c2 = build_http2_client(None).unwrap();
        run_download_job(c1, c2, db.clone(), settings, tmp_dir.clone(), job.clone(), false, "http1".into(), 0)
            .await
            .unwrap();

        assert_eq!(*job.status.lock(), "Completed");
        let written = std::fs::read(job.dest_path.lock().clone()).unwrap();
        assert_eq!(written, payload);

        drop(db);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_e2e_http_429_rate_limit_recovery() {
        let _guard = e2e_lock().lock().await;
        host_governor().clear_all();

        let payload: Vec<u8> = (0..(512 * 1024usize)).map(|i| ((i * 7) % 256) as u8).collect();
        let (port, hits) = spawn_mock_http_server(payload.clone(), true, 1).await;
        let tmp_dir = std::env::temp_dir().join(format!("hp_e2e_429_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let db = Arc::new(Database::open(&tmp_dir.join("e2e.db")).unwrap());
        let settings = make_e2e_settings(&tmp_dir);
        let url = format!("http://127.0.0.1:{port}/throttled.bin");
        let job = make_e2e_job("e2e_429", &url, "throttled.bin", "", 0, 4, Vec::new());

        let c1 = build_high_speed_client(None).unwrap();
        let c2 = build_http2_client(None).unwrap();
        run_download_job(c1, c2, db.clone(), settings, tmp_dir.clone(), job.clone(), false, "http1".into(), 0)
            .await
            .unwrap();

        assert_eq!(*job.status.lock(), "Completed");
        assert!(hits.load(Ordering::Acquire) >= 2);
        let written = std::fs::read(job.dest_path.lock().clone()).unwrap();
        assert_eq!(written, payload);

        host_governor().clear_all();
        drop(db);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[tokio::test]
    async fn test_e2e_partial_resume_exact_byte_assembly() {
        let _guard = e2e_lock().lock().await;
        host_governor().clear_all();

        let total_len = 1536 * 1024usize;
        let payload: Vec<u8> = (0..total_len).map(|i| ((i * 13 + 5) & 0xFF) as u8).collect();
        let (port, _hits) = spawn_mock_http_server(payload.clone(), true, 0).await;

        let tmp_dir = std::env::temp_dir().join(format!("hp_e2e_res_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let partial_file = tmp_dir.join("resumed.bin");
        let half = total_len / 2;
        let mut disk_buf = vec![0u8; total_len];
        disk_buf[..half].copy_from_slice(&payload[..half]);
        std::fs::write(&partial_file, &disk_buf).unwrap();

        let segs = vec![
            PersistedSegment {
                lane_id: 0,
                start: 0,
                current: half as u64,
                end: (half - 1) as u64,
            },
            PersistedSegment {
                lane_id: 1,
                start: half as u64,
                current: half as u64,
                end: (total_len - 1) as u64,
            },
        ];

        let db = Arc::new(Database::open(&tmp_dir.join("e2e.db")).unwrap());
        let settings = make_e2e_settings(&tmp_dir);
        let url = format!("http://127.0.0.1:{port}/resumed.bin");
        let job = make_e2e_job(
            "e2e_res",
            &url,
            "resumed.bin",
            &partial_file.to_string_lossy(),
            total_len as u64,
            4,
            segs,
        );
        job.downloaded_bytes.store(half as u64, Ordering::Relaxed);

        let c1 = build_high_speed_client(None).unwrap();
        let c2 = build_http2_client(None).unwrap();
        run_download_job(c1, c2, db.clone(), settings, tmp_dir.clone(), job.clone(), true, "http1".into(), 0)
            .await
            .unwrap();

        assert_eq!(*job.status.lock(), "Completed");
        let assembled = std::fs::read(&partial_file).unwrap();
        assert_eq!(assembled, payload);

        drop(db);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
