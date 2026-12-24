use crate::engine::DownloadJob;
use crate::media_convert::{find_ffmpeg, find_ytdlp, new_hidden_cmd};
use crate::security::{
    safe_destination_path, sanitize_filename_stem, strip_verbatim_prefix, validate_cookies_browser,
    validate_format_id, validate_output_format,
};
use anyhow::{anyhow, Context, Result};
use parking_lot::RwLock;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::Ordering;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;
use url::Url;

const EXTRACTOR_HOSTS: &[&str] = &[
    "youtube.com",
    "youtu.be",
    "music.youtube.com",
    "vimeo.com",
    "dailymotion.com",
    "twitch.tv",
    "reddit.com",
    "v.redd.it",
    "twitter.com",
    "x.com",
    "instagram.com",
    "tiktok.com",
    "facebook.com",
    "fb.watch",
    "soundcloud.com",
    "bilibili.com",
    "rumble.com",
    "odysee.com",
    "streamable.com",
    "kick.com",
    "bbc.co.uk",
    "bbc.com",
    "crunchyroll.com",
    "pinterest.com",
    "flickr.com",
    "imgur.com",
    "bandcamp.com",
    "mixcloud.com",
    "ted.com",
];

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredFormat {
    pub format_id: String,
    pub kind: String,
    pub label: String,
    pub ext: String,
    pub resolution: String,
    pub fps: Option<u32>,
    pub vcodec: String,
    pub acodec: String,
    pub filesize: u64,
    pub direct_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    #[allow(dead_code)]
    #[serde(skip_serializing)]
    pub stream_headers: Option<HashMap<String, String>>,
    pub output_format: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProbeResponse {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_secs: Option<u64>,
    pub thumbnail: Option<String>,
    pub source_kind: String,
    pub formats: Vec<DiscoveredFormat>,
}

#[derive(Debug, Clone)]
pub struct CachedStreamPair {
    pub title: String,
    pub video_url: String,
    pub audio_url: Option<String>,
    pub headers: HashMap<String, String>,
    pub ext: String,
    pub created: Instant,
}

static PROBE_CACHE: OnceLock<RwLock<HashMap<String, (Instant, ProbeResponse)>>> = OnceLock::new();
static STREAM_PAIR_CACHE: OnceLock<RwLock<HashMap<String, CachedStreamPair>>> = OnceLock::new();

fn probe_cache() -> &'static RwLock<HashMap<String, (Instant, ProbeResponse)>> {
    PROBE_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

fn stream_pair_cache() -> &'static RwLock<HashMap<String, CachedStreamPair>> {
    STREAM_PAIR_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Canonicalizes YouTube URLs to `yt:<video_id>` so `&t=12s` / `&feature=...` never causes cache misses!
fn canonical_cache_key(url: &str) -> String {
    if let Ok(parsed) = Url::parse(url) {
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host.contains("youtube.com") {
            if let Some((_, vid)) = parsed.query_pairs().find(|(k, _)| k == "v") {
                if !vid.is_empty() {
                    return format!("yt:{vid}");
                }
            }
            if let Some(rest) = parsed.path().strip_prefix("/shorts/") {
                let vid = rest.split('/').next().unwrap_or("");
                if !vid.is_empty() {
                    return format!("yt:{vid}");
                }
            }
        } else if host == "youtu.be" {
            let vid = parsed.path().trim_matches('/').split('/').next().unwrap_or("");
            if !vid.is_empty() {
                return format!("yt:{vid}");
            }
        }
    }
    url.to_string()
}

pub fn get_cached_probe(url: &str) -> Option<ProbeResponse> {
    let ck = canonical_cache_key(url);
    let guard = probe_cache().read();
    if let Some((ts, resp)) = guard.get(&ck).or_else(|| guard.get(url)) {
        if ts.elapsed() < Duration::from_secs(600) {
            return Some(resp.clone());
        }
    }
    None
}

pub fn get_cached_stream_pair(page_url: &str, format_id: &str) -> Option<CachedStreamPair> {
    let ck = canonical_cache_key(page_url);
    let guard = stream_pair_cache().read();

    // 1. Exact key match (canonical or raw URL)
    for base in [&ck, page_url] {
        let key = format!("{base}||{format_id}");
        if let Some(pair) = guard.get(&key) {
            if pair.created.elapsed() < Duration::from_secs(600) {
                return Some(pair.clone());
            }
        }
    }

    // 2. Leading itag match (e.g. `137+bestaudio[ext=m4a]/137+bestaudio/137` -> `itag:137`)
    let leading = format_id.split(|c| c == '+' || c == '/').next().unwrap_or("").trim();
    if !leading.is_empty() && leading.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        let itag_key = format!("{ck}||itag:{leading}");
        if let Some(pair) = guard.get(&itag_key) {
            if pair.created.elapsed() < Duration::from_secs(600) {
                return Some(pair.clone());
            }
        }
    }
    None
}

pub fn is_webpage_video_site(parsed: &Url) -> bool {
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path_lower = parsed.path().to_ascii_lowercase();
    if [
        ".mp4", ".mkv", ".webm", ".mp3", ".m4a", ".flac", ".wav", ".ogg", ".opus",
        ".ts", ".m2ts", ".m3u8", ".mpd", ".zip", ".7z", ".rar", ".iso", ".exe",
        ".msi", ".pdf", ".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".avif",
        ".glb", ".gltf", ".obj", ".fbx", ".stl", ".usdz", ".blend", ".3mf", ".ply", ".dae",
    ]
    .iter()
    .any(|ext| path_lower.ends_with(ext))
    {
        return false;
    }
    EXTRACTOR_HOSTS
        .iter()
        .any(|h| host == *h || host.ends_with(&format!(".{h}")))
}

