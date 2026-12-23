use crate::media_convert::{find_tool, new_hidden_cmd};
use crate::security::{sanitize_filename_stem, strip_verbatim_prefix};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use std::path::{Component, Path, PathBuf};

const MAX_ARCHIVE_UNPACKED_BYTES: u64 = 50 * 1024 * 1024 * 1024; // 50 GB safety cap

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveToolKind {
    SevenZip,
    Tar,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtractOutcome {
    pub dest_dir: String,
    pub tool_used: String,
    pub used_password: bool,
    pub deleted_source: bool,
}

/// Discovers `7z.exe` (best: supports encrypted RAR/7z/ZIP) or falls back to Windows 11 `tar.exe`.
pub fn find_archive_tool() -> Option<(ArchiveToolKind, PathBuf)> {
    #[cfg(target_os = "windows")]
    {
        for p in [
            r"C:\Program Files\7-Zip\7z.exe",
            r"C:\Program Files (x86)\7-Zip\7z.exe",
        ] {
            let pb = PathBuf::from(p);
            if pb.is_file() {
                return Some((ArchiveToolKind::SevenZip, pb));
            }
        }
    }
    if let Some(p) = find_tool(if cfg!(windows) { "7z.exe" } else { "7z" }) {
        return Some((ArchiveToolKind::SevenZip, p));
    }
    #[cfg(target_os = "windows")]
    {
        let sys_tar = PathBuf::from(r"C:\Windows\System32\tar.exe");
        if sys_tar.is_file() {
            return Some((ArchiveToolKind::Tar, sys_tar));
        }
    }
    if let Some(p) = find_tool(if cfg!(windows) { "tar.exe" } else { "tar" }) {
        return Some((ArchiveToolKind::Tar, p));
    }
    None
}

pub fn archive_tool_label() -> &'static str {
    match find_archive_tool() {
        Some((ArchiveToolKind::SevenZip, _)) => "7-Zip",
        Some((ArchiveToolKind::Tar, _)) => "Win11 tar",
        None => "None",
    }
}

/// Returns true for extractable primary archive files; skips secondary multi-part volumes (e.g. .part2.rar, .002).
pub fn is_extractable_archive(path: &Path) -> bool {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if fname.is_empty() {
        return false;
    }

    // Multi-part RAR check: only trigger on `.part1.rar`, `.part01.rar`, `.part001.rar`
    if let Some(idx) = fname.rfind(".part") {
        if fname.ends_with(".rar") {
            let num_str = &fname[idx + 5..fname.len() - 4];
            if !num_str.is_empty() && num_str.chars().all(|c| c.is_ascii_digit()) {
                return num_str.parse::<u32>().unwrap_or(0) == 1;
            }
        }
    }

    if fname.ends_with(".tar.gz")
        || fname.ends_with(".tar.xz")
        || fname.ends_with(".tar.bz2")
        || fname.ends_with(".tar.zst")
        || fname.ends_with(".zip.001")
        || fname.ends_with(".7z.001")
    {
        return true;
    }

    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("zip" | "7z" | "rar" | "tar" | "tgz" | "gz" | "xz" | "bz2" | "zst")
    )
}

/// Strict Zip-Slip validator for archive member paths before extraction.
pub fn validate_archive_member_path(raw: &str) -> Result<()> {
    let norm = raw.replace('\\', "/");
    let t = norm.trim();
    if t.is_empty() {
        return Ok(());
    }
    if t.starts_with('/') || t.contains('\0') || t.contains(':') {
        bail!("Zip-Slip blocked (absolute/drive path): {raw}");
    }
    for comp in Path::new(t).components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Zip-Slip blocked (parent traversal): {raw}");
            }
            _ => {}
        }
    }
    Ok(())
}

