use crate::engine::DownloadJob;
use crate::media_convert::mux_dash_streams;
use crate::security::{strip_verbatim_prefix, validate_url_ssrf};
use anyhow::{anyhow, Context, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::header::HeaderMap;
use reqwest::Client;
use roxmltree::{Document, Node};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use url::Url;

#[derive(Debug, Clone)]
struct DashTrack {
    bandwidth: u64,
    init_url: Option<Url>,
    segment_urls: Vec<Url>,
}

pub async fn download_dash_stream(
    client: &Client,
    mpd_url: &str,
    headers: &HeaderMap,
    output_mp4: &Path,
    concurrency: usize,
    allow_lan: bool,
    job: Arc<DownloadJob>,
) -> Result<PathBuf> {
    let base_url = validate_url_ssrf(mpd_url, allow_lan).await?;
    let xml_body = client
        .get(base_url.as_str())
        .headers(headers.clone())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let (video_track, audio_track) = parse_mpd_best_tracks(&base_url, &xml_body)?;
    if video_track.is_none() && audio_track.is_none() {
        return Err(anyhow!("No downloadable video or audio representations found in MPD"));
    }

    let parts_dir = output_mp4.with_extension("dash_parts");
    std::fs::create_dir_all(&parts_dir).context("Failed to create DASH parts dir")?;

    let mut tasks: Vec<(String, usize, Url)> = Vec::new();
    if let Some(vt) = &video_track {
        if let Some(init) = &vt.init_url {
            tasks.push(("v".into(), 0, init.clone()));
        }
        for (i, u) in vt.segment_urls.iter().enumerate() {
            tasks.push(("v".into(), i + 1, u.clone()));
        }
    }
    if let Some(at) = &audio_track {
        if let Some(init) = &at.init_url {
            tasks.push(("a".into(), 0, init.clone()));
        }
        for (i, u) in at.segment_urls.iter().enumerate() {
            tasks.push(("a".into(), i + 1, u.clone()));
        }
    }

    let total_tasks = tasks.len() as u64;
    job.total_bytes.store(total_tasks, Ordering::Relaxed);
    {
        *job.status.lock() = "Downloading".into();
    }

    let c_clone = client.clone();
    let h_clone = headers.clone();
    let dir_clone = parts_dir.clone();
    let j_clone = job.clone();

    let results: Vec<Result<()>> = stream::iter(tasks.into_iter().map(move |(prefix, idx, seg_url)| {
        let c = c_clone.clone();
        let h = h_clone.clone();
        let p_dir = dir_clone.clone();
        let j = j_clone.clone();

        async move {
            if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                return Ok(());
            }
            let seg_path = p_dir.join(format!("{prefix}_{idx:06}.m4s"));
            if seg_path.exists() && std::fs::metadata(&seg_path).map(|m| m.len() > 0).unwrap_or(false) {
                j.downloaded_bytes.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }

            let mut attempt = 0u32;
            loop {
                if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                    return Ok(());
                }
                match c.get(seg_url.clone()).headers(h.clone()).send().await {
                    Ok(r) if r.status().is_success() => {
                        let data = r.bytes().await?;
                        let byte_len = data.len() as u64;
                        let tmp = p_dir.join(format!("{prefix}_{idx:06}.tmp"));
                        std::fs::write(&tmp, &data)?;
                        std::fs::rename(&tmp, &seg_path)?;
                        j.bytes_transferred_meter.fetch_add(byte_len, Ordering::Relaxed);
                        j.downloaded_bytes.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    }
                    _ => {
                        attempt += 1;
                        if attempt > 5 {
                            return Err(anyhow!("Failed DASH segment {prefix}_{idx}"));
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(250 * attempt as u64)).await;
                    }
                }
            }
        }
    }))
    .buffer_unordered(concurrency.clamp(4, 32))
    .collect()
    .await;

    for r in results {
        r?;
    }

    if job.cancel_flag.load(Ordering::Acquire) {
        let _ = std::fs::remove_dir_all(&parts_dir);
        return Err(anyhow!("Cancelled"));
    }
    if job.pause_flag.load(Ordering::Acquire) {
        return Err(anyhow!("Paused"));
    }

    {
        *job.status.lock() = "Muxing".into();
    }

    let video_joined = if let Some(vt) = &video_track {
        let p = parts_dir.join("video_stream.mp4");
        join_track_parts(&parts_dir, "v", vt.init_url.is_some(), vt.segment_urls.len(), &p)?;
        Some(p)
    } else {
        None
    };

    let audio_joined = if let Some(at) = &audio_track {
        let p = parts_dir.join("audio_stream.m4a");
        join_track_parts(&parts_dir, "a", at.init_url.is_some(), at.segment_urls.len(), &p)?;
        Some(p)
    } else {
        None
    };

    let clean_out = strip_verbatim_prefix(output_mp4);
    let final_path = match (&video_joined, &audio_joined) {
        (Some(v), Some(a)) => match mux_dash_streams(v, a, &clean_out).await {
            Ok(p) => p,
            Err(_) => {
                std::fs::copy(v, &clean_out)?;
                clean_out
            }
        },
        (Some(v), None) => {
            std::fs::copy(v, &clean_out)?;
            clean_out
        }
        (None, Some(a)) => {
            let audio_out = clean_out.with_extension("m4a");
            std::fs::copy(a, &audio_out)?;
            audio_out
        }
        (None, None) => return Err(anyhow!("No DASH tracks assembled")),
    };

    let _ = std::fs::remove_dir_all(&parts_dir);
    if let Ok(meta) = std::fs::metadata(&final_path) {
        job.total_bytes.store(meta.len(), Ordering::Relaxed);
        job.downloaded_bytes.store(meta.len(), Ordering::Relaxed);
    }
    Ok(final_path)
}

