use crate::db::Database;
use crate::engine::{build_header_map, probe_target};
use crate::security::{
    base64_encode, dpapi_unprotect, matches_routing_pattern, percent_decode, validate_url_ssrf,
};
use anyhow::Result;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Semaphore;
use url::Url;

const MAX_EXPANDED_URLS: usize = 500;
const PREFLIGHT_CONCURRENCY: usize = 8;

#[derive(Debug, Clone, Deserialize)]
pub struct LinkGrabberCheckRequest {
    pub raw_text: String,
    pub include_filter: Option<String>,
    pub exclude_filter: Option<String>,
    pub rename_mask: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkGrabberItem {
    pub index: usize,
    pub url: String,
    pub host: String,
    pub online: bool,
    pub status_label: String,
    pub total_bytes: u64,
    pub supports_ranges: bool,
    pub original_filename: String,
    pub final_filename: String,
    pub category: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LinkGrabberCheckResponse {
    pub total_urls: usize,
    pub online_count: usize,
    pub total_known_bytes: u64,
    pub truncated: bool,
    pub items: Vec<LinkGrabberItem>,
}

/// Expands wildcard sequences like `[001-050]`, `[1-20:2]`, `[a-f]`, or `[A-Z]` in a single URL line.
pub fn expand_wildcard_line(line: &str, max_urls: usize) -> Vec<String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Vec::new();
    }

    let mut current = vec![trimmed.to_string()];
    // Expand up to 3 bracket expressions per line
    for _ in 0..3 {
        let mut next = Vec::new();
        let mut expanded_any = false;
        for item in &current {
            if let Some((start_idx, end_idx, tokens)) = find_first_bracket_range(item) {
                expanded_any = true;
                let prefix = &item[..start_idx];
                let suffix = &item[end_idx + 1..];
                for tok in tokens {
                    if next.len() >= max_urls {
                        break;
                    }
                    next.push(format!("{prefix}{tok}{suffix}"));
                }
            } else {
                next.push(item.clone());
            }
            if next.len() >= max_urls {
                break;
            }
        }
        current = next;
        if !expanded_any {
            break;
        }
    }
    current
}

fn find_first_bracket_range(s: &str) -> Option<(usize, usize, Vec<String>)> {
    let mut search_from = 0usize;
    while let Some(rel_open) = s[search_from..].find('[') {
        let open = search_from + rel_open;
        let close_rel = s[open + 1..].find(']')?;
        let close = open + 1 + close_rel;
        let inner = s[open + 1..close].trim();

        if let Some(tokens) = parse_bracket_expr(inner) {
            return Some((open, close, tokens));
        }
        search_from = close + 1;
    }
    None
}

fn parse_bracket_expr(inner: &str) -> Option<Vec<String>> {
    // Support optional step: `001-050:2`
    let (range_part, step) = if let Some((r, st)) = inner.split_once(':') {
        let step_val: usize = st.trim().parse().ok()?;
        if step_val == 0 {
            return None;
        }
        (r.trim(), step_val)
    } else {
        (inner, 1usize)
    };

    let (a_str, b_str) = range_part.split_once('-')?;
    let a = a_str.trim();
    let b = b_str.trim();
    if a.is_empty() || b.is_empty() {
        return None;
    }

    // 1. Numeric range (preserves zero-padding width e.g. 001..050)
    if a.chars().all(|c| c.is_ascii_digit()) && b.chars().all(|c| c.is_ascii_digit()) {
        let start: u64 = a.parse().ok()?;
        let end: u64 = b.parse().ok()?;
        if end < start {
            return None;
        }
        let width = if a.starts_with('0') && a.len() > 1 { a.len() } else { 0 };
        let mut out = Vec::new();
        let mut cur = start;
        while cur <= end && out.len() < MAX_EXPANDED_URLS {
            if width > 0 {
                out.push(format!("{cur:0width$}"));
            } else {
                out.push(cur.to_string());
            }
            cur = cur.saturating_add(step as u64);
        }
        return Some(out);
    }

    // 2. Single ASCII alphabetic range (a-z or A-Z)
    if a.len() == 1 && b.len() == 1 {
        let ca = a.chars().next()?;
        let cb = b.chars().next()?;
        if (ca.is_ascii_lowercase() && cb.is_ascii_lowercase() && cb >= ca)
            || (ca.is_ascii_uppercase() && cb.is_ascii_uppercase() && cb >= ca)
        {
            let mut out = Vec::new();
            let mut cur = ca as u32;
            let end = cb as u32;
            while cur <= end && out.len() < MAX_EXPANDED_URLS {
                if let Some(ch) = char::from_u32(cur) {
                    out.push(ch.to_string());
                }
                cur += step as u32;
            }
            return Some(out);
        }
    }

    None
}