fn configure_ytdlp_env(cmd: &mut tokio::process::Command) {
    cmd.env("PYTHONUTF8", "1");
    cmd.env("PYTHONUNBUFFERED", "1");
    cmd.env("PYTHONIOENCODING", "utf-8");

    if let Ok(self_exe) = std::env::current_exe() {
        if let Some(dist_dir) = self_exe.parent() {
            let existing = std::env::var_os("PATH").unwrap_or_default();
            let mut paths = vec![strip_verbatim_prefix(dist_dir)];
            paths.extend(std::env::split_paths(&existing));
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
    }
}

fn extract_json_headers(f: &Value, root_meta: &Value) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for src in [root_meta.get("http_headers"), f.get("http_headers")] {
        if let Some(obj) = src.and_then(|v| v.as_object()) {
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    map.insert(k.to_ascii_lowercase(), s.to_string());
                }
            }
        }
    }
    map
}

fn is_direct_http_protocol(f: &Value) -> bool {
    let proto = f["protocol"].as_str().unwrap_or("https").to_ascii_lowercase();
    let url = f["url"].as_str().unwrap_or("");
    (proto == "https" || proto == "http") && url.starts_with("http") && !url.contains(".m3u8")
}

pub async fn probe_via_extractor(url: &str, proxy_url: &str, cookies_browser: &str) -> Result<ProbeResponse> {
    if let Some(cached) = get_cached_probe(url) {
        return Ok(cached);
    }

    let ytdlp = find_ytdlp().ok_or_else(|| {
        anyhow!("yt-dlp.exe not found. Run: winget install yt-dlp.yt-dlp")
    })?;

    let mut cmd = new_hidden_cmd(&ytdlp);
    configure_ytdlp_env(&mut cmd);
    cmd.args([
        "--dump-single-json",
        "--no-playlist",
        "--no-warnings",
        "--skip-download",
    ]);
    if !proxy_url.trim().is_empty() {
        cmd.arg("--proxy").arg(proxy_url.trim());
    }
    let safe_cb = validate_cookies_browser(cookies_browser);
    if !safe_cb.is_empty() {
        cmd.arg("--cookies-from-browser").arg(&safe_cb);
    }
    cmd.arg("--").arg(url);

    let output = tokio::time::timeout(Duration::from_secs(35), cmd.output())
        .await
        .map_err(|_| anyhow!("Format probe timed out after 35s"))?
        .context("Failed to execute yt-dlp probe")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("Probe failed: {}", stderr.trim()));
    }

    let meta: Value = serde_json::from_slice(&output.stdout).context("Invalid JSON from yt-dlp")?;
    let title = meta["title"].as_str().unwrap_or("Untitled Media").to_string();
    let uploader = meta["uploader"].as_str().map(|s| s.to_string());
    let duration_secs = meta["duration"].as_f64().map(|d| d as u64);
    let thumbnail = meta["thumbnail"].as_str().map(|s| s.to_string());

    // First pass: find best direct M4A audio & best overall direct audio for instant native Rust muxing!
    let mut best_m4a_audio: Option<(u64, String, HashMap<String, String>)> = None;
    let mut best_any_audio: Option<(u64, String, HashMap<String, String>)> = None;

    if let Some(arr) = meta["formats"].as_array() {
        for f in arr {
            let vcodec = f["vcodec"].as_str().unwrap_or("none");
            let acodec = f["acodec"].as_str().unwrap_or("none");
            if (vcodec == "none" || vcodec.is_empty()) && acodec != "none" && !acodec.is_empty() && is_direct_http_protocol(f) {
                let abr = f["abr"].as_f64().or_else(|| f["tbr"].as_f64()).unwrap_or(0.0) as u64;
                let aurl = f["url"].as_str().unwrap_or("").to_string();
                let ext = f["ext"].as_str().unwrap_or("");
                let hdrs = extract_json_headers(f, &meta);
                if ext == "m4a" {
                    if best_m4a_audio.as_ref().map(|b| abr > b.0).unwrap_or(true) {
                        best_m4a_audio = Some((abr, aurl.clone(), hdrs.clone()));
                    }
                }
                if best_any_audio.as_ref().map(|b| abr > b.0).unwrap_or(true) {
                    best_any_audio = Some((abr, aurl, hdrs));
                }
            }
        }
    }

    let mut video_formats: Vec<(u32, u32, u64, DiscoveredFormat)> = Vec::new();
    let mut audio_formats: Vec<(u64, DiscoveredFormat)> = Vec::new();
    let mut image_formats: Vec<DiscoveredFormat> = Vec::new();
    let mut sub_formats: Vec<DiscoveredFormat> = Vec::new();
    let mut pair_entries: Vec<(String, CachedStreamPair)> = Vec::new();

    if let Some(arr) = meta["formats"].as_array() {
        for f in arr {
            let fid = match f["format_id"].as_str() {
                Some(id) if !id.is_empty() => id.to_string(),
                _ => continue,
            };
            let ext = f["ext"].as_str().unwrap_or("mp4").to_string();
            let vcodec = f["vcodec"].as_str().unwrap_or("none").to_string();
            let acodec = f["acodec"].as_str().unwrap_or("none").to_string();

            if ext == "mhtml" || vcodec == "images" {
                continue;
            }

            let filesize = f["filesize"]
                .as_u64()
                .or_else(|| f["filesize_approx"].as_u64())
                .unwrap_or(0);
            let width = f["width"].as_u64().unwrap_or(0) as u32;
            let height = f["height"].as_u64().unwrap_or(0) as u32;
            let fps = f["fps"].as_f64().map(|v| v.round() as u32).filter(|&v| v > 0);
            let tbr = f["tbr"].as_f64().unwrap_or(0.0) as u64;
            let abr = f["abr"].as_f64().unwrap_or(0.0) as u64;
            let note = f["format_note"].as_str().unwrap_or("");
            let is_direct = is_direct_http_protocol(f);
            let raw_url = f["url"].as_str().map(|s| s.to_string());
            let hdrs = extract_json_headers(f, &meta);

            let has_v = vcodec != "none" && !vcodec.is_empty();
            let has_a = acodec != "none" && !acodec.is_empty();

            if has_v {
                let short_vc = short_codec(&vcodec);
                let fps_str = fps.map(|v| format!(" {v}fps")).unwrap_or_default();
                let res_label = if height > 0 {
                    format!("{height}p{fps_str}")
                } else if !note.is_empty() {
                    note.to_string()
                } else {
                    "Video".to_string()
                };
                let dims = if width > 0 && height > 0 {
                    format!("{width}x{height}")
                } else {
                    res_label.clone()
                };

                let (effective_fid, merge_ext, audio_note, paired_audio_url) = if has_a {
                    (fid.clone(), ext.clone(), short_codec(&acodec), None)
                } else if ext == "mp4" {
                    let a_url = best_m4a_audio
                        .as_ref()
                        .or(best_any_audio.as_ref())
                        .map(|a| a.1.clone());
                    (
                        format!("{fid}+bestaudio[ext=m4a]/{fid}+bestaudio/{fid}"),
                        "mp4".to_string(),
                        "Auto Audio".to_string(),
                        a_url,
                    )
                } else {
                    let a_url = best_any_audio.as_ref().map(|a| a.1.clone());
                    (
                        format!("{fid}+bestaudio/{fid}"),
                        "mkv".to_string(),
                        "Auto Audio".to_string(),
                        a_url,
                    )
                };

                if is_direct {
                    if let Some(vurl) = &raw_url {
                        let ck = canonical_cache_key(url);
                        let p_obj = CachedStreamPair {
                            title: title.clone(),
                            video_url: vurl.clone(),
                            audio_url: paired_audio_url.clone(),
                            headers: hdrs.clone(),
                            ext: merge_ext.clone(),
                            created: Instant::now(),
                        };
                        pair_entries.push((format!("{ck}||itag:{fid}"), p_obj.clone()));
                        pair_entries.push((format!("{ck}||{effective_fid}"), p_obj.clone()));
                        pair_entries.push((
                            format!("{url}||{effective_fid}"),
                            CachedStreamPair {
                                title: title.clone(),
                                video_url: vurl.clone(),
                                audio_url: paired_audio_url.clone(),
                                headers: hdrs.clone(),
                                ext: merge_ext.clone(),
                                created: Instant::now(),
                            },
                        ));
                    }
                }

                let label = format!(
                    "{res_label} • {short_vc} + {audio_note} ({})",
                    merge_ext.to_uppercase()
                );

                video_formats.push((
                    height,
                    fps.unwrap_or(0),
                    tbr,
                    DiscoveredFormat {
                        format_id: effective_fid,
                        kind: "video".into(),
                        label,
                        ext: merge_ext.clone(),
                        resolution: dims,
                        fps,
                        vcodec: short_vc,
                        acodec: audio_note,
                        filesize,
                        direct_url: None,
                        audio_url: None,
                        stream_headers: None,
                        output_format: merge_ext,
                    },
                ));
            } else if has_a {
                let short_ac = short_codec(&acodec);
                let kbps = if abr > 0 { abr } else { tbr };
                let lang = f["language"].as_str().unwrap_or("");
                let lang_tag = if !lang.is_empty() {
                    format!(" [{lang}]")
                } else {
                    String::new()
                };

                if is_direct {
                    if let Some(aurl) = &raw_url {
                        let ck = canonical_cache_key(url);
                        let a_obj = CachedStreamPair {
                            title: title.clone(),
                            video_url: aurl.clone(),
                            audio_url: None,
                            headers: hdrs.clone(),
                            ext: ext.clone(),
                            created: Instant::now(),
                        };
                        pair_entries.push((format!("{ck}||itag:{fid}"), a_obj.clone()));
                        pair_entries.push((
                            format!("{url}||{fid}"),
                            CachedStreamPair {
                                title: title.clone(),
                                video_url: aurl.clone(),
                                audio_url: None,
                                headers: hdrs.clone(),
                                ext: ext.clone(),
                                created: Instant::now(),
                            },
                        ));
                    }
                }

                let label = format!(
                    "Audio {kbps}kbps{lang_tag} • {short_ac} ({})",
                    ext.to_uppercase()
                );
                audio_formats.push((
                    kbps,
                    DiscoveredFormat {
                        format_id: fid,
                        kind: "audio".into(),
                        label,
                        ext: ext.clone(),
                        resolution: format!("{kbps} kbps"),
                        fps: None,
                        vcodec: "none".into(),
                        acodec: short_ac,
                        filesize,
                        direct_url: None,
                        audio_url: None,
                        stream_headers: None,
                        output_format: "auto".into(),
                    },
                ));
            }
        }
    }

    video_formats.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
    audio_formats.sort_by(|a, b| b.0.cmp(&a.0));

    // Cache highest-resolution DIRECT HTTP video+audio pair for instant native Rust execution!
    for (_, _, _, vf) in &video_formats {
        let cand_key = format!("{url}||{}", vf.format_id);
        if let Some((_, pair)) = pair_entries.iter().find(|(k, _)| k == &cand_key).cloned() {
            let ck_b = canonical_cache_key(url);
            pair_entries.push((format!("{ck_b}||bestvideo+bestaudio/best"), pair.clone()));
            pair_entries.push((format!("{url}||bestvideo+bestaudio/best"), pair));
            break;
        }
    }
    if let Some((_, best_aurl, best_ahdrs)) = &best_any_audio {
        let ck_a = canonical_cache_key(url);
        pair_entries.push((
            format!("{ck_a}||bestaudio/best"),
            CachedStreamPair {
                title: title.clone(),
                video_url: best_aurl.clone(),
                audio_url: None,
                headers: best_ahdrs.clone(),
                ext: "m4a".into(),
                created: Instant::now(),
            },
        ));
        pair_entries.push((
            format!("{url}||bestaudio/best"),
            CachedStreamPair {
                title: title.clone(),
                video_url: best_aurl.clone(),
                audio_url: None,
                headers: best_ahdrs.clone(),
                ext: "m4a".into(),
                created: Instant::now(),
            },
        ));
    }

    // Store resolved stream pairs in global RAM cache for <30ms Rust engine launch!
    {
        let mut sc = stream_pair_cache().write();
        if sc.len() > 2000 {
            sc.retain(|_, v| v.created.elapsed() < Duration::from_secs(600));
        }
        for (k, v) in pair_entries {
            sc.insert(k, v);
        }
    }

    let mut final_formats: Vec<DiscoveredFormat> = Vec::new();
    final_formats.push(DiscoveredFormat {
        format_id: "bestvideo+bestaudio/best".into(),
        kind: "video".into(),
        label: "Best Available Video + Audio (Instant Native Engine)".into(),
        ext: "mkv".into(),
        resolution: "Max Native".into(),
        fps: None,
        vcodec: "Best".into(),
        acodec: "Best".into(),
        filesize: 0,
        direct_url: None,
        audio_url: None,
        stream_headers: None,
        output_format: "mkv".into(),
    });
    for (_, _, _, vf) in video_formats {
        final_formats.push(vf);
    }
    for (_, af) in audio_formats {
        final_formats.push(af);
    }
    for (codec_label, out_ext) in [
        ("Extract Best Audio -> MP3 (320k)", "mp3"),
        ("Extract Best Audio -> FLAC (Lossless)", "flac"),
        ("Extract Best Audio -> WAV (PCM)", "wav"),
        ("Extract Best Audio -> M4A (AAC)", "m4a"),
    ] {
        final_formats.push(DiscoveredFormat {
            format_id: "bestaudio/best".into(),
            kind: "audio".into(),
            label: codec_label.into(),
            ext: out_ext.into(),
            resolution: "Best Audio".into(),
            fps: None,
            vcodec: "none".into(),
            acodec: out_ext.to_uppercase(),
            filesize: 0,
            direct_url: None,
            audio_url: None,
            stream_headers: None,
            output_format: out_ext.into(),
        });
    }

    if let Some(thumbs) = meta["thumbnails"].as_array() {
        let mut sorted_thumbs: Vec<(u64, String, u64, u64)> = Vec::new();
        for t in thumbs {
            if let Some(u) = t["url"].as_str() {
                let w = t["width"].as_u64().unwrap_or(0);
                let h = t["height"].as_u64().unwrap_or(0);
                sorted_thumbs.push((w * h, u.to_string(), w, h));
            }
        }
        sorted_thumbs.sort_by(|a, b| b.0.cmp(&a.0));
        let mut seen_dims = std::collections::HashSet::new();
        for (_, u, w, h) in sorted_thumbs.into_iter().take(6) {
            let key = format!("{w}x{h}");
            if !seen_dims.insert(key) {
                continue;
            }
            let ext = u
                .split('?')
                .next()
                .and_then(|p| p.rsplit('.').next())
                .filter(|e| e.len() <= 5)
                .unwrap_or("jpg")
                .to_ascii_lowercase();
            let res_txt = if w > 0 && h > 0 {
                format!("{w}x{h}")
            } else {
                "Original".into()
            };
            image_formats.push(DiscoveredFormat {
                format_id: "direct_image".into(),
                kind: "image".into(),
                label: format!("Thumbnail Image {res_txt} ({})", ext.to_uppercase()),
                ext: ext.clone(),
                resolution: res_txt,
                fps: None,
                vcodec: "Image".into(),
                acodec: "none".into(),
                filesize: 0,
                direct_url: Some(u),
                audio_url: None,
                stream_headers: None,
                output_format: ext,
            });
        }
    }
    final_formats.extend(image_formats);

    if let Some(subs) = meta["subtitles"].as_object() {
        for (lang, tracks) in subs.iter().take(6) {
            if let Some(arr) = tracks.as_array() {
                if let Some(track) = arr.iter().find(|t| t["ext"] == "vtt").or_else(|| arr.first()) {
                    if let Some(sub_url) = track["url"].as_str() {
                        let ext = track["ext"].as_str().unwrap_or("vtt").to_string();
                        sub_formats.push(DiscoveredFormat {
                            format_id: format!("sub_{lang}"),
                            kind: "subtitle".into(),
                            label: format!("Subtitles [{lang}] ({})", ext.to_uppercase()),
                            ext: ext.clone(),
                            resolution: lang.to_uppercase(),
                            fps: None,
                            vcodec: "Text".into(),
                            acodec: "none".into(),
                            filesize: 0,
                            direct_url: Some(sub_url.to_string()),
                            audio_url: None,
                            stream_headers: None,
                            output_format: ext,
                        });
                    }
                }
            }
        }
    }
    final_formats.extend(sub_formats);

    let resp = ProbeResponse {
        url: url.to_string(),
        title,
        uploader,
        duration_secs,
        thumbnail,
        source_kind: "EXTRACTOR".into(),
        formats: final_formats,
    };

    {
        let mut pc = probe_cache().write();
        if pc.len() > 200 {
            pc.retain(|_, (ts, _)| ts.elapsed() < Duration::from_secs(600));
        }
        pc.insert(canonical_cache_key(url), (Instant::now(), resp.clone()));
        pc.insert(url.to_string(), (Instant::now(), resp.clone()));
    }

    Ok(resp)
}