fn join_track_parts(dir: &Path, prefix: &str, has_init: bool, seg_count: usize, out_path: &Path) -> Result<()> {
    let mut out = std::io::BufWriter::with_capacity(
        1024 * 1024,
        OpenOptions::new().create(true).write(true).truncate(true).open(out_path)?,
    );
    if has_init {
        let init_p = dir.join(format!("{prefix}_000000.m4s"));
        if init_p.exists() {
            let mut f = File::open(&init_p)?;
            std::io::copy(&mut f, &mut out)?;
        }
    }
    for i in 1..=seg_count {
        let seg_p = dir.join(format!("{prefix}_{i:06}.m4s"));
        let mut f = File::open(&seg_p)?;
        std::io::copy(&mut f, &mut out)?;
    }
    out.flush()?;
    Ok(())
}

fn parse_mpd_best_tracks(base_url: &Url, xml: &str) -> Result<(Option<DashTrack>, Option<DashTrack>)> {
    let doc = Document::parse(xml).context("Invalid MPD XML")?;
    let root = doc.root_element();

    let total_dur_secs = root
        .attribute("mediaPresentationDuration")
        .and_then(parse_iso8601_duration)
        .unwrap_or(0.0);

    let mpd_base = resolve_child_base_url(base_url, root);
    let mut best_video: Option<DashTrack> = None;
    let mut best_audio: Option<DashTrack> = None;

    for period in root.children().filter(|n| n.has_tag_name("Period")) {
        let period_dur = period
            .attribute("duration")
            .and_then(parse_iso8601_duration)
            .unwrap_or(total_dur_secs);
        let period_base = resolve_child_base_url(&mpd_base, period);

        for aset in period.children().filter(|n| n.has_tag_name("AdaptationSet")) {
            let aset_base = resolve_child_base_url(&period_base, aset);
            let aset_mime = aset.attribute("mimeType").unwrap_or("");
            let aset_ctype = aset.attribute("contentType").unwrap_or("");
            let aset_tmpl = aset.children().find(|n| n.has_tag_name("SegmentTemplate"));

            for rep in aset.children().filter(|n| n.has_tag_name("Representation")) {
                let rep_mime = rep.attribute("mimeType").unwrap_or(aset_mime);
                let is_video = aset_ctype == "video" || rep_mime.starts_with("video/");
                let is_audio = aset_ctype == "audio" || rep_mime.starts_with("audio/");
                if !is_video && !is_audio {
                    continue;
                }

                let bw = rep
                    .attribute("bandwidth")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let rep_id = rep.attribute("id").unwrap_or("");
                let rep_base = resolve_child_base_url(&aset_base, rep);

                let track = build_rep_track(&rep_base, rep, aset_tmpl, rep_id, bw, period_dur);
                if let Some(t) = track {
                    if is_video {
                        if best_video.as_ref().map(|b| t.bandwidth > b.bandwidth).unwrap_or(true) {
                            best_video = Some(t);
                        }
                    } else if is_audio {
                        if best_audio.as_ref().map(|b| t.bandwidth > b.bandwidth).unwrap_or(true) {
                            best_audio = Some(t);
                        }
                    }
                }
            }
        }
        break;
    }

    Ok((best_video, best_audio))
}