/// Expands all lines in `raw_text`, deduplicates, and returns `(urls, truncated)`.
pub fn expand_wildcard_text(raw_text: &str, max_urls: usize) -> (Vec<String>, bool) {
    let limit = max_urls.clamp(1, MAX_EXPANDED_URLS);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut truncated = false;

    for line in raw_text.lines() {
        let expanded = expand_wildcard_line(line, limit.saturating_sub(out.len()) + 1);
        for u in expanded {
            if out.len() >= limit {
                truncated = true;
                break;
            }
            if seen.insert(u.clone()) {
                out.push(u);
            }
        }
        if truncated {
            break;
        }
    }
    (out, truncated)
}

/// Applies DownThemAll-style renaming masks: `*name*`, `*ext*`, `*index*`, `*num*`, `*host*`.
pub fn apply_rename_mask(
    mask: &str,
    index_1based: usize,
    total: usize,
    orig_filename: &str,
    host: &str,
) -> String {
    let m = mask.trim();
    if m.is_empty() {
        return orig_filename.to_string();
    }

    let p = Path::new(orig_filename);
    let stem = p
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(orig_filename);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
    let pad = total.to_string().len().max(2);
    let idx_padded = format!("{index_1based:0pad$}");

    let mut rendered = m
        .replace("*name*", stem)
        .replace("*ext*", ext)
        .replace("*index*", &idx_padded)
        .replace("*num*", &index_1based.to_string())
        .replace("*host*", host);

    // Clean trailing dot if original file had no extension
    while rendered.ends_with('.') {
        rendered.pop();
    }
    // Preserve original extension if user wrote a mask like `*index* - *name*` without `*ext*`
    let mask_has_explicit_ext = Path::new(m)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| !e.is_empty() && e.len() <= 6 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or(false);
    if !m.contains("*ext*") && !mask_has_explicit_ext && !ext.is_empty() {
        rendered = format!("{rendered}.{ext}");
    }
    rendered
}

fn guess_category_from_name(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "ts" | "m2ts" | "m3u8" | "mpd" | "flv" => "Video",
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "opus" | "ogg" => "Audio",
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "svg" => "Images",
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "usdz" | "blend" => "3D Models",
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" => "Archives",
        "exe" | "msi" | "apk" | "deb" | "rpm" | "iso" | "dmg" => "Software",
        "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "csv" | "epub" => "Documents",
        _ => "General",
    }
}

fn inject_dpapi_auth_local(db: &Database, host: &str, headers: &mut HashMap<String, String>) {
    if let Some(secret) = db.find_matching_login(host) {
        if let Ok(cipher) = hex::decode(secret.password_dpapi_hex.trim()) {
            if let Ok(plain) = dpapi_unprotect(&cipher) {
                if let Ok(pass) = String::from_utf8(plain) {
                    let b64 = base64_encode(format!("{}:{pass}", secret.username).as_bytes());
                    headers.insert("authorization".into(), format!("Basic {b64}"));
                }
            }
        }
    }
}