fn short_codec(raw: &str) -> String {
    let l = raw.to_ascii_lowercase();
    if l.starts_with("av01") {
        "AV1".into()
    } else if l.starts_with("vp09") || l.starts_with("vp9") {
        "VP9".into()
    } else if l.starts_with("avc1") || l.contains("h264") {
        "H.264".into()
    } else if l.starts_with("hev1") || l.starts_with("hvc1") || l.contains("hevc") {
        "H.265".into()
    } else if l.starts_with("mp4a") {
        "AAC".into()
    } else if l.contains("opus") {
        "Opus".into()
    } else {
        raw.split('.').next().unwrap_or(raw).to_uppercase()
    }
}

/// Hardened yt-dlp fallback engine with strictly sanitized output filenames (fixes [Errno 22] Invalid argument!).

#[derive(Debug, Clone, Default)]
pub struct YtDlpMediaOpts {
    pub embed_subs: bool,
    pub embed_thumbnail: bool,
    pub embed_chapters: bool,
    pub sponsorblock_mode: String,
}

/// Builds optional yt-dlp rich-media post-processing arguments cleanly.
pub fn build_ytdlp_media_args(opts: &YtDlpMediaOpts, is_audio_only: bool) -> Vec<&'static str> {
    let mut args = Vec::new();
    if opts.embed_subs && !is_audio_only {
        args.extend(["--embed-subs", "--sub-langs", "en.*,en"]);
    }
    if opts.embed_thumbnail {
        args.push("--embed-thumbnail");
    }
    if opts.embed_chapters {
        args.push("--embed-chapters");
    }
    match opts.sponsorblock_mode.trim().to_ascii_lowercase().as_str() {
        "mark" => args.extend(["--sponsorblock-mark", "all"]),
        "remove" => args.extend(["--sponsorblock-remove", "sponsor,selfpromo,interaction"]),
        _ => {}
    }
    args
}

