use crate::security::{safe_destination_path, strip_verbatim_prefix};
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Instant;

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
    pub encoder: String,
    pub status: String,
    pub detail: String,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub saved_pct: f64,
    pub elapsed_secs: f64,
    pub created_at: u64,
}

const LOCAL_MEDIA_EXTS: &[&str] = &[
    "ts", "m2ts", "mts", "mkv", "mp4", "webm", "mov", "avi", "flv", "m4v", "wmv", "ogv", "3gp",
    "wav", "flac", "m4a", "mp3", "aac", "opus", "ogg",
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
            if let Ok(meta) = entry.metadata() {
                if meta.len() < 1024 {
                    continue;
                }
                let name = p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("media")
                    .to_string();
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

/// Converts any local video/audio file using NVIDIA NVENC GPU (HEVC/H.264) with automatic CPU fallback.
/// Returns `(output_path, encoder_used, elapsed_secs)`.
pub async fn convert_local_media(
    input_path: &Path,
    preset: &str,
    delete_source: bool,
) -> Result<(PathBuf, String, f64)> {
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

    let (suffix, out_ext) = match preset {
        "hevc_ultra" => ("_hevc_ultra", "mp4"),
        "h264_compat" => ("_h264", "mp4"),
        "remux_mp4" => ("_remux", "mp4"),
        "audio_mp3" => ("", "mp3"),
        "audio_flac" => ("", "flac"),
        _ => ("_hevc", "mp4"),
    };

    let target_name = format!("{stem}{suffix}.{out_ext}");
    let final_out = safe_destination_path(parent_dir, &target_name, true)?;
    let tmp_out = final_out.with_extension(format!("hpconv.{out_ext}"));
    let started = Instant::now();

    let attempts: Vec<(&str, Vec<&str>)> = match preset {
        "hevc_ultra" => vec![
            (
                "hevc_nvenc (GPU)",
                vec![
                    "-hwaccel", "auto", "-c:v", "hevc_nvenc", "-preset", "p6", "-rc", "vbr",
                    "-cq", "30", "-b:v", "0", "-tag:v", "hvc1", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "112k", "-movflags", "+faststart",
                ],
            ),
            (
                "libx265 (CPU)",
                vec![
                    "-c:v", "libx265", "-preset", "medium", "-crf", "29", "-tag:v", "hvc1",
                    "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "112k", "-movflags", "+faststart",
                ],
            ),
        ],
        "h264_compat" => vec![
            (
                "h264_nvenc (GPU)",
                vec![
                    "-hwaccel", "auto", "-c:v", "h264_nvenc", "-preset", "p5", "-rc", "vbr",
                    "-cq", "23", "-b:v", "0", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart",
                ],
            ),
            (
                "libx264 (CPU)",
                vec![
                    "-c:v", "libx264", "-preset", "fast", "-crf", "23", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart",
                ],
            ),
        ],
        "remux_mp4" => vec![
            (
                "Stream Copy (Lossless)",
                vec!["-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart"],
            ),
            (
                "Stream Copy (Lossless)",
                vec!["-c", "copy", "-movflags", "+faststart"],
            ),
        ],
        "audio_mp3" => vec![("libmp3lame (320k)", vec!["-vn", "-c:a", "libmp3lame", "-q:a", "0"])],
        "audio_flac" => vec![("FLAC (Lossless)", vec!["-vn", "-c:a", "flac"])],
        _ => vec![
            (
                "hevc_nvenc (GPU)",
                vec![
                    "-hwaccel", "auto", "-c:v", "hevc_nvenc", "-preset", "p5", "-rc", "vbr",
                    "-cq", "26", "-b:v", "0", "-tag:v", "hvc1", "-pix_fmt", "yuv420p",
                    "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart",
                ],
            ),
            (
                "libx265 (CPU)",
                vec![
                    "-c:v", "libx265", "-preset", "medium", "-crf", "26", "-tag:v", "hvc1",
                    "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "128k", "-movflags", "+faststart",
                ],
            ),
        ],
    };

    for (enc_label, args) in attempts {
        let mut cmd = new_hidden_cmd(&ffmpeg);
        cmd.args(["-y", "-hide_banner", "-loglevel", "error"]);
        if args.first() == Some(&"-hwaccel") {
            cmd.args(["-hwaccel", "auto", "-i"])
                .arg(&clean_in)
                .args(&args[2..]);
        } else {
            cmd.arg("-i").arg(&clean_in).args(&args);
        }
        cmd.arg(&tmp_out);

        let ok = cmd.status().await.map(|s| s.success()).unwrap_or(false);
        if ok && is_non_empty(&tmp_out) {
            finalize_swap(&tmp_out, &final_out)?;
            if delete_source && final_out != clean_in {
                let _ = std::fs::remove_file(&clean_in);
            }
            return Ok((final_out, enc_label.to_string(), started.elapsed().as_secs_f64()));
        }
        let _ = std::fs::remove_file(&tmp_out);
    }

    Err(anyhow!(
        "FFmpeg could not convert {} with preset '{}'",
        clean_in.display(),
        preset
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
