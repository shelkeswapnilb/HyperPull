use crate::security::{percent_decode, sanitize_headers, validate_url_ssrf};
use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::Semaphore;
use url::Url;

const MAX_HTML_BYTES: usize = 768 * 1024;
const CRAWL_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, Deserialize)]
pub struct GrabberRequest {
    pub url: String,
    pub depth: Option<u8>,
    pub max_pages: Option<usize>,
    pub category: Option<String>,
    pub custom_exts: Option<String>,
    pub keyword: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrabbedAsset {
    pub url: String,
    pub filename: String,
    pub ext: String,
    pub category: String,
    pub source_page: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct GrabberResponse {
    pub root_url: String,
    pub pages_scanned: usize,
    pub total_found: usize,
    pub items: Vec<GrabbedAsset>,
}

pub async fn crawl_site(
    client: &Client,
    req: &GrabberRequest,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<GrabberResponse> {
    let root = validate_url_ssrf(req.url.trim(), allow_lan).await?;
    let root_host = root.host_str().unwrap_or("").to_ascii_lowercase();
    let max_depth = req.depth.unwrap_or(0).min(1);
    let max_pages = req.max_pages.unwrap_or(12).clamp(1, 25);
    let cat_filter = req
        .category
        .as_deref()
        .unwrap_or("all")
        .trim()
        .to_ascii_lowercase();
    let keyword = req
        .keyword
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();

    let custom_ext_set: HashSet<String> = req
        .custom_exts
        .as_deref()
        .unwrap_or("")
        .split(|c: char| c == ',' || c.is_whitespace() || c == ';')
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let mut hdrs = HeaderMap::new();
    for (k, v) in sanitize_headers(raw_headers) {
        if let (Ok(hn), Ok(hv)) = (HeaderName::from_bytes(k.as_bytes()), HeaderValue::from_str(&v)) {
            hdrs.insert(hn, hv);
        }
    }

    let mut visited_pages: HashSet<String> = HashSet::new();
    let mut seen_assets: HashSet<String> = HashSet::new();
    let mut assets: Vec<GrabbedAsset> = Vec::new();
    let mut subpage_queue: VecDeque<String> = VecDeque::new();

    // Depth 0: scan root page
    visited_pages.insert(root.to_string());
    let root_html = fetch_html_limited(client, root.as_str(), &hdrs).await?;
    let (root_links, root_subpages) = extract_page_links(&root, &root_html, &root_host);

    for u in root_links {
        if seen_assets.insert(u.clone()) {
            if let Some(asset) = classify_and_filter(&u, root.as_str(), &cat_filter, &custom_ext_set, &keyword) {
                assets.push(asset);
            }
        }
    }

    if max_depth >= 1 {
        for sp in root_subpages {
            if visited_pages.len() + subpage_queue.len() >= max_pages {
                break;
            }
            if !visited_pages.contains(&sp) {
                visited_pages.insert(sp.clone());
                subpage_queue.push_back(sp);
            }
        }
    }

    // Depth 1: crawl same-origin linked subpages concurrently (up to max_pages)
    let mut pages_scanned = 1usize;
    if !subpage_queue.is_empty() {
        let sem = Arc::new(Semaphore::new(CRAWL_CONCURRENCY));
        let mut handles = Vec::new();
        while let Some(page_url) = subpage_queue.pop_front() {
            let permit = sem.clone().acquire_owned().await?;
            let c = client.clone();
            let h = hdrs.clone();
            let rh = root_host.clone();
            handles.push(tokio::spawn(async move {
                let _permit = permit;
                let parsed = match validate_url_ssrf(&page_url, allow_lan).await {
                    Ok(u) => u,
                    Err(_) => return None,
                };
                let html = match fetch_html_limited(&c, parsed.as_str(), &h).await {
                    Ok(t) => t,
                    Err(_) => return None,
                };
                let (links, _) = extract_page_links(&parsed, &html, &rh);
                Some((page_url, links))
            }));
        }

        for h in handles {
            if let Ok(Some((src_page, links))) = h.await {
                pages_scanned += 1;
                for u in links {
                    if seen_assets.insert(u.clone()) {
                        if let Some(asset) =
                            classify_and_filter(&u, &src_page, &cat_filter, &custom_ext_set, &keyword)
                        {
                            assets.push(asset);
                        }
                    }
                }
            }
        }
    }

    assets.sort_by(|a, b| a.category.cmp(&b.category).then(a.filename.cmp(&b.filename)));
    let total_found = assets.len();
    assets.truncate(600);

    Ok(GrabberResponse {
        root_url: root.to_string(),
        pages_scanned,
        total_found,
        items: assets,
    })
}

async fn fetch_html_limited(client: &Client, url: &str, headers: &HeaderMap) -> Result<String> {
    let resp = client.get(url).headers(headers.clone()).send().await?;
    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {}", resp.status()));
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ct.is_empty() && !ct.contains("html") && !ct.contains("xml") && !ct.contains("text") {
        return Err(anyhow!("Target is not an HTML page ({ct})"));
    }

    let mut stream = resp.bytes_stream();
    let mut buf = Vec::with_capacity(65_536);
    while let Some(chunk) = stream.next().await {
        let data = chunk?;
        let rem = MAX_HTML_BYTES.saturating_sub(buf.len());
        if rem == 0 {
            break;
        }
        buf.extend_from_slice(&data[..data.len().min(rem)]);
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn extract_page_links(base: &Url, html: &str, root_host: &str) -> (Vec<String>, Vec<String>) {
    let mut media_links = Vec::new();
    let mut subpages = Vec::new();
    let mut seen_local = HashSet::new();

    // 1. Parse HTML attribute values: href=, src=, data-src=, poster=, srcset=
    let unescaped = html.replace("\\/", "/");
    for attr in ["href=", "src=", "data-src=", "poster=", "srcset="] {
        let mut cursor = 0usize;
        let lower = unescaped.to_ascii_lowercase();
        while let Some(rel) = lower[cursor..].find(attr) {
            let start = cursor + rel + attr.len();
            if start >= unescaped.len() {
                break;
            }
            let bytes = unescaped.as_bytes();
            let (val_start, val_end) = if bytes[start] == b'"' || bytes[start] == b'\'' {
                let q = bytes[start];
                let s = start + 1;
                match unescaped[s..].find(q as char) {
                    Some(e) => (s, s + e),
                    None => break,
                }
            } else {
                let s = start;
                let e = unescaped[s..]
                    .find(|c: char| c.is_whitespace() || c == '>' || c == '"')
                    .map(|x| s + x)
                    .unwrap_or(unescaped.len());
                (s, e)
            };
            cursor = val_end.min(unescaped.len());

            let raw_val = unescaped[val_start..val_end].trim();
            if raw_val.is_empty() || raw_val.starts_with("javascript:") || raw_val.starts_with("data:") || raw_val.starts_with('#') {
                continue;
            }

            let candidates: Vec<&str> = if attr == "srcset=" {
                // Pick the highest-resolution last entry in srcset
                raw_val
                    .split(',')
                    .filter_map(|part| part.trim().split_whitespace().next())
                    .collect()
            } else {
                vec![raw_val]
            };

            for cand in candidates {
                if let Ok(mut resolved) = base.join(cand) {
                    resolved.set_fragment(None);
                    if !matches!(resolved.scheme(), "http" | "https") {
                        continue;
                    }
                    let u_str = resolved.to_string();
                    if !seen_local.insert(u_str.clone()) {
                        continue;
                    }
                    let ext = extract_ext(&u_str);
                    if is_known_download_ext(&ext) {
                        media_links.push(u_str);
                    } else if attr == "href=" && is_probable_subpage(&resolved, root_host, &ext) {
                        subpages.push(u_str);
                    }
                }
            }
        }
    }

    // 2. Scan embedded JSON/script direct media URLs ("https://cdn.../video.mp4")
    for tok in unescaped.split(|c: char| matches!(c, '"' | '\'' | '<' | '>' | ' ' | '\n' | '\r' | '\t' | ',' | ')' | '(')) {
        if !(tok.starts_with("https://") || tok.starts_with("http://")) {
            continue;
        }
        let clean = tok.trim_end_matches(|c: char| matches!(c, '\\' | ';' | '}'));
        let ext = extract_ext(clean);
        if is_known_download_ext(&ext) && seen_local.insert(clean.to_string()) {
            media_links.push(clean.to_string());
        }
    }

    (media_links, subpages)
}

fn is_probable_subpage(u: &Url, root_host: &str, ext: &str) -> bool {
    let h = u.host_str().unwrap_or("").to_ascii_lowercase();
    if h != root_host {
        return false;
    }
    ext.is_empty() || matches!(ext, "html" | "htm" | "php" | "asp" | "aspx" | "jsp")
}

fn extract_ext(url: &str) -> String {
    let clean = url.split('?').next().unwrap_or(url).split('#').next().unwrap_or(url);
    let leaf = clean.rsplit('/').next().unwrap_or("");
    match leaf.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 6 => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn classify_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "flv" | "ts" | "m2ts" | "mts" | "m3u8" | "mpd" | "m4v" | "ogv" | "3gp" | "wmv" => Some("Video"),
        "mp3" | "flac" | "wav" | "aac" | "m4a" | "opus" | "ogg" | "wma" | "aif" | "aiff" | "alac" | "mid" | "midi" => Some("Audio"),
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "avif" | "apng" | "svg" | "bmp" | "heic" | "tif" | "tiff" | "psd" | "raw" | "cr2" | "nef" | "dng" => Some("Images"),
        "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply" | "dae" | "3ds" | "blend" | "usdz" | "usd" | "step" | "stp" | "3mf" | "vrm" | "hdr" | "exr" => Some("3D Models"),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" | "cab" | "dmg" => Some("Archives"),
        "exe" | "msi" | "apk" | "deb" | "rpm" | "iso" | "appimage" | "whl" | "vsix" => Some("Software"),
        "pdf" | "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "csv" | "epub" | "mobi" | "srt" | "vtt" | "parquet" | "json" | "xml" => Some("Documents"),
        _ => None,
    }
}

fn is_known_download_ext(ext: &str) -> bool {
    classify_ext(ext).is_some()
}

fn classify_and_filter(
    url: &str,
    source_page: &str,
    cat_filter: &str,
    custom_exts: &HashSet<String>,
    keyword: &str,
) -> Option<GrabbedAsset> {
    let ext = extract_ext(url);
    let cat = classify_ext(&ext)?;

    // Skip tiny tracking pixels / favicon icons
    let low_u = url.to_ascii_lowercase();
    if low_u.contains("favicon") || low_u.contains("sprite") || low_u.contains("/1x1") {
        return None;
    }

    if !custom_exts.is_empty() {
        if !custom_exts.contains(&ext) {
            return None;
        }
    } else if cat_filter != "all" {
        let matched = match cat_filter {
            "video" => cat == "Video",
            "audio" => cat == "Audio",
            "images" => cat == "Images",
            "3d" => cat == "3D Models",
            "archives" => cat == "Archives",
            "software" => cat == "Software",
            "documents" => cat == "Documents",
            _ => true,
        };
        if !matched {
            return None;
        }
    }

    let filename = Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|s| s.last())
                .filter(|s| !s.is_empty())
                .map(percent_decode)
        })
        .unwrap_or_else(|| format!("asset.{ext}"));

    if !keyword.is_empty()
        && !filename.to_ascii_lowercase().contains(keyword)
        && !low_u.contains(keyword)
    {
        return None;
    }

    Some(GrabbedAsset {
        url: url.to_string(),
        filename,
        ext,
        category: cat.to_string(),
        source_page: source_page.to_string(),
    })
}