#[allow(clippy::too_many_arguments)]
pub async fn download_via_extractor(
    url: &str,
    quality: &str,
    format_id: Option<&str>,
    output_format: Option<&str>,
    output_dir: &Path,
    concurrency: usize,
    proxy_url: &str,
    cookies_browser: &str,
    browser_headers: &HashMap<String, String>,
    media_opts: &YtDlpMediaOpts,
    job: Arc<DownloadJob>,
) -> Result<PathBuf> {
    let ytdlp = find_ytdlp().ok_or_else(|| {
        anyhow!("yt-dlp.exe not found. Run: winget install yt-dlp.yt-dlp")
    })?;

    std::fs::create_dir_all(output_dir).context("Failed to create output directory")?;
    let clean_dir = strip_verbatim_prefix(&std::fs::canonicalize(output_dir)?);
    let started_at = SystemTime::now();

    let out_fmt = output_format
        .map(validate_output_format)
        .transpose()?
        .unwrap_or_else(|| "auto".to_string());

    {
        *job.media_type.lock() = if out_fmt != "auto" {
            out_fmt.to_uppercase()
        } else {
            "STREAM".into()
        };
        *job.status.lock() = "Extracting".into();
        *job.detail.lock() = "Fetching streams via yt-dlp...".into();
    }

    let mut cmd = new_hidden_cmd(&ytdlp);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).current_dir(&clean_dir);
    configure_ytdlp_env(&mut cmd);

    cmd.args([
        "--no-simulate",
        "--no-quiet",
        "--no-color",
        "--progress",
        "--newline",
        "--no-playlist",
        "--windows-filenames",
        "--restrict-filenames",
        "--no-continue",
        "--no-part",
        "--no-mtime",
        "--concurrent-fragments",
    ])
    .arg(concurrency.clamp(4, 32).to_string());

    // Forward browser Referer & User-Agent so gated video embeds succeed
    if let Some(ref_val) = browser_headers.get("referer") {
        if !ref_val.is_empty() && !ref_val.starts_with('-') {
            cmd.arg("--referer").arg(ref_val);
        }
    }
    if let Some(ua_val) = browser_headers.get("user-agent") {
        if !ua_val.is_empty() && !ua_val.starts_with('-') {
            cmd.arg("--user-agent").arg(ua_val);
        }
    }

    // Pure-ASCII 16-char temp filename eliminates Windows Python [Errno 22] Invalid argument 100%!
    // Rust renames the finished file natively to the real human-readable title immediately after.
    let short_id: String = job.id.chars().filter(|c| c.is_ascii_alphanumeric()).take(10).collect();
    let ascii_prefix = format!("hp_{short_id}");
    cmd.arg("-o").arg(format!("{ascii_prefix}.%(ext)s"));

    if let Some(ff) = find_ffmpeg() {
        if let Some(ff_dir) = ff.parent() {
            cmd.arg("--ffmpeg-location").arg(strip_verbatim_prefix(ff_dir));
        }
    }

    if !proxy_url.trim().is_empty() {
        cmd.arg("--proxy").arg(proxy_url.trim());
    }
    let safe_cb = validate_cookies_browser(cookies_browser);
    if !safe_cb.is_empty() {
        cmd.arg("--cookies-from-browser").arg(&safe_cb);
    }

    if let Some(raw_fid) = format_id.filter(|s| !s.trim().is_empty()) {
        let safe_fid = validate_format_id(raw_fid)?;
        cmd.arg("-f").arg(&safe_fid);

        match out_fmt.as_str() {
            "mp3" | "flac" | "wav" | "m4a" | "opus" | "aac" | "ogg" => {
                cmd.args(["-x", "--audio-format", &out_fmt, "--audio-quality", "0"]);
            }
            "mp4" | "mkv" | "webm" | "mov" => {
                cmd.args(["--merge-output-format", &out_fmt]);
            }
            _ => {}
        }
    } else {
        match quality {
            "audio" => {
                cmd.args(["-f", "bestaudio/best", "-x", "--audio-format", "mp3", "--audio-quality", "0"]);
            }
            "2160p" => {
                cmd.args(["-f", "bestvideo[height<=2160]+bestaudio/best[height<=2160]/best", "--merge-output-format", "mkv"]);
            }
            "1440p" => {
                cmd.args(["-f", "bestvideo[height<=1440]+bestaudio/best[height<=1440]/best", "--merge-output-format", "mkv"]);
            }
            "1080p" => {
                cmd.args(["-f", "bestvideo[height<=1080][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=1080]+bestaudio/best[height<=1080]/best", "--merge-output-format", "mp4"]);
            }
            "720p" => {
                cmd.args(["-f", "bestvideo[height<=720][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=720]+bestaudio/best[height<=720]/best", "--merge-output-format", "mp4"]);
            }
            "480p" => {
                cmd.args(["-f", "bestvideo[height<=480][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=480]+bestaudio/best[height<=480]/best", "--merge-output-format", "mp4"]);
            }
            _ => {
                cmd.args(["-f", "bestvideo[ext=mp4]+bestaudio[ext=m4a]/bestvideo+bestaudio/best", "--merge-output-format", "mp4"]);
            }
        }
    }

    let is_audio_only = matches!(out_fmt.as_str(), "mp3" | "flac" | "wav" | "m4a" | "opus" | "aac" | "ogg")
        || (format_id.is_none() && quality == "audio");
    let rich_args = build_ytdlp_media_args(media_opts, is_audio_only);
    if !rich_args.is_empty() {
        cmd.args(rich_args);
    }

    cmd.args([
        "--progress-template",
        "download:HP_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s",
        "--print",
        "before_dl:HP_TITLE|%(title)s",
        "--print",
        "after_move:HP_FINAL|%(filepath)s",
        "--",
    ]);
    cmd.arg(url);

    let mut child = cmd.spawn().context("Failed to launch yt-dlp.exe")?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("Missing stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| anyhow!("Missing stderr"))?;

    let (tx, mut rx) = mpsc::unbounded_channel::<(bool, String)>();
    let tx_out = tx.clone();
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = tx_out.send((false, line));
        }
    });
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let _ = tx.send((true, line));
        }
    });

    let mut final_path: Option<PathBuf> = None;
    let mut fallback_dest: Option<PathBuf> = None;
    let mut last_err = String::new();

    loop {
        if job.cancel_flag.load(Ordering::Acquire) || job.pause_flag.load(Ordering::Acquire) {
            let _ = child.kill().await;
            let _ = child.wait().await;
            cleanup_ytdlp_temp_files(&clean_dir, &ascii_prefix, None);
            if job.cancel_flag.load(Ordering::Acquire) {
                return Err(anyhow!("Cancelled"));
            }
            return Err(anyhow!("Paused"));
        }

        let item = tokio::select! {
            msg = rx.recv() => msg,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                continue;
            }
        };

        let Some((is_err_stream, raw_line)) = item else {
            break;
        };

        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }

        if let Some(title) = line.strip_prefix("HP_TITLE|") {
            let t = sanitize_filename_stem(title.trim());
            if !t.is_empty() && t != "NA" && t != "download" {
                *job.filename.lock() = t.clone();
                *job.detail.lock() = format!("Downloading: {t}");
            }
        } else if let Some(prog) = line.strip_prefix("HP_PROG|") {
            *job.status.lock() = "Downloading".into();
            let parts: Vec<&str> = prog.split('|').collect();
            if parts.len() >= 4 {
                let dl = parse_f64_u64(parts[0]);
                let tot = parse_f64_u64(parts[1]).max(parse_f64_u64(parts[2]));
                let spd = parse_f64_u64(parts[3]);
                if tot > 0 {
                    job.total_bytes.store(tot, Ordering::Relaxed);
                }
                if dl > 0 {
                    job.downloaded_bytes.store(dl, Ordering::Relaxed);
                    job.bytes_transferred_meter.store(dl, Ordering::Relaxed);
                }
                job.speed_bps.store(spd, Ordering::Relaxed);
                if tot > 0 {
                    let pct = (dl as f64 / tot as f64 * 100.0).min(100.0);
                    *job.detail.lock() = format!("Transferring stream ({pct:.1}%)");
                }
            }
        } else if let Some(fp) = line.strip_prefix("HP_FINAL|") {
            let p = PathBuf::from(fp.trim());
            if p.exists() {
                final_path = Some(p);
            }
        } else if let Some(rest) = line.strip_prefix("[Merger] Merging formats into \"") {
            *job.status.lock() = "Muxing".into();
            *job.detail.lock() = "Merging video + audio via FFmpeg...".into();
            if let Some(p_str) = rest.strip_suffix('"') {
                fallback_dest = Some(PathBuf::from(p_str));
            }
        } else if let Some(rest) = line.strip_prefix("[ExtractAudio] Destination: ") {
            *job.status.lock() = "Muxing".into();
            *job.detail.lock() = "Extracting audio via FFmpeg...".into();
            fallback_dest = Some(PathBuf::from(rest.trim()));
        } else if let Some(rest) = line.strip_prefix("[download] Destination: ") {
            let p = PathBuf::from(rest.trim());
            if let Some(stem) = p.file_name().and_then(|n| n.to_str()) {
                let cur = job.filename.lock().clone();
                if cur.is_empty() || cur == "Initializing..." || cur.starts_with("Resolving ") {
                    *job.filename.lock() = stem.to_string();
                }
            }
            fallback_dest = Some(p);
            *job.status.lock() = "Downloading".into();
        } else if line.contains("has already been downloaded") {
            if let Some(rest) = line.strip_prefix("[download] ") {
                if let Some(path_part) = rest.strip_suffix(" has already been downloaded") {
                    fallback_dest = Some(PathBuf::from(path_part.trim()));
                }
            }
        } else if line.starts_with("ERROR:") || line.contains("Unable to open file:") {
            last_err = line.to_string();
            *job.detail.lock() = last_err.clone();
        } else if is_err_stream && !line.starts_with("WARNING:") {
            if last_err.is_empty() {
                last_err = line.to_string();
            }
            *job.detail.lock() = line.chars().take(120).collect();
        } else if line.starts_with('[') {
            *job.detail.lock() = line.chars().take(120).collect();
        }
    }

    let status = child.wait().await?;

    if !status.success() {
        cleanup_ytdlp_temp_files(&clean_dir, &ascii_prefix, None);
        let msg = if last_err.is_empty() {
            format!("yt-dlp exited with {status}")
        } else {
            last_err
        };
        return Err(anyhow!("{msg}"));
    }

    let raw_resolved = final_path
        .or_else(|| fallback_dest.filter(|p| p.exists()))
        .or_else(|| find_file_with_prefix(&clean_dir, &ascii_prefix))
        .or_else(|| find_newest_output_file(&clean_dir, started_at))
        .ok_or_else(|| anyhow!("Download finished but output file was not found in {}", clean_dir.display()))?;

    // Rename pure-ASCII temp output (`hp_xxxx.mkv`) natively to the real video/audio title!
    let final_resolved = {
        let ext_str = raw_resolved
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("mp4");
        let title_cand = {
            let cur = job.filename.lock().clone();
            if !cur.is_empty() && !cur.starts_with("Resolving ") && !cur.starts_with("hp_") && cur != "Initializing..." {
                Some(cur)
            } else {
                job.page_title.clone()
            }
        };
        if let Some(t) = title_cand {
            let clean_stem = sanitize_filename_stem(&t);
            let desired_name = if clean_stem.to_ascii_lowercase().ends_with(&format!(".{}", ext_str.to_ascii_lowercase())) {
                clean_stem
            } else {
                format!("{clean_stem}.{ext_str}")
            };
            if let Ok(target_path) = safe_destination_path(&clean_dir, &desired_name, true) {
                if target_path != raw_resolved && std::fs::rename(&raw_resolved, &target_path).is_ok() {
                    target_path
                } else {
                    raw_resolved
                }
            } else {
                raw_resolved
            }
        } else {
            raw_resolved
        }
    };

    // Remove any unmerged `hp_<id>.f*.mp4/webm` fragments left behind by yt-dlp
    cleanup_ytdlp_temp_files(&clean_dir, &ascii_prefix, Some(&final_resolved));

    if let Ok(meta) = std::fs::metadata(&final_resolved) {
        job.total_bytes.store(meta.len(), Ordering::Relaxed);
        job.downloaded_bytes.store(meta.len(), Ordering::Relaxed);
    }
    Ok(final_resolved)
}