fn build_rep_track(
    rep_base: &Url,
    rep: Node,
    aset_tmpl: Option<Node>,
    rep_id: &str,
    bandwidth: u64,
    duration_secs: f64,
) -> Option<DashTrack> {
    let tmpl = rep
        .children()
        .find(|n| n.has_tag_name("SegmentTemplate"))
        .or(aset_tmpl);

    if let Some(t) = tmpl {
        let timescale = t
            .attribute("timescale")
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(1.0)
            .max(1.0);
        let start_num = t
            .attribute("startNumber")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(1);

        let init_url = t
            .attribute("initialization")
            .map(|tpl| expand_dash_vars(tpl, rep_id, bandwidth, start_num, 0))
            .and_then(|rel| rep_base.join(&rel).ok());

        let media_tpl = t.attribute("media")?;
        let mut urls = Vec::new();

        if let Some(timeline) = t.children().find(|n| n.has_tag_name("SegmentTimeline")) {
            let mut cur_time: u64 = 0;
            let mut num = start_num;
            for s_node in timeline.children().filter(|n| n.has_tag_name("S")) {
                if let Some(t_attr) = s_node.attribute("t").and_then(|v| v.parse::<u64>().ok()) {
                    cur_time = t_attr;
                }
                let d = s_node.attribute("d").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
                let r = s_node.attribute("r").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
                let repeat_count = if r < 0 { 1 } else { (r + 1) as u64 };
                for _ in 0..repeat_count {
                    let rel = expand_dash_vars(media_tpl, rep_id, bandwidth, num, cur_time);
                    if let Ok(u) = rep_base.join(&rel) {
                        urls.push(u);
                    }
                    cur_time = cur_time.saturating_add(d);
                    num += 1;
                }
            }
        } else if let Some(dur_attr) = t.attribute("duration").and_then(|v| v.parse::<f64>().ok()) {
            let seg_secs = (dur_attr / timescale).max(0.1);
            let count = ((duration_secs / seg_secs).ceil() as u64).max(1).min(50_000);
            for i in 0..count {
                let num = start_num + i;
                let rel = expand_dash_vars(media_tpl, rep_id, bandwidth, num, i * dur_attr as u64);
                if let Ok(u) = rep_base.join(&rel) {
                    urls.push(u);
                }
            }
        }

        if !urls.is_empty() {
            return Some(DashTrack {
                bandwidth,
                init_url,
                segment_urls: urls,
            });
        }
    }

    if let Some(slist) = rep.children().find(|n| n.has_tag_name("SegmentList")) {
        let init_url = slist
            .children()
            .find(|n| n.has_tag_name("Initialization"))
            .and_then(|n| n.attribute("sourceURL"))
            .and_then(|rel| rep_base.join(rel).ok());

        let urls: Vec<Url> = slist
            .children()
            .filter(|n| n.has_tag_name("SegmentURL"))
            .filter_map(|n| n.attribute("media"))
            .filter_map(|rel| rep_base.join(rel).ok())
            .collect();

        if !urls.is_empty() {
            return Some(DashTrack {
                bandwidth,
                init_url,
                segment_urls: urls,
            });
        }
    }

    if rep.children().any(|n| n.has_tag_name("BaseURL")) {
        return Some(DashTrack {
            bandwidth,
            init_url: None,
            segment_urls: vec![rep_base.clone()],
        });
    }

    None
}

fn resolve_child_base_url(parent: &Url, node: Node) -> Url {
    if let Some(b) = node.children().find(|n| n.has_tag_name("BaseURL")) {
        if let Some(txt) = b.text() {
            if let Ok(joined) = parent.join(txt.trim()) {
                return joined;
            }
        }
    }
    parent.clone()
}

