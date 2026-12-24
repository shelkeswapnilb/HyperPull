use crate::security::{safe_destination_path, strip_verbatim_prefix};
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, BufReader};

/// Discovers any helper binary (ffmpeg.exe / yt-dlp.exe) in exe dir, PATH, WinGet, Scoop, or C:\.
pub fn find_tool(exe_name: &str) -> Option<PathBuf> {
    // 1. Sibling to hyperpull-core.exe (Runtime\ or dist\) + Single-EXE Launcher Dir + App Dir
    if let Ok(self_exe) = std::env::current_exe() {
        if let Some(dir) = self_exe.parent() {
            let local = dir.join(exe_name);
            if local.is_file() {
                return Some(local);
            }
        }
    }
    if let Ok(launcher_dir) = std::env::var("HYPERPULL_LAUNCHER_DIR") {
        let cand = PathBuf::from(launcher_dir.trim()).join(exe_name);
        if cand.is_file() {
            return Some(cand);
        }
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let app_cand = PathBuf::from(&local_app).join(r"HyperPull\App").join(exe_name);
        if app_cand.is_file() {
            return Some(app_cand);
        }
    }

    // 2. Current process PATH
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    // 3. Windows WinGet / Scoop / standard folders
    #[cfg(target_os = "windows")]
    {
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            let base = PathBuf::from(&local_app);
            let winget_link = base.join(r"Microsoft\WinGet\Links").join(exe_name);
            if winget_link.is_file() {
                return Some(winget_link);
            }

            let pkg_root = base.join(r"Microsoft\WinGet\Packages");
            let keyword = exe_name.trim_end_matches(".exe").to_ascii_lowercase();
            if let Ok(entries) = std::fs::read_dir(&pkg_root) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                    if name.contains(&keyword) {
                        if let Some(found) = find_file_recursive(&entry.path(), exe_name, 4) {
                            return Some(found);
                        }
                    }
                }
            }
        }

        if let Ok(profile) = std::env::var("USERPROFILE") {
            let scoop = PathBuf::from(profile).join(r"scoop\shims").join(exe_name);
            if scoop.is_file() {
                return Some(scoop);
            }
        }

        for dir in [
            r"C:\ffmpeg\bin",
            r"C:\Program Files\ffmpeg\bin",
            r"C:\ProgramData\chocolatey\bin",
        ] {
            let path = PathBuf::from(dir).join(exe_name);
            if path.is_file() {
                return Some(path);
            }
        }
    }

    None
}