/// Removes temporary `hp_<short_id>.*` yt-dlp fragments (e.g. `hp_30522447a7.f399.mp4`),
/// optionally preserving `keep_path` when cleaning up after a completed download.
fn cleanup_ytdlp_temp_files(dir: &Path, ascii_prefix: &str, keep_path: Option<&Path>) {
    let prefix_dot = format!("{}.", ascii_prefix.to_ascii_lowercase());
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if let Some(keep) = keep_path {
            if p == keep {
                continue;
            }
        }
        let fname = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if fname.starts_with(&prefix_dot) && p.is_file() {
            let _ = std::fs::remove_file(&p);
        }
    }
}

fn find_newest_output_file(dir: &Path, since: SystemTime) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let cutoff = since
        .checked_sub(Duration::from_secs(5))
        .unwrap_or(since);
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".part") || name.ends_with(".ytdl") || name.ends_with(".tmp") {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(mtime) = meta.modified() {
                if mtime >= cutoff && meta.len() > 0 {
                    if best.as_ref().map(|(bt, _)| mtime > *bt).unwrap_or(true) {
                        best = Some((mtime, p));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn parse_f64_u64(s: &str) -> u64 {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .map(|v| v as u64)
        .unwrap_or(0)
}


fn find_file_with_prefix(dir: &Path, prefix: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.starts_with(prefix) && !name.ends_with(".part") && !name.ends_with(".ytdl") && !name.ends_with(".tmp") {
            return Some(p);
        }
    }
    None
}


// ==============================================================================
// PHASE C: YOUTUBE / MEDIA PLAYLIST & CHANNEL INSPECTOR (--flat-playlist)
// ==============================================================================
#[derive(Debug, Clone, Serialize)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration_secs: Option<u64>,
    pub uploader: Option<String>,
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaylistProbeResponse {
    pub url: String,
    pub title: String,
    pub uploader: Option<String>,
    pub entry_count: usize,
    pub entries: Vec<PlaylistEntry>,
}

#[allow(dead_code)]
pub fn is_playlist_url(raw_url: &str) -> bool {
    let low = raw_url.trim().to_ascii_lowercase();
    if low.contains("list=") || low.contains("/playlist") || low.contains("/sets/") || low.contains("/albums/") {
        return true;
    }
    if (low.contains("youtube.com/@") || low.contains("youtube.com/channel/") || low.contains("youtube.com/c/"))
        && !low.contains("/watch")
    {
        return true;
    }
    false
}

pub fn parse_flat_playlist_json(raw_url: &str, json: &Value) -> Result<PlaylistProbeResponse> {
    let pl_title = json
        .get("title")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Media Playlist".into());
    let pl_uploader = json
        .get("uploader")
        .or_else(|| json.get("channel"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let raw_entries = json
        .get("entries")
        .and_then(|v| v.as_array())
        .ok_or_else(|| anyhow!("URL did not return a playlist entry list"))?;

    let is_yt = raw_url.to_ascii_lowercase().contains("youtube.com")
        || raw_url.to_ascii_lowercase().contains("youtu.be");

    let mut entries = Vec::new();
    for (idx, item) in raw_entries.iter().enumerate() {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != "[Private video]" && s != "[Deleted video]")
            .unwrap_or_else(|| {
                if id.is_empty() {
                    format!("Item {}", idx + 1)
                } else {
                    format!("Video {id}")
                }
            });

        // Skip unavailable tombstones
        if let Some(raw_t) = item.get("title").and_then(|v| v.as_str()) {
            if raw_t == "[Private video]" || raw_t == "[Deleted video]" {
                continue;
            }
        }

        let item_url = item
            .get("webpage_url")
            .or_else(|| item.get("url"))
            .and_then(|v| v.as_str())
            .map(|s| {
                if s.starts_with("http://") || s.starts_with("https://") {
                    s.to_string()
                } else if is_yt && !s.is_empty() {
                    format!("https://www.youtube.com/watch?v={s}")
                } else {
                    s.to_string()
                }
            })
            .or_else(|| {
                if is_yt && !id.is_empty() {
                    Some(format!("https://www.youtube.com/watch?v={id}"))
                } else {
                    None
                }
            });

        let Some(url) = item_url.filter(|u| u.starts_with("http")) else {
            continue;
        };

        let duration_secs = item
            .get("duration")
            .and_then(|v| v.as_f64())
            .map(|d| d.max(0.0) as u64);
        let uploader = item
            .get("uploader")
            .or_else(|| item.get("channel"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let thumbnail = item
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
            .or_else(|| {
                item.get("thumbnails")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.last())
                    .and_then(|t| t.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string())
            });

        entries.push(PlaylistEntry {
            index: entries.len() + 1,
            id,
            title,
            url,
            duration_secs,
            uploader,
            thumbnail,
        });
    }

    Ok(PlaylistProbeResponse {
        url: raw_url.to_string(),
        title: pl_title,
        uploader: pl_uploader,
        entry_count: entries.len(),
        entries,
    })
}

pub async fn probe_playlist_via_extractor(
    url: &str,
    proxy_url: &str,
    cookies_browser: &str,
) -> Result<PlaylistProbeResponse> {
    let ytdlp = find_ytdlp().ok_or_else(|| {
        anyhow!("yt-dlp.exe not found. Run: winget install yt-dlp.yt-dlp")
    })?;

    let mut cmd = new_hidden_cmd(&ytdlp);
    configure_ytdlp_env(&mut cmd);
    cmd.args([
        "--flat-playlist",
        "--dump-single-json",
        "--no-warnings",
        "--ignore-errors",
        "--playlist-end",
        "200",
    ]);
    if !proxy_url.trim().is_empty() {
        cmd.arg("--proxy").arg(proxy_url.trim());
    }
    let safe_cb = validate_cookies_browser(cookies_browser);
    if !safe_cb.is_empty() {
        cmd.arg("--cookies-from-browser").arg(&safe_cb);
    }
    cmd.arg("--").arg(url);

    let output = tokio::time::timeout(Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| anyhow!("Playlist scan timed out after 30s"))??;

    if !output.status.success() && output.stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(anyhow!("Playlist inspection failed: {}", stderr.trim()));
    }

    let json: Value = serde_json::from_slice(&output.stdout)
        .context("Failed to parse playlist metadata JSON")?;
    parse_flat_playlist_json(url, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_playlist_url_detection() {
        assert!(is_playlist_url("https://www.youtube.com/playlist?list=PL123456"));
        assert!(is_playlist_url("https://www.youtube.com/watch?v=abc&list=PL999"));
        assert!(is_playlist_url("https://www.youtube.com/@SomeChannel/videos"));
        assert!(!is_playlist_url("https://www.youtube.com/watch?v=abc12345678"));
    }

    #[test]
    fn test_parse_flat_playlist_json() {
        let sample = serde_json::json!({
            "title": "Rust Systems Course",
            "uploader": "TechChannel",
            "entries": [
                { "id": "vid001", "title": "Lesson 1: Ownership", "url": "vid001", "duration": 612.0 },
                { "id": "vid002", "title": "[Private video]", "url": "vid002" },
                { "id": "vid003", "title": "Lesson 2: Tokio Async", "webpage_url": "https://www.youtube.com/watch?v=vid003", "duration": 845.0 }
            ]
        });
        let parsed = parse_flat_playlist_json("https://www.youtube.com/playlist?list=PL1", &sample).unwrap();
        assert_eq!(parsed.title, "Rust Systems Course");
        assert_eq!(parsed.entry_count, 2);
        assert_eq!(parsed.entries[0].url, "https://www.youtube.com/watch?v=vid001");
        assert_eq!(parsed.entries[1].index, 2);
        assert_eq!(parsed.entries[1].duration_secs, Some(845));
    }

    #[test]
    fn test_build_ytdlp_media_args_subs_thumb_chapters_sponsorblock() {
        let opts = YtDlpMediaOpts {
            embed_subs: true,
            embed_thumbnail: true,
            embed_chapters: true,
            sponsorblock_mode: "remove".into(),
        };
        let video_args = build_ytdlp_media_args(&opts, false);
        assert!(video_args.contains(&"--embed-subs"));
        assert!(video_args.contains(&"--embed-thumbnail"));
        assert!(video_args.contains(&"--embed-chapters"));
        assert!(video_args.contains(&"--sponsorblock-remove"));

        let audio_args = build_ytdlp_media_args(&opts, true);
        assert!(!audio_args.contains(&"--embed-subs"));
        assert!(audio_args.contains(&"--embed-thumbnail"));
    }
}