/// Runs concurrent pre-flight checks (8 parallel probes) on expanded wildcard URLs.
pub async fn preflight_check_urls(
    client: &Client,
    db: &Arc<Database>,
    req: &LinkGrabberCheckRequest,
    allow_lan: bool,
) -> Result<LinkGrabberCheckResponse> {
    let (mut urls, truncated) = expand_wildcard_text(&req.raw_text, MAX_EXPANDED_URLS);
    let inc = req.include_filter.as_deref().unwrap_or("").trim();
    let exc = req.exclude_filter.as_deref().unwrap_or("").trim();

    if !inc.is_empty() {
        urls.retain(|u| matches_routing_pattern(inc, u));
    }
    if !exc.is_empty() {
        urls.retain(|u| !matches_routing_pattern(exc, u));
    }

    let total_urls = urls.len();
    let mask = req.rename_mask.as_deref().unwrap_or("").trim().to_string();
    let sem = Arc::new(Semaphore::new(PREFLIGHT_CONCURRENCY));
    let mut handles = Vec::with_capacity(total_urls);

    for (idx, raw_url) in urls.into_iter().enumerate() {
        let permit = sem.clone().acquire_owned().await?;
        let c = client.clone();
        let d = db.clone();
        let m = mask.clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            let host = Url::parse(&raw_url)
                .ok()
                .and_then(|u| u.host_str().map(|s| s.to_string()))
                .unwrap_or_else(|| "unknown".into());
            let fallback_name = Url::parse(&raw_url)
                .ok()
                .and_then(|u| {
                    u.path_segments()
                        .and_then(|s| s.last())
                        .filter(|s| !s.is_empty())
                        .map(percent_decode)
                })
                .unwrap_or_else(|| format!("file_{}.bin", idx + 1));

            let parsed = match validate_url_ssrf(&raw_url, allow_lan).await {
                Ok(u) => u,
                Err(e) => {
                    let fin = apply_rename_mask(&m, idx + 1, total_urls, &fallback_name, &host);
                    return LinkGrabberItem {
                        index: idx + 1,
                        url: raw_url,
                        host,
                        online: false,
                        status_label: format!("Blocked: {e}"),
                        total_bytes: 0,
                        supports_ranges: false,
                        original_filename: fallback_name.clone(),
                        final_filename: fin,
                        category: guess_category_from_name(&fallback_name).into(),
                    };
                }
            };

            let mut hdr_map = HashMap::new();
            inject_dpapi_auth_local(&d, &host, &mut hdr_map);
            let hdrs = build_header_map(&hdr_map);

            match tokio::time::timeout(
                std::time::Duration::from_secs(8),
                probe_target(&c, parsed.as_str(), &hdrs),
            )
            .await
            {
                Ok(Ok(info)) => {
                    let online = info.total_size > 0 || !info.content_type.is_empty() || info.cd_name.is_some();
                    let orig = info.cd_name.unwrap_or(fallback_name);
                    let fin = apply_rename_mask(&m, idx + 1, total_urls, &orig, &host);
                    LinkGrabberItem {
                        index: idx + 1,
                        url: parsed.to_string(),
                        host,
                        online,
                        status_label: if online { "Online".into() } else { "Unknown".into() },
                        total_bytes: info.total_size,
                        supports_ranges: info.supports_ranges,
                        original_filename: orig.clone(),
                        final_filename: fin,
                        category: guess_category_from_name(&orig).into(),
                    }
                }
                Ok(Err(e)) => {
                    let fin = apply_rename_mask(&m, idx + 1, total_urls, &fallback_name, &host);
                    LinkGrabberItem {
                        index: idx + 1,
                        url: parsed.to_string(),
                        host,
                        online: false,
                        status_label: format!("Offline ({e})"),
                        total_bytes: 0,
                        supports_ranges: false,
                        original_filename: fallback_name.clone(),
                        final_filename: fin,
                        category: guess_category_from_name(&fallback_name).into(),
                    }
                }
                Err(_) => {
                    let fin = apply_rename_mask(&m, idx + 1, total_urls, &fallback_name, &host);
                    LinkGrabberItem {
                        index: idx + 1,
                        url: parsed.to_string(),
                        host,
                        online: false,
                        status_label: "Timed Out".into(),
                        total_bytes: 0,
                        supports_ranges: false,
                        original_filename: fallback_name.clone(),
                        final_filename: fin,
                        category: guess_category_from_name(&fallback_name).into(),
                    }
                }
            }
        }));
    }

    let mut items = Vec::with_capacity(total_urls);
    for h in handles {
        if let Ok(item) = h.await {
            items.push(item);
        }
    }
    items.sort_by_key(|i| i.index);

    let online_count = items.iter().filter(|i| i.online).count();
    let total_known_bytes: u64 = items.iter().map(|i| i.total_bytes).sum();

    Ok(LinkGrabberCheckResponse {
        total_urls: items.len(),
        online_count,
        total_known_bytes,
        truncated,
        items,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_wildcard_numeric_step_and_alpha() {
        let nums = expand_wildcard_line("https://cdn.example.com/ep_[001-005:2].mp4", 50);
        assert_eq!(
            nums,
            vec![
                "https://cdn.example.com/ep_001.mp4",
                "https://cdn.example.com/ep_003.mp4",
                "https://cdn.example.com/ep_005.mp4",
            ]
        );

        let alpha = expand_wildcard_line("https://cdn.example.com/part_[a-c].zip", 50);
        assert_eq!(
            alpha,
            vec![
                "https://cdn.example.com/part_a.zip",
                "https://cdn.example.com/part_b.zip",
                "https://cdn.example.com/part_c.zip",
            ]
        );
    }

    #[test]
    fn test_apply_rename_mask_tokens() {
        assert_eq!(
            apply_rename_mask("*index* - *name*.*ext*", 3, 25, "lecture.mp4", "cdn.edu"),
            "03 - lecture.mp4"
        );
        assert_eq!(
            apply_rename_mask("*host*_*num*_*name*", 7, 100, "archive.zip", "mirror.org"),
            "mirror.org_7_archive.zip"
        );
    }
}