pub fn find_ffmpeg() -> Option<PathBuf> {
    find_tool(if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" })
}

pub fn find_ytdlp() -> Option<PathBuf> {
    find_tool(if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" })
}

#[cfg(target_os = "windows")]
fn find_file_recursive(dir: &Path, target_lower: &str, max_depth: usize) -> Option<PathBuf> {
    if max_depth == 0 {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case(target_lower) {
                    return Some(path);
                }
            }
        } else if path.is_dir() {
            if let Some(found) = find_file_recursive(&path, target_lower, max_depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

pub fn new_hidden_cmd(exe: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(exe);
    #[cfg(target_os = "windows")]
    cmd.creation_flags(0x08000000);
    cmd
}

/// Converts a TS/M2TS video file into a compact, high-quality MP4 (GPU NVENC -> CPU x264 -> Lossless copy).
pub async fn convert_ts_to_mp4(
    input_ts: &Path,
    output_mp4: &Path,
    compress_compact: bool,
) -> Result<PathBuf> {
    let ffmpeg = find_ffmpeg().ok_or_else(|| anyhow!("ffmpeg.exe not found"))?;
    let clean_in = strip_verbatim_prefix(input_ts);
    let clean_out = strip_verbatim_prefix(output_mp4);
    let tmp_out = clean_out.with_extension("converting.mp4");

    if compress_compact {
        // 1. Hardware GPU NVENC (fast, low CPU, near-lossless CQ 24)
        let nvenc_ok = new_hidden_cmd(&ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-hwaccel", "auto", "-i"])
            .arg(&clean_in)
            .args([
                "-c:v", "h264_nvenc",
                "-preset", "p5",
                "-rc", "vbr",
                "-cq", "24",
                "-b:v", "0",
                "-pix_fmt", "yuv420p",
                "-c:a", "aac",
                "-b:a", "128k",
                "-movflags", "+faststart",
            ])
            .arg(&tmp_out)
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);

        if nvenc_ok && is_non_empty(&tmp_out) {
            finalize_swap(&tmp_out, &clean_out)?;
            return Ok(clean_out);
        }
        let _ = std::fs::remove_file(&tmp_out);

        // 2. CPU libx264 CRF 23 fallback
        let x264_ok = new_hidden_cmd(&ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&clean_in)
            .args([
                "-c:v", "libx264",
                "-preset", "fast",
                "-crf", "23",
                "-pix_fmt", "yuv420p",
                "-c:a", "aac",
                "-b:a", "128k",
                "-movflags", "+faststart",
            ])
            .arg(&tmp_out)
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);

        if x264_ok && is_non_empty(&tmp_out) {
            finalize_swap(&tmp_out, &clean_out)?;
            return Ok(clean_out);
        }
        let _ = std::fs::remove_file(&tmp_out);
    }

    // 3. Lossless remux
    for args in [
        &["-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart"][..],
        &["-c", "copy", "-movflags", "+faststart"][..],
    ] {
        let ok = new_hidden_cmd(&ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(&clean_in)
            .args(args)
            .arg(&tmp_out)
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);

        if ok && is_non_empty(&tmp_out) {
            finalize_swap(&tmp_out, &clean_out)?;
            return Ok(clean_out);
        }
        let _ = std::fs::remove_file(&tmp_out);
    }

    Err(anyhow!("FFmpeg conversion failed for {}", clean_in.display()))
}

pub async fn mux_dash_streams(video: &Path, audio: &Path, output_path: &Path) -> Result<PathBuf> {
    let ffmpeg = find_ffmpeg().ok_or_else(|| anyhow!("ffmpeg.exe not found"))?;
    let clean_out = strip_verbatim_prefix(output_path);
    let ext = clean_out
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| "mp4".into());
    let is_mp4 = ext == "mp4" || ext == "m4v" || ext == "mov";
    let tmp_out = clean_out.with_extension(format!("muxing.{ext}"));

    let mut cmd = new_hidden_cmd(&ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(strip_verbatim_prefix(video))
        .arg("-i")
        .arg(strip_verbatim_prefix(audio))
        .args(["-c", "copy"]);
    if is_mp4 {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(&tmp_out);

    let ok = cmd.status().await.map(|s| s.success()).unwrap_or(false);
    if ok && is_non_empty(&tmp_out) {
        finalize_swap(&tmp_out, &clean_out)?;
        return Ok(clean_out);
    }
    let _ = std::fs::remove_file(&tmp_out);

    if is_mp4 {
        let mkv_out = clean_out.with_extension("mkv");
        let tmp_mkv = clean_out.with_extension("muxing.mkv");
        let ok_mkv = new_hidden_cmd(&ffmpeg)
            .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
            .arg(strip_verbatim_prefix(video))
            .arg("-i")
            .arg(strip_verbatim_prefix(audio))
            .args(["-c", "copy"])
            .arg(&tmp_mkv)
            .status()
            .await
            .map(|s| s.success())
            .unwrap_or(false);
        if ok_mkv && is_non_empty(&tmp_mkv) {
            finalize_swap(&tmp_mkv, &mkv_out)?;
            return Ok(mkv_out);
        }
        let _ = std::fs::remove_file(&tmp_mkv);
    }
    Err(anyhow!("FFmpeg mux failed"))
}

fn is_non_empty(path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() > 1024).unwrap_or(false)
}

fn finalize_swap(tmp: &Path, final_path: &Path) -> Result<()> {
    if final_path.exists() {
        let _ = std::fs::remove_file(final_path);
    }
    std::fs::rename(tmp, final_path)?;
    Ok(())
}

pub fn find_js_runtime() -> Option<PathBuf> {
    find_tool(if cfg!(windows) { "deno.exe" } else { "deno" })
        .or_else(|| find_tool(if cfg!(windows) { "node.exe" } else { "node" }))
}


/// Converts a downloaded audio stream locally into the requested format (mp3/flac/wav/m4a/opus/ogg).
pub async fn convert_audio_file(input: &Path, output: &Path, target_ext: &str) -> Result<PathBuf> {
    let ffmpeg = find_ffmpeg().ok_or_else(|| anyhow!("ffmpeg.exe not found"))?;
    let clean_in = strip_verbatim_prefix(input);
    let clean_out = strip_verbatim_prefix(output);
    let tmp_out = clean_out.with_extension(format!("conv.{target_ext}"));

    let codec_args: &[&str] = match target_ext {
        "mp3" => &["-vn", "-c:a", "libmp3lame", "-q:a", "0"],
        "flac" => &["-vn", "-c:a", "flac"],
        "wav" => &["-vn", "-c:a", "pcm_s16le"],
        "m4a" | "aac" => &["-vn", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
        "opus" | "ogg" => &["-vn", "-c:a", "libopus", "-b:a", "160k"],
        _ => &["-vn", "-c:a", "copy"],
    };

    let ok = new_hidden_cmd(&ffmpeg)
        .args(["-y", "-hide_banner", "-loglevel", "error", "-i"])
        .arg(&clean_in)
        .args(codec_args)
        .arg(&tmp_out)
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false);

    if ok && is_non_empty(&tmp_out) {
        finalize_swap(&tmp_out, &clean_out)?;
        return Ok(clean_out);
    }
    let _ = std::fs::remove_file(&tmp_out);
    Err(anyhow!("FFmpeg audio conversion failed"))
}


#[derive(Debug, Clone, Copy, Serialize)]
pub struct NvencCaps {
    pub hevc_nvenc: bool,
    pub h264_nvenc: bool,
}

static NVENC_CAPS_CACHE: OnceLock<NvencCaps> = OnceLock::new();

/// Probes FFmpeg encoders once to detect NVIDIA GPU NVENC (HEVC + H.264) hardware availability.
pub fn detect_nvenc_caps() -> NvencCaps {
    *NVENC_CAPS_CACHE.get_or_init(|| {
        let Some(ffmpeg) = find_ffmpeg() else {
            return NvencCaps {
                hevc_nvenc: false,
                h264_nvenc: false,
            };
        };
        let mut cmd = std::process::Command::new(ffmpeg);
        cmd.args(["-hide_banner", "-encoders"]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        match cmd.output() {
            Ok(out) => {
                let txt = String::from_utf8_lossy(&out.stdout);
                NvencCaps {
                    hevc_nvenc: txt.contains("hevc_nvenc"),
                    h264_nvenc: txt.contains("h264_nvenc"),
                }
            }
            Err(_) => NvencCaps {
                hevc_nvenc: false,
                h264_nvenc: false,
            },
        }
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct LocalMediaFile {
    pub path: String,
    pub name: String,
    pub ext: String,
    pub size_bytes: u64,
    pub folder: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConvertJobSnapshot {
    pub id: String,
    pub input_path: String,
    pub output_path: String,
    pub input_name: String,
    pub preset: String,
    pub target_format: String,
    pub encoder: String,
    pub status: String,
    pub detail: String,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub saved_pct: f64,
    pub progress_pct: f64,
    pub speed_x: String,
    pub eta_secs: u64,
    pub duration_secs: f64,
    pub elapsed_secs: f64,
    pub created_at: u64,
}

#[derive(Debug, Clone)]
pub struct ConvertProgress {
    pub progress_pct: f64,
    pub speed_x: String,
    pub eta_secs: u64,
    pub out_time_secs: f64,
    pub duration_secs: f64,
    pub encoder_label: String,
}

const LOCAL_MEDIA_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "ts", "m2ts", "mts", "flv", "wmv", "m4v", "ogv", "3gp",
    "mpg", "mpeg", "vob", "asf", "rmvb", "gif",
    "mp3", "flac", "wav", "m4a", "aac", "opus", "ogg", "wma", "aiff", "alac",
];

pub fn is_convertible_media_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| LOCAL_MEDIA_EXTS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Scans a local folder recursively (depth <= 3, max 200 files) for convertible media files.
pub fn scan_local_media_files(root: &Path) -> Vec<LocalMediaFile> {
    let mut found: Vec<(std::time::SystemTime, LocalMediaFile)> = Vec::new();
    let clean_root = strip_verbatim_prefix(root);
    collect_media_recursive(&clean_root, 3, &mut found);
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(200).map(|(_, f)| f).collect()
}

fn collect_media_recursive(
    dir: &Path,
    depth: usize,
    out: &mut Vec<(std::time::SystemTime, LocalMediaFile)>,
) {
    if depth == 0 || out.len() >= 400 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let dname = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !dname.ends_with("_parts") && !dname.starts_with('.') {
                collect_media_recursive(&p, depth - 1, out);
            }
        } else if p.is_file() && is_convertible_media_file(&p) {
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("media")
                .to_string();
            if is_internal_temp_media(&name) {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if meta.len() < 1024 {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let folder = p
                    .parent()
                    .and_then(|d| d.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_string();
                let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                out.push((
                    mtime,
                    LocalMediaFile {
                        path: strip_verbatim_prefix(&p).to_string_lossy().to_string(),
                        name,
                        ext,
                        size_bytes: meta.len(),
                        folder,
                    },
                ));
            }
        }
    }
}

/// Returns true for internal HyperPull temporary fragments that must never appear in Media Converter.
pub fn is_internal_temp_media(filename: &str) -> bool {
    let low = filename.to_ascii_lowercase();
    low.contains(".v_part.")
        || low.contains(".a_part.")
        || low.contains(".raw_audio.")
        || crate::storage::is_ytdlp_or_conv_temp_name(&low)
}

/// Returns true when a compression preset produced an output at least as large as the source file.
pub fn should_discard_bloated_encode(
    preset: &str,
    keep_smaller_original: bool,
    src_bytes: u64,
    out_bytes: u64,
) -> bool {
    keep_smaller_original
        && src_bytes > 0
        && out_bytes >= src_bytes
        && matches!(preset, "hevc_compact" | "hevc_ultra" | "h264_compat")
}

#[derive(Debug, Clone)]
pub struct ConvertResult {
    pub output_path: PathBuf,
    pub encoder_used: String,
    pub elapsed_secs: f64,
    pub kept_smaller_original: bool,
    pub discarded_output_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub preset: String,
    pub target_format: Option<String>,
    pub video_codec: Option<String>,
    pub crf: Option<u8>,
    pub scale: Option<String>,
    pub delete_source: bool,
    pub keep_smaller_original: bool,
}

const ALLOWED_TARGET_FORMATS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "ts", "flv", "wmv", "m4v", "ogv", "3gp", "gif",
    "mp3", "flac", "wav", "m4a", "aac", "opus", "ogg",
];

pub fn normalize_target_format(preset: &str, requested: Option<&str>) -> Result<String> {
    if let Some(raw) = requested {
        let low = raw.trim().trim_start_matches('.').to_ascii_lowercase();
        if !low.is_empty() && low != "auto" {
            if ALLOWED_TARGET_FORMATS.contains(&low.as_str()) {
                return Ok(low);
            }
            return Err(anyhow!("Unsupported target format: '{low}'"));
        }
    }
    let fallback = match preset {
        "audio_mp3" => "mp3",
        "audio_flac" => "flac",
        "audio_wav" => "wav",
        "audio_m4a" => "m4a",
        "audio_opus" => "opus",
        "webm_vp9" => "webm",
        "mkv_hevc" => "mkv",
        "mov_compat" => "mov",
        "avi_compat" => "avi",
        "gif_anim" => "gif",
        _ => "mp4",
    };
    Ok(fallback.to_string())
}

pub fn scale_filter_arg(scale: Option<&str>) -> Option<String> {
    match scale.unwrap_or("original").trim().to_ascii_lowercase().as_str() {
        "2160p" => Some("scale=-2:2160".into()),
        "1440p" => Some("scale=-2:1440".into()),
        "1080p" => Some("scale=-2:1080".into()),
        "720p" => Some("scale=-2:720".into()),
        "480p" => Some("scale=-2:480".into()),
        _ => None,
    }
}

pub fn build_universal_ffmpeg_attempts(
    preset: &str,
    out_ext: &str,
    video_codec: &str,
    crf: u8,
    scale_vf: Option<&str>,
) -> Vec<(String, Vec<String>)> {
    let cq = crf.clamp(14, 36);
    let cq_s = cq.to_string();
    let vcodec = video_codec.trim().to_ascii_lowercase();

    match out_ext {
        "mp3" => return vec![("libmp3lame (320k)".into(), vec!["-vn".into(), "-c:a".into(), "libmp3lame".into(), "-q:a".into(), "0".into()])],
        "flac" => return vec![("FLAC (Lossless)".into(), vec!["-vn".into(), "-c:a".into(), "flac".into()])],
        "wav" => return vec![("PCM WAV (Lossless)".into(), vec!["-vn".into(), "-c:a".into(), "pcm_s16le".into()])],
        "m4a" | "aac" => return vec![("AAC (256k)".into(), vec!["-vn".into(), "-c:a".into(), "aac".into(), "-b:a".into(), "256k".into()])],
        "opus" => return vec![("libopus (192k)".into(), vec!["-vn".into(), "-c:a".into(), "libopus".into(), "-b:a".into(), "192k".into()])],
        "ogg" => return vec![("libvorbis (VBR)".into(), vec!["-vn".into(), "-c:a".into(), "libvorbis".into(), "-q:a".into(), "6".into()])],
        "gif" => {
            let vf = match scale_vf {
                Some(sc) => format!("fps=15,{sc}:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"),
                None => "fps=15,scale='min(720,iw)':-2:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse".into(),
            };
            return vec![("Animated GIF (Palette)".into(), vec!["-an".into(), "-vf".into(), vf])];
        }
        _ => {}
    }

    let add_vf = |args: &mut Vec<String>| {
        if let Some(vf) = scale_vf {
            args.push("-vf".into());
            args.push(vf.to_string());
        }
    };

    if vcodec == "copy" || preset == "remux_mp4" {
        let mut a1: Vec<String> = vec!["-c".into(), "copy".into()];
        if matches!(out_ext, "mp4" | "mov" | "m4v") {
            a1.extend(["-bsf:a".into(), "aac_adtstoasc".into(), "-movflags".into(), "+faststart".into()]);
        }
        let mut a2: Vec<String> = vec!["-c".into(), "copy".into()];
        if matches!(out_ext, "mp4" | "mov" | "m4v") {
            a2.extend(["-movflags".into(), "+faststart".into()]);
        }
        return vec![
            ("Stream Copy (Lossless)".into(), a1),
            ("Stream Copy (Lossless)".into(), a2),
        ];
    }

    let effective_codec = if vcodec.is_empty() || vcodec == "auto" {
        match out_ext {
            "webm" => "vp9",
            "ogv" => "theora",
            "wmv" => "wmv2",
            "flv" => "h264",
            "avi" => "mpeg4",
            "3gp" => "h264",
            _ => match preset {
                "h264_compat" => "h264",
                "av1_compact" => "av1",
                "vp9_webm" => "vp9",
                _ => "hevc",
            },
        }
    } else {
        vcodec.as_str()
    };

    let audio_args: Vec<String> = match out_ext {
        "webm" => vec!["-c:a".into(), "libopus".into(), "-b:a".into(), "128k".into()],
        "ogv" => vec!["-c:a".into(), "libvorbis".into(), "-q:a".into(), "5".into()],
        "wmv" => vec!["-c:a".into(), "wmav2".into(), "-b:a".into(), "128k".into()],
        "avi" => vec!["-c:a".into(), "libmp3lame".into(), "-b:a".into(), "192k".into()],
        "3gp" => vec!["-c:a".into(), "aac".into(), "-ar".into(), "44100".into(), "-ac".into(), "2".into(), "-b:a".into(), "96k".into()],
        _ => vec!["-c:a".into(), "aac".into(), "-b:a".into(), "128k".into()],
    };
    let faststart = matches!(out_ext, "mp4" | "mov" | "m4v" | "3gp");
    let ts_mux = out_ext == "ts";

    let mut attempts: Vec<(String, Vec<String>)> = Vec::new();
    match effective_codec {
        "hevc" => {
            let mut gpu = vec![
                "-hwaccel".into(), "auto".into(), "-c:v".into(), "hevc_nvenc".into(),
                "-preset".into(), "p5".into(), "-rc".into(), "vbr".into(), "-cq".into(), cq_s.clone(),
                "-b:v".into(), "0".into(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            if matches!(out_ext, "mp4" | "mov" | "m4v") { gpu.extend(["-tag:v".into(), "hvc1".into()]); }
            add_vf(&mut gpu);
            gpu.extend(audio_args.clone());
            if faststart { gpu.extend(["-movflags".into(), "+faststart".into()]); }
            if ts_mux { gpu.extend(["-f".into(), "mpegts".into()]); }
            attempts.push(("hevc_nvenc (GPU)".into(), gpu));

            let mut cpu = vec![
                "-c:v".into(), "libx265".into(), "-preset".into(), "medium".into(),
                "-crf".into(), cq_s.clone(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            if matches!(out_ext, "mp4" | "mov" | "m4v") { cpu.extend(["-tag:v".into(), "hvc1".into()]); }
            add_vf(&mut cpu);
            cpu.extend(audio_args.clone());
            if faststart { cpu.extend(["-movflags".into(), "+faststart".into()]); }
            if ts_mux { cpu.extend(["-f".into(), "mpegts".into()]); }
            attempts.push(("libx265 (CPU)".into(), cpu));
        }
        "av1" => {
            let mut gpu = vec![
                "-hwaccel".into(), "auto".into(), "-c:v".into(), "av1_nvenc".into(),
                "-preset".into(), "p5".into(), "-rc".into(), "vbr".into(), "-cq".into(), cq_s.clone(),
                "-b:v".into(), "0".into(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut gpu);
            gpu.extend(audio_args.clone());
            if faststart { gpu.extend(["-movflags".into(), "+faststart".into()]); }
            attempts.push(("av1_nvenc (GPU)".into(), gpu));

            let mut svt = vec![
                "-c:v".into(), "libsvtav1".into(), "-preset".into(), "6".into(),
                "-crf".into(), cq_s.clone(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut svt);
            svt.extend(audio_args.clone());
            if faststart { svt.extend(["-movflags".into(), "+faststart".into()]); }
            attempts.push(("libsvtav1 (CPU)".into(), svt));
        }
        "vp9" => {
            let mut vp9 = vec![
                "-c:v".into(), "libvpx-vp9".into(), "-crf".into(), cq_s.clone(),
                "-b:v".into(), "0".into(), "-row-mt".into(), "1".into(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut vp9);
            vp9.extend(audio_args.clone());
            attempts.push(("libvpx-vp9".into(), vp9));
        }
        "mpeg4" => {
            let qv = ((cq.saturating_sub(14)) / 2 + 2).clamp(2, 12).to_string();
            let mut mp4v = vec![
                "-c:v".into(), "mpeg4".into(), "-q:v".into(), qv, "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut mp4v);
            mp4v.extend(audio_args.clone());
            attempts.push(("mpeg4 (AVI/Universal)".into(), mp4v));
        }
        "wmv2" => {
            let mut wmv = vec!["-c:v".into(), "wmv2".into(), "-b:v".into(), "3500k".into()];
            add_vf(&mut wmv);
            wmv.extend(audio_args.clone());
            attempts.push(("WMV2".into(), wmv));
        }
        "theora" => {
            let mut th = vec!["-c:v".into(), "libtheora".into(), "-q:v".into(), "7".into()];
            add_vf(&mut th);
            th.extend(audio_args.clone());
            attempts.push(("Theora (OGV)".into(), th));
        }
        _ => {
            let mut gpu = vec![
                "-hwaccel".into(), "auto".into(), "-c:v".into(), "h264_nvenc".into(),
                "-preset".into(), "p5".into(), "-rc".into(), "vbr".into(), "-cq".into(), cq_s.clone(),
                "-b:v".into(), "0".into(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut gpu);
            gpu.extend(audio_args.clone());
            if faststart { gpu.extend(["-movflags".into(), "+faststart".into()]); }
            if ts_mux { gpu.extend(["-f".into(), "mpegts".into()]); }
            attempts.push(("h264_nvenc (GPU)".into(), gpu));

            let mut cpu = vec![
                "-c:v".into(), "libx264".into(), "-preset".into(), "fast".into(),
                "-crf".into(), cq_s.clone(), "-pix_fmt".into(), "yuv420p".into(),
            ];
            add_vf(&mut cpu);
            cpu.extend(audio_args.clone());
            if faststart { cpu.extend(["-movflags".into(), "+faststart".into()]); }
            if ts_mux { cpu.extend(["-f".into(), "mpegts".into()]); }
            attempts.push(("libx264 (CPU)".into(), cpu));
        }
    }
    attempts
}

pub fn find_ffprobe() -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    if let Some(ff) = find_ffmpeg() {
        if let Some(dir) = ff.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    find_tool(exe_name)
}

/// Parses `HH:MM:SS.xx` into seconds.
pub fn parse_hms_seconds(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("N/A") {
        return None;
    }
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() == 3 {
        let h: f64 = parts[0].trim().parse().ok()?;
        let m: f64 = parts[1].trim().parse().ok()?;
        let sec: f64 = parts[2].trim().parse().ok()?;
        if h >= 0.0 && m >= 0.0 && sec >= 0.0 {
            return Some(h * 3600.0 + m * 60.0 + sec);
        }
    }
    s.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0)
}

/// Parses FFmpeg `-progress pipe:1` time fields (`out_time_us`, `out_time_ms`, or `out_time`).
pub fn parse_ffmpeg_progress_time_secs(key: &str, val: &str) -> Option<f64> {
    let v = val.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("N/A") {
        return None;
    }
    match key {
        "out_time_us" | "out_time_ms" => {
            let us: i64 = v.parse().ok()?;
            if us < 0 { None } else { Some(us as f64 / 1_000_000.0) }
        }
        "out_time" => parse_hms_seconds(v),
        _ => None,
    }
}

/// Extracts `Duration: HH:MM:SS.xx` from `ffmpeg -i` stderr when ffprobe is unavailable.
pub fn parse_ffmpeg_stderr_duration(stderr_text: &str) -> Option<f64> {
    for line in stderr_text.lines() {
        if let Some(idx) = line.find("Duration:") {
            let after = line[idx + 9..].trim();
            let token = after.split(',').next().unwrap_or("").trim();
            if let Some(secs) = parse_hms_seconds(token) {
                if secs > 0.0 {
                    return Some(secs);
                }
            }
        }
    }
    None
}

/// Computes ETA seconds from total duration, current encoded timestamp, speed multiplier, and wall clock.
pub fn estimate_convert_eta_secs(
    duration_secs: f64,
    out_time_secs: f64,
    speed_x: &str,
    elapsed_secs: f64,
) -> u64 {
    if duration_secs <= 0.0 || out_time_secs >= duration_secs {
        return 0;
    }
    let remaining = duration_secs - out_time_secs;
    let spd = speed_x
        .trim()
        .trim_end_matches('x')
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.02);
    if let Some(s) = spd {
        return (remaining / s).ceil().max(0.0) as u64;
    }
    if out_time_secs > 0.5 && elapsed_secs > 0.5 {
        let wall_rate = out_time_secs / elapsed_secs;
        if wall_rate > 0.02 {
            return (remaining / wall_rate).ceil().max(0.0) as u64;
        }
    }
    0
}

pub async fn probe_media_duration_secs(ffmpeg: &Path, input_path: &Path) -> f64 {
    if let Some(ffprobe) = find_ffprobe() {
        if let Ok(Ok(out)) = tokio::time::timeout(
            std::time::Duration::from_secs(6),
            new_hidden_cmd(&ffprobe)
                .args([
                    "-v", "error",
                    "-show_entries", "format=duration",
                    "-of", "default=noprint_wrappers=1:nokey=1",
                ])
                .arg(input_path)
                .output(),
        )
        .await
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                if let Some(d) = parse_hms_seconds(s.trim()) {
                    if d > 0.0 {
                        return d;
                    }
                }
            }
        }
    }
    if let Ok(Ok(out)) = tokio::time::timeout(
        std::time::Duration::from_secs(6),
        new_hidden_cmd(ffmpeg)
            .args(["-hide_banner", "-i"])
            .arg(input_path)
            .output(),
    )
    .await
    {
        let err_txt = String::from_utf8_lossy(&out.stderr);
        if let Some(d) = parse_ffmpeg_stderr_duration(&err_txt) {
            return d;
        }
    }
    0.0
}

/// Converts any local video or audio file between all supported formats using NVIDIA NVENC GPU or CPU FFmpeg,
/// streaming live percentage, speed (`4.2x`), and ETA telemetry via `-progress pipe:1`.
pub async fn convert_local_media<F>(
    input_path: &Path,
    opts: &ConvertOptions,
    mut on_progress: F,
) -> Result<ConvertResult>
where
    F: FnMut(ConvertProgress) + Send,
{
    let ffmpeg = find_ffmpeg().ok_or_else(|| anyhow!("ffmpeg.exe not found"))?;
    let clean_in = strip_verbatim_prefix(input_path);
    if !clean_in.is_file() {
        return Err(anyhow!("Source file does not exist: {}", clean_in.display()));
    }
    let parent_dir = clean_in
        .parent()
        .ok_or_else(|| anyhow!("Cannot resolve parent folder"))?;
    let stem = clean_in
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("converted");
    let src_ext = clean_in
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let out_ext = normalize_target_format(&opts.preset, opts.target_format.as_deref())?;
    let vcodec = opts.video_codec.as_deref().unwrap_or("auto");
    let default_crf = match opts.preset.as_str() {
        "hevc_ultra" => 30,
        "h264_compat" => 23,
        _ => 24,
    };
    let crf = opts.crf.unwrap_or(default_crf).clamp(14, 36);
    let scale_vf = scale_filter_arg(opts.scale.as_deref());

    let suffix = if src_ext != out_ext {
        ""
    } else if vcodec == "copy" || opts.preset == "remux_mp4" {
        "_remux"
    } else if opts.preset == "hevc_ultra" {
        "_hevc_ultra"
    } else if vcodec == "h264" || opts.preset == "h264_compat" {
        "_h264"
    } else if vcodec == "av1" {
        "_av1"
    } else if vcodec == "vp9" {
        "_vp9"
    } else {
        "_converted"
    };

    let target_name = format!("{stem}{suffix}.{out_ext}");
    let final_out = safe_destination_path(parent_dir, &target_name, true)?;
    let tmp_out = final_out.with_extension(format!("hpconv.{out_ext}"));
    let started = Instant::now();

    let attempts = build_universal_ffmpeg_attempts(
        &opts.preset,
        &out_ext,
        vcodec,
        crf,
        scale_vf.as_deref(),
    );

    let is_same_container_reencode = src_ext == out_ext && vcodec != "copy" && opts.preset != "remux_mp4";
    let duration_secs = probe_media_duration_secs(&ffmpeg, &clean_in).await;

    for (enc_label, args) in attempts {
        let mut cmd = new_hidden_cmd(&ffmpeg);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-nostats", "-progress", "pipe:1"]);
        if args.first().map(|s| s.as_str()) == Some("-hwaccel") {
            cmd.args(["-hwaccel", "auto", "-i"])
                .arg(&clean_in)
                .args(&args[2..]);
        } else {
            cmd.arg("-i").arg(&clean_in).args(&args);
        }
        cmd.arg(&tmp_out);

        on_progress(ConvertProgress {
            progress_pct: 0.0,
            speed_x: String::new(),
            eta_secs: 0,
            out_time_secs: 0.0,
            duration_secs,
            encoder_label: enc_label.clone(),
        });

        let attempt_started = Instant::now();
        let Ok(mut child) = cmd.spawn() else {
            continue;
        };

        if let Some(stdout) = child.stdout.take() {
            let mut lines = BufReader::new(stdout).lines();
            let mut cur_out_secs = 0.0f64;
            let mut cur_speed = String::new();
            let mut last_emit = Instant::now()
                .checked_sub(std::time::Duration::from_secs(1))
                .unwrap_or_else(Instant::now);

            while let Ok(Some(line)) = lines.next_line().await {
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim();
                    let val = v.trim();
                    if let Some(secs) = parse_ffmpeg_progress_time_secs(key, val) {
                        if secs >= cur_out_secs {
                            cur_out_secs = secs;
                        }
                    } else if key == "speed" && !val.is_empty() && !val.eq_ignore_ascii_case("N/A") {
                        cur_speed = val.to_string();
                    } else if key == "progress" {
                        let is_end = val == "end";
                        if is_end || last_emit.elapsed() >= std::time::Duration::from_millis(250) {
                            let pct = if is_end {
                                100.0
                            } else if duration_secs > 0.0 {
                                ((cur_out_secs / duration_secs) * 100.0).clamp(0.0, 99.9)
                            } else {
                                0.0
                            };
                            let eta = if is_end {
                                0
                            } else {
                                estimate_convert_eta_secs(
                                    duration_secs,
                                    cur_out_secs,
                                    &cur_speed,
                                    attempt_started.elapsed().as_secs_f64(),
                                )
                            };
                            on_progress(ConvertProgress {
                                progress_pct: pct,
                                speed_x: cur_speed.clone(),
                                eta_secs: eta,
                                out_time_secs: cur_out_secs,
                                duration_secs,
                                encoder_label: enc_label.clone(),
                            });
                            last_emit = Instant::now();
                        }
                    }
                }
            }
        }

        let ok = child.wait().await.map(|s| s.success()).unwrap_or(false);
        if ok && is_non_empty(&tmp_out) {
            let src_len = std::fs::metadata(&clean_in).map(|m| m.len()).unwrap_or(0);
            let out_len = std::fs::metadata(&tmp_out).map(|m| m.len()).unwrap_or(0);
            if is_same_container_reencode
                && should_discard_bloated_encode(&opts.preset, opts.keep_smaller_original, src_len, out_len)
            {
                let _ = std::fs::remove_file(&tmp_out);
                return Ok(ConvertResult {
                    output_path: clean_in,
                    encoder_used: enc_label,
                    elapsed_secs: started.elapsed().as_secs_f64(),
                    kept_smaller_original: true,
                    discarded_output_bytes: out_len,
                });
            }
            finalize_swap(&tmp_out, &final_out)?;
            if opts.delete_source && final_out != clean_in {
                let _ = std::fs::remove_file(&clean_in);
            }
            return Ok(ConvertResult {
                output_path: final_out,
                encoder_used: enc_label,
                elapsed_secs: started.elapsed().as_secs_f64(),
                kept_smaller_original: false,
                discarded_output_bytes: 0,
            });
        }
        let _ = std::fs::remove_file(&tmp_out);
    }

    Err(anyhow!(
        "FFmpeg could not convert {} to '.{}' (codec '{}')",
        clean_in.display(),
        out_ext,
        vcodec
    ))
}

/// Runs `yt-dlp.exe -U` silently (60s timeout) and returns the clean updater message.
pub async fn update_ytdlp() -> Result<String> {
    let ytdlp = find_ytdlp().ok_or_else(|| {
        anyhow!("yt-dlp.exe not found. Install via: winget install yt-dlp.yt-dlp")
    })?;
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(60),
        new_hidden_cmd(&ytdlp).arg("-U").output(),
    )
    .await
    .map_err(|_| anyhow!("yt-dlp update timed out after 60s"))??;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let summary = stdout
        .lines()
        .chain(stderr.lines())
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .last()
        .unwrap_or("yt-dlp update check completed")
        .to_string();

    if output.status.success() {
        Ok(summary)
    } else {
        Err(anyhow!("{summary}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_internal_temp_media_filter() {
        assert!(is_internal_temp_media("hp_30522447a7.f399.mp4"));
        assert!(is_internal_temp_media("hp_ab12cd34ef.f251.webm"));
        assert!(is_internal_temp_media("movie.hpconv.mp4"));
        assert!(is_internal_temp_media("stream.v_part.tmp"));
        assert!(!is_internal_temp_media("Pulisic And Paz 2026-27.mkv"));
        assert!(!is_internal_temp_media("hp_review_video.mp4"));
    }

    #[test]
    fn test_should_discard_bloated_encode_guard() {
        assert!(should_discard_bloated_encode("hevc_compact", true, 44_620_000, 157_670_000));
        assert!(!should_discard_bloated_encode("hevc_compact", true, 44_620_000, 22_000_000));
        assert!(!should_discard_bloated_encode("hevc_compact", false, 44_620_000, 157_670_000));
        assert!(!should_discard_bloated_encode("remux_mp4", true, 44_620_000, 44_900_000));
        assert!(!should_discard_bloated_encode("audio_flac", true, 12_000_000, 35_000_000));
    }

    #[test]
    fn test_universal_target_format_validation() {
        for fmt in ["mp4", "mkv", "webm", "mov", "avi", "ts", "flv", "wmv", "m4v", "ogv", "3gp", "gif", "mp3", "flac", "wav", "m4a", "opus", "ogg"] {
            assert_eq!(normalize_target_format("custom", Some(fmt)).unwrap(), fmt);
        }
        assert!(normalize_target_format("custom", Some("exe")).is_err());
        assert!(normalize_target_format("custom", Some("../mp4")).is_err());
    }

    #[test]
    fn test_universal_ffmpeg_attempts_all_containers() {
        let webm = build_universal_ffmpeg_attempts("custom", "webm", "auto", 24, Some("scale=-2:1080"));
        assert_eq!(webm[0].0, "libvpx-vp9");
        assert!(webm[0].1.contains(&"scale=-2:1080".to_string()));

        let avi = build_universal_ffmpeg_attempts("custom", "avi", "auto", 24, None);
        assert_eq!(avi[0].0, "mpeg4 (AVI/Universal)");

        let gif = build_universal_ffmpeg_attempts("custom", "gif", "auto", 24, None);
        assert_eq!(gif[0].0, "Animated GIF (Palette)");

        let copy_mkv = build_universal_ffmpeg_attempts("custom", "mkv", "copy", 24, None);
        assert_eq!(copy_mkv[0].0, "Stream Copy (Lossless)");
    }

    #[test]
    fn test_scale_filter_validation() {
        assert_eq!(scale_filter_arg(Some("1080p")).as_deref(), Some("scale=-2:1080"));
        assert_eq!(scale_filter_arg(Some("720p")).as_deref(), Some("scale=-2:720"));
        assert_eq!(scale_filter_arg(Some("original")), None);
        assert_eq!(scale_filter_arg(Some("malicious;calc")), None);
    }

    #[test]
    fn test_parse_ffmpeg_duration_and_progress_telemetry() {
        let stderr = "  Duration: 01:02:03.50, start: 0.000000, bitrate: 2590 kb/s\n";
        let dur = parse_ffmpeg_stderr_duration(stderr).unwrap();
        assert!((dur - 3723.5).abs() < 0.01);

        assert!((parse_ffmpeg_progress_time_secs("out_time_us", "15500000").unwrap() - 15.5).abs() < 0.001);
        assert!((parse_ffmpeg_progress_time_secs("out_time", "00:01:30.250000").unwrap() - 90.25).abs() < 0.001);
        assert_eq!(parse_ffmpeg_progress_time_secs("out_time_us", "N/A"), None);

        assert_eq!(estimate_convert_eta_secs(100.0, 40.0, "4.0x", 10.0), 15);
        assert_eq!(estimate_convert_eta_secs(100.0, 50.0, "", 25.0), 25);
    }
}