/// Extracts an archive safely into `<parent>/<archive_stem>/` using `7z.exe` (with DPAPI passwords) or `tar.exe`.
pub async fn extract_archive_safe(
    archive_path: &Path,
    passwords: &[String],
    delete_after: bool,
) -> Result<ExtractOutcome> {
    let clean_arc = strip_verbatim_prefix(archive_path);
    if !clean_arc.is_file() {
        bail!("Archive file not found: {}", clean_arc.display());
    }
    let (tool_kind, tool_exe) = find_archive_tool().ok_or_else(|| {
        anyhow!("No extractor found. Install 7-Zip (`winget install 7zip.7zip`) or use Windows 11 tar.exe")
    })?;

    let parent = clean_arc
        .parent()
        .ok_or_else(|| anyhow!("Cannot resolve archive parent folder"))?;
    let raw_name = clean_arc
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("archive");
    let stem = raw_name
        .strip_suffix(".tar.gz")
        .or_else(|| raw_name.strip_suffix(".tar.xz"))
        .or_else(|| raw_name.strip_suffix(".tar.bz2"))
        .or_else(|| raw_name.strip_suffix(".tar.zst"))
        .or_else(|| raw_name.strip_suffix(".7z.001"))
        .or_else(|| raw_name.strip_suffix(".zip.001"))
        .or_else(|| clean_arc.file_stem().and_then(|s| s.to_str()))
        .unwrap_or("extracted");

    let out_dir = parent.join(sanitize_filename_stem(stem));
    std::fs::create_dir_all(&out_dir)?;

    match tool_kind {
        ArchiveToolKind::SevenZip => {
            // Try empty password first, then each DPAPI vault password
            let mut candidates: Vec<&str> = Vec::with_capacity(passwords.len() + 1);
            candidates.push("");
            for pw in passwords {
                if !pw.is_empty() && !pw.contains('\r') && !pw.contains('\n') && !pw.contains('\0') {
                    candidates.push(pw.as_str());
                }
            }

            let mut matched_pw: Option<&str> = None;
            let mut last_err = String::new();

            for pw in &candidates {
                let list_out = new_hidden_cmd(&tool_exe)
                    .args(["l", "-slt", "-y", &format!("-p{pw}"), "--"])
                    .arg(&clean_arc)
                    .output()
                    .await?;
                if list_out.status.success() {
                    let stdout = String::from_utf8_lossy(&list_out.stdout);
                    let mut total_unpacked = 0u64;
                    for line in stdout.lines() {
                        if let Some(p) = line.strip_prefix("Path = ") {
                            // First "Path = <archive>" line is the archive itself — skip if it equals clean_arc
                            if p.trim() != clean_arc.to_string_lossy() {
                                validate_archive_member_path(p)?;
                            }
                        } else if let Some(sym) = line.strip_prefix("Symbolic Link = ") {
                            if !sym.trim().is_empty() {
                                bail!("Blocked archive containing symbolic link entry (Zip-Slip protection)");
                            }
                        } else if let Some(attrs) = line.strip_prefix("Attributes = ") {
                            if attrs.trim().starts_with('l') || attrs.trim().contains(" L") {
                                bail!("Blocked archive containing symlink attributes (Zip-Slip protection)");
                            }
                        } else if let Some(sz) = line.strip_prefix("Size = ") {
                            if let Ok(v) = sz.trim().parse::<u64>() {
                                total_unpacked = total_unpacked.saturating_add(v);
                            }
                        }
                    }
                    if total_unpacked > MAX_ARCHIVE_UNPACKED_BYTES {
                        bail!("Archive unpacked size ({total_unpacked} bytes) exceeds 50 GB safety cap");
                    }
                    matched_pw = Some(pw);
                    break;
                } else {
                    last_err = String::from_utf8_lossy(&list_out.stderr).trim().to_string();
                }
            }

            let pw = matched_pw.ok_or_else(|| {
                anyhow!(
                    "Archive requires a password not in your DPAPI Vault (or is corrupted): {last_err}"
                )
            })?;

            let ext_out = new_hidden_cmd(&tool_exe)
                .args([
                    "x",
                    "-y",
                    "-aoa",
                    &format!("-p{pw}"),
                    &format!("-o{}", out_dir.display()),
                    "--",
                ])
                .arg(&clean_arc)
                .output()
                .await?;

            if !ext_out.status.success() {
                let err_txt = String::from_utf8_lossy(&ext_out.stderr).trim().to_string();
                bail!("7-Zip extraction failed: {err_txt}");
            }

            let mut deleted = false;
            if delete_after {
                deleted = std::fs::remove_file(&clean_arc).is_ok();
            }

            Ok(ExtractOutcome {
                dest_dir: out_dir.to_string_lossy().to_string(),
                tool_used: "7-Zip".into(),
                used_password: !pw.is_empty(),
                deleted_source: deleted,
            })
        }
        ArchiveToolKind::Tar => {
            // Pre-list archive entries to reject Zip-Slip before unpacking
            let list_out = new_hidden_cmd(&tool_exe)
                .args(["-tf"])
                .arg(&clean_arc)
                .output()
                .await?;
            if !list_out.status.success() {
                let err = String::from_utf8_lossy(&list_out.stderr).trim().to_string();
                bail!("tar.exe could not list archive (if password-protected, install 7-Zip): {err}");
            }
            for line in String::from_utf8_lossy(&list_out.stdout).lines() {
                validate_archive_member_path(line)?;
            }

            let ext_out = new_hidden_cmd(&tool_exe)
                .args(["-xf"])
                .arg(&clean_arc)
                .arg("-C")
                .arg(&out_dir)
                .output()
                .await?;
            if !ext_out.status.success() {
                let err = String::from_utf8_lossy(&ext_out.stderr).trim().to_string();
                bail!("tar.exe extraction failed: {err}");
            }

            let mut deleted = false;
            if delete_after {
                deleted = std::fs::remove_file(&clean_arc).is_ok();
            }

            Ok(ExtractOutcome {
                dest_dir: out_dir.to_string_lossy().to_string(),
                tool_used: "Win11 tar".into(),
                used_password: false,
                deleted_source: deleted,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_archive_detection_and_multipart_filter() {
        assert!(is_extractable_archive(Path::new("bundle.zip")));
        assert!(is_extractable_archive(Path::new("game.7z")));
        assert!(is_extractable_archive(Path::new("backup.tar.gz")));
        assert!(is_extractable_archive(Path::new("movie.part01.rar")));
        assert!(!is_extractable_archive(Path::new("movie.part02.rar")));
        assert!(!is_extractable_archive(Path::new("video.mp4")));
    }

    #[test]
    fn test_archive_zip_slip_validator() {
        assert!(validate_archive_member_path("folder/safe_file.txt").is_ok());
        assert!(validate_archive_member_path("../escape.bat").is_err());
        assert!(validate_archive_member_path("a/../../escape.bat").is_err());
        assert!(validate_archive_member_path("/etc/shadow").is_err());
        assert!(validate_archive_member_path("C:\\Windows\\System32\\x.dll").is_err());
    }
}