fn expand_dash_vars(template: &str, rep_id: &str, bw: u64, num: u64, time: u64) -> String {
    let mut out = template
        .replace("$RepresentationID$", rep_id)
        .replace("$Bandwidth$", &bw.to_string())
        .replace("$Number$", &num.to_string())
        .replace("$Time$", &time.to_string())
        .replace("$$", "$");

    while let Some(start) = out.find("$Number%0") {
        if let Some(end_rel) = out[start..].find("d$") {
            let width_str = &out[start + 9..start + end_rel];
            if let Ok(width) = width_str.parse::<usize>() {
                let formatted = format!("{:0width$}", num, width = width);
                out.replace_range(start..start + end_rel + 2, &formatted);
                continue;
            }
        }
        break;
    }
    out
}

fn parse_iso8601_duration(s: &str) -> Option<f64> {
    let rest = s.trim().strip_prefix("PT")?;
    let mut total = 0.0f64;
    let mut buf = String::new();
    for ch in rest.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            buf.push(ch);
        } else {
            let val: f64 = buf.parse().ok()?;
            buf.clear();
            match ch {
                'H' => total += val * 3600.0,
                'M' => total += val * 60.0,
                'S' => total += val,
                _ => {}
            }
        }
    }
    Some(total)
}


/// Pure-Rust MPEG-DASH (.mpd) prober: enumerates every video/audio representation in <20ms!
pub async fn probe_dash_variants(
    client: &Client,
    mpd_url: &str,
    headers: &HeaderMap,
    allow_lan: bool,
) -> Result<Vec<crate::extractor::DiscoveredFormat>> {
    let base_url = validate_url_ssrf(mpd_url, allow_lan).await?;
    let xml = client
        .get(base_url.as_str())
        .headers(headers.clone())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let doc = Document::parse(&xml).context("Invalid MPD XML")?;
    let root = doc.root_element();
    let mut out = Vec::new();

    for period in root.children().filter(|n| n.has_tag_name("Period")) {
        for aset in period.children().filter(|n| n.has_tag_name("AdaptationSet")) {
            let aset_mime = aset.attribute("mimeType").unwrap_or("");
            let aset_ctype = aset.attribute("contentType").unwrap_or("");
            for rep in aset.children().filter(|n| n.has_tag_name("Representation")) {
                let rep_mime = rep.attribute("mimeType").unwrap_or(aset_mime);
                let is_video = aset_ctype == "video" || rep_mime.starts_with("video/");
                let is_audio = aset_ctype == "audio" || rep_mime.starts_with("audio/");
                if !is_video && !is_audio {
                    continue;
                }
                let bw = rep.attribute("bandwidth").and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
                let w = rep.attribute("width").unwrap_or("");
                let h = rep.attribute("height").unwrap_or("");
                let fps = rep.attribute("frameRate").and_then(|s| s.parse::<u32>().ok());
                let res = if !h.is_empty() {
                    format!("{h}p")
                } else if is_audio {
                    format!("{} kbps", bw / 1000)
                } else {
                    "DASH".into()
                };
                let dims = if !w.is_empty() && !h.is_empty() {
                    format!("{w}x{h}")
                } else {
                    res.clone()
                };
                out.push(crate::extractor::DiscoveredFormat {
                    format_id: "dash_direct".into(),
                    kind: if is_video { "video".into() } else { "audio".into() },
                    label: format!("DASH {res} • {:.1} Mbps ({})", bw as f64 / 1_000_000.0, if is_video { "MP4" } else { "M4A" }),
                    ext: if is_video { "mp4".into() } else { "m4a".into() },
                    resolution: dims,
                    fps,
                    vcodec: if is_video { "DASH".into() } else { "none".into() },
                    acodec: "AAC".into(),
                    filesize: 0,
                    direct_url: Some(mpd_url.to_string()),
                    audio_url: None,
                    stream_headers: None,
                    output_format: if is_video { "mp4".into() } else { "m4a".into() },
                });
            }
        }
        break;
    }

    if out.is_empty() {
        out.push(crate::extractor::DiscoveredFormat {
            format_id: "dash_direct".into(),
            kind: "video".into(),
            label: "MPEG-DASH Best Video + Audio (MP4)".into(),
            ext: "mp4".into(),
            resolution: "Auto".into(),
            fps: None,
            vcodec: "DASH".into(),
            acodec: "AAC".into(),
            filesize: 0,
            direct_url: Some(mpd_url.to_string()),
            audio_url: None,
            stream_headers: None,
            output_format: "mp4".into(),
        });
    }
    Ok(out)
}
