use crate::security::{get_free_disk_bytes, safe_destination_path, strip_verbatim_prefix};
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAX_SCAN_DEPTH: usize = 3;
const MIN_DUP_FILE_BYTES: u64 = 64 * 1024;
const MAX_DUP_GROUPS: usize = 30;

#[derive(Debug, Clone, Serialize)]
pub struct StorageCategoryUsage {
    pub category: String,
    pub file_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrphanArtifact {
    pub path: String,
    pub filename: String,
    pub bytes: u64,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DuplicateFileGroup {
    pub sha256_short: String,
    pub size_bytes: u64,
    pub reclaimable_bytes: u64,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageOverviewReport {
    pub download_dir: String,
    pub free_disk_bytes: u64,
    pub total_used_bytes: u64,
    pub total_files: u64,
    pub categories: Vec<StorageCategoryUsage>,
    pub orphans: Vec<OrphanArtifact>,
    pub orphan_total_bytes: u64,
    pub duplicates: Vec<DuplicateFileGroup>,
    pub duplicate_reclaimable_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct CleanOrphansResult {
    pub removed_count: usize,
    pub reclaimed_bytes: u64,
}

fn dir_size_bytes(dir: &Path, depth: usize) -> u64 {
    if depth > 4 {
        return 0;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                sum = sum.saturating_add(meta.len());
            } else if meta.is_dir() {
                sum = sum.saturating_add(dir_size_bytes(&p, depth + 1));
            }
        }
    }
    sum
}

/// Matches orphaned yt-dlp stream fragments (`hp_<hex>.f399.mp4`) and interrupted FFmpeg temp files (`*.hpconv.*`).
pub fn is_ytdlp_or_conv_temp_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    if low.contains(".hpconv.") {
        return true;
    }
    if let Some(rest) = low.strip_prefix("hp_") {
        if let Some((id_part, tail)) = rest.split_once('.') {
            let valid_id = !id_part.is_empty()
                && id_part.len() <= 16
                && id_part.chars().all(|c| c.is_ascii_alphanumeric());
            if valid_id {
                if let Some(after_f) = tail.strip_prefix('f') {
                    if after_f.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn is_temp_artifact_name(name: &str, is_dir: bool) -> bool {
    let low = name.to_ascii_lowercase();
    if is_dir {
        low.ends_with(".hls_parts") || low.ends_with(".dash_parts")
    } else {
        low.ends_with(".v_part.tmp")
            || low.ends_with(".a_part.tmp")
            || low.ends_with(".raw_audio.tmp")
            || low.ends_with(".part")
            || low.ends_with(".ytdl")
            || low.ends_with(".tmp")
            || is_ytdlp_or_conv_temp_name(&low)
    }
}

fn normalize_cmp_path(p: &Path) -> String {
    strip_verbatim_prefix(p)
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn is_protected_by_active_job(artifact_path: &Path, active_stems: &HashSet<String>) -> bool {
    let norm = normalize_cmp_path(artifact_path);
    if active_stems.contains(&norm) {
        return true;
    }
    for suffix in [
        ".v_part.tmp",
        ".a_part.tmp",
        ".raw_audio.tmp",
        ".hls_parts",
        ".dash_parts",
        ".part",
        ".ytdl",
        ".tmp",
    ] {
        if let Some(stem) = norm.strip_suffix(suffix) {
            if active_stems.iter().any(|a| a.starts_with(stem)) {
                return true;
            }
        }
    }
    false
}

fn sha256_file_hex(path: &Path) -> Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[allow(clippy::too_many_arguments)]
fn walk_storage_tree(
    dir: &Path,
    depth: usize,
    top_cat: Option<&str>,
    active_paths: &HashSet<String>,
    cat_map: &mut HashMap<String, (u64, u64)>,
    orphans: &mut Vec<OrphanArtifact>,
    size_buckets: &mut HashMap<u64, Vec<PathBuf>>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let fname = entry.file_name().to_string_lossy().to_string();
        let Ok(meta) = entry.metadata() else {
            continue;
        };

        if meta.is_dir() {
            if is_temp_artifact_name(&fname, true) {
                if !is_protected_by_active_job(&path, active_paths) {
                    let bytes = dir_size_bytes(&path, 0);
                    orphans.push(OrphanArtifact {
                        path: strip_verbatim_prefix(&path).to_string_lossy().to_string(),
                        filename: fname,
                        bytes,
                        is_dir: true,
                    });
                }
                continue;
            }
            let next_cat = if depth == 0 {
                Some(fname.as_str())
            } else {
                top_cat
            };
            walk_storage_tree(
                &path,
                depth + 1,
                next_cat,
                active_paths,
                cat_map,
                orphans,
                size_buckets,
            );
        } else if meta.is_file() {
            let len = meta.len();
            if is_temp_artifact_name(&fname, false) {
                if !is_protected_by_active_job(&path, active_paths) {
                    orphans.push(OrphanArtifact {
                        path: strip_verbatim_prefix(&path).to_string_lossy().to_string(),
                        filename: fname,
                        bytes: len,
                        is_dir: false,
                    });
                }
                continue;
            }
            let cat_name = top_cat.unwrap_or("General").to_string();
            let slot = cat_map.entry(cat_name).or_insert((0, 0));
            slot.0 = slot.0.saturating_add(1);
            slot.1 = slot.1.saturating_add(len);

            if len >= MIN_DUP_FILE_BYTES {
                size_buckets.entry(len).or_default().push(strip_verbatim_prefix(&path));
            }
        }
    }
}

/// Audits `download_dir` for category space usage, orphan temp/partial files, and exact SHA-256 duplicates.
pub fn scan_storage_overview(download_dir: &Path, active_dest_paths: &[String]) -> StorageOverviewReport {
    let clean_root = strip_verbatim_prefix(download_dir);
    let free_disk_bytes = get_free_disk_bytes(&clean_root).unwrap_or(0);

    let active_set: HashSet<String> = active_dest_paths
        .iter()
        .filter(|s| !s.trim().is_empty())
        .map(|s| normalize_cmp_path(Path::new(s)))
        .collect();

    let mut cat_map: HashMap<String, (u64, u64)> = HashMap::new();
    let mut orphans: Vec<OrphanArtifact> = Vec::new();
    let mut size_buckets: HashMap<u64, Vec<PathBuf>> = HashMap::new();

    if clean_root.is_dir() {
        walk_storage_tree(
            &clean_root,
            0,
            None,
            &active_set,
            &mut cat_map,
            &mut orphans,
            &mut size_buckets,
        );
    }

    let mut categories: Vec<StorageCategoryUsage> = cat_map
        .into_iter()
        .map(|(category, (file_count, total_bytes))| StorageCategoryUsage {
            category,
            file_count,
            total_bytes,
        })
        .collect();
    categories.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));

    let total_used_bytes: u64 = categories.iter().map(|c| c.total_bytes).sum();
    let total_files: u64 = categories.iter().map(|c| c.file_count).sum();

    orphans.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    let orphan_total_bytes: u64 = orphans.iter().map(|o| o.bytes).sum();

    let mut candidate_buckets: Vec<(u64, Vec<PathBuf>)> = size_buckets
        .into_iter()
        .filter(|(_, paths)| paths.len() >= 2)
        .collect();
    candidate_buckets.sort_by(|a, b| b.0.cmp(&a.0));

    let mut duplicates = Vec::new();
    let mut hashed_files = 0usize;
    'outer: for (sz, paths) in candidate_buckets {
        let mut by_hash: HashMap<String, Vec<String>> = HashMap::new();
        for p in paths {
            if hashed_files >= 120 {
                break 'outer;
            }
            hashed_files += 1;
            if let Ok(h) = sha256_file_hex(&p) {
                by_hash
                    .entry(h)
                    .or_default()
                    .push(p.to_string_lossy().to_string());
            }
        }
        for (h, mut group) in by_hash {
            if group.len() >= 2 {
                group.sort();
                let reclaim = sz.saturating_mul((group.len() - 1) as u64);
                duplicates.push(DuplicateFileGroup {
                    sha256_short: h.chars().take(12).collect(),
                    size_bytes: sz,
                    reclaimable_bytes: reclaim,
                    files: group,
                });
                if duplicates.len() >= MAX_DUP_GROUPS {
                    break 'outer;
                }
            }
        }
    }
    duplicates.sort_by(|a, b| b.reclaimable_bytes.cmp(&a.reclaimable_bytes));
    let duplicate_reclaimable_bytes: u64 = duplicates.iter().map(|d| d.reclaimable_bytes).sum();

    StorageOverviewReport {
        download_dir: clean_root.to_string_lossy().to_string(),
        free_disk_bytes,
        total_used_bytes,
        total_files,
        categories,
        orphans,
        orphan_total_bytes,
        duplicates,
        duplicate_reclaimable_bytes,
    }
}

/// Deletes all unreferenced temp/partial artifacts safely inside `download_dir`.
pub fn clean_orphan_artifacts(download_dir: &Path, active_dest_paths: &[String]) -> Result<CleanOrphansResult> {
    let canon_root = std::fs::canonicalize(download_dir)
        .map_err(|e| anyhow!("Download directory unavailable: {e}"))?;
    let report = scan_storage_overview(download_dir, active_dest_paths);
    let mut removed_count = 0usize;
    let mut reclaimed_bytes = 0u64;

    for orph in report.orphans {
        let target = PathBuf::from(&orph.path);
        let Ok(canon_target) = std::fs::canonicalize(&target) else {
            continue;
        };
        if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
            continue;
        }
        let ok = if orph.is_dir {
            std::fs::remove_dir_all(&canon_target).is_ok()
        } else {
            std::fs::remove_file(&canon_target).is_ok()
        };
        if ok {
            removed_count += 1;
            reclaimed_bytes = reclaimed_bytes.saturating_add(orph.bytes);
        }
    }

    Ok(CleanOrphansResult {
        removed_count,
        reclaimed_bytes,
    })
}

/// Safely deletes a single duplicate file ONLY if it resolves strictly inside `download_dir`.
pub fn delete_file_inside_download_dir(download_dir: &Path, file_path: &Path) -> Result<u64> {
    let canon_root = std::fs::canonicalize(download_dir)
        .map_err(|e| anyhow!("Download directory unavailable: {e}"))?;
    let canon_target = std::fs::canonicalize(file_path)
        .map_err(|e| anyhow!("Target file not found: {e}"))?;
    if !canon_target.starts_with(&canon_root) || canon_target == canon_root {
        bail!("Refused: target file is outside HyperPull download directory");
    }
    if !canon_target.is_file() {
        bail!("Refused: target path is not a regular file");
    }
    let sz = std::fs::metadata(&canon_target).map(|m| m.len()).unwrap_or(0);
    std::fs::remove_file(&canon_target)?;
    Ok(sz)
}


#[derive(Debug, Clone, Serialize)]
pub struct SplitFileGroup {
    pub base_name: String,
    pub first_part_path: String,
    pub part_count: usize,
    pub total_bytes: u64,
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JoinSplitResult {
    pub output_path: String,
    pub total_bytes: u64,
    pub parts_joined: usize,
    pub sha256: String,
    pub parts_deleted: usize,
}

fn parse_numeric_split_name(fname: &str) -> Option<(String, u32, usize)> {
    let dot = fname.rfind('.')?;
    let base = &fname[..dot];
    let ext = &fname[dot + 1..];
    if base.is_empty() || ext.len() < 3 || ext.len() > 4 || !ext.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let idx: u32 = ext.parse().ok()?;
    if idx == 0 {
        return None;
    }
    Some((base.to_string(), idx, ext.len()))
}

fn collect_split_candidates(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_split_candidates(&p, depth + 1, out);
        } else if meta.is_file() {
            if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                if let Some((_, 1, _)) = parse_numeric_split_name(fname) {
                    out.push(strip_verbatim_prefix(&p));
                }
            }
        }
    }
}

fn collect_contiguous_parts(first_part: &Path) -> Result<(String, Vec<PathBuf>)> {
    let parent = first_part
        .parent()
        .ok_or_else(|| anyhow!("Cannot resolve parent folder of split file"))?;
    let fname = first_part
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("Invalid split filename"))?;
    let (base_name, first_idx, width) = parse_numeric_split_name(fname)
        .ok_or_else(|| anyhow!("Expected a .001 numeric split file"))?;
    if first_idx != 1 {
        bail!("Select the first part (.001) to join split files");
    }

    let mut parts = Vec::new();
    for num in 1..=9999u32 {
        let cand_name = format!("{base_name}.{num:0width$}");
        let cand_path = parent.join(&cand_name);
        if cand_path.is_file() {
            parts.push(strip_verbatim_prefix(&cand_path));
        } else {
            break;
        }
    }
    if parts.len() < 2 {
        bail!("At least 2 contiguous parts (.001 and .002) are required to join");
    }
    Ok((base_name, parts))
}

/// Scans `download_dir` for multi-part numeric split sets (`.001`, `.002`, ...) ready to join.
pub fn scan_split_file_groups(download_dir: &Path) -> Vec<SplitFileGroup> {
    let clean_root = strip_verbatim_prefix(download_dir);
    let mut first_parts = Vec::new();
    if clean_root.is_dir() {
        collect_split_candidates(&clean_root, 0, &mut first_parts);
    }

    let mut groups = Vec::new();
    for fp in first_parts {
        if let Ok((base_name, parts)) = collect_contiguous_parts(&fp) {
            let total_bytes: u64 = parts
                .iter()
                .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                .sum();
            groups.push(SplitFileGroup {
                base_name,
                first_part_path: fp.to_string_lossy().to_string(),
                part_count: parts.len(),
                total_bytes,
                parts: parts.iter().map(|p| p.to_string_lossy().to_string()).collect(),
            });
        }
    }
    groups.sort_by(|a, b| b.total_bytes.cmp(&a.total_bytes));
    groups
}

/// Joins contiguous `.001`, `.002`, ... parts into a single verified file strictly inside `download_dir`.
pub fn join_split_files(
    download_dir: &Path,
    first_part_path: &Path,
    delete_parts: bool,
) -> Result<JoinSplitResult> {
    let canon_root = std::fs::canonicalize(download_dir)
        .map_err(|e| anyhow!("Download directory unavailable: {e}"))?;
    let canon_first = std::fs::canonicalize(first_part_path)
        .map_err(|e| anyhow!("Split part not found: {e}"))?;
    if !canon_first.starts_with(&canon_root) || canon_first == canon_root {
        bail!("Refused: split file is outside HyperPull download directory");
    }

    let (base_name, parts) = collect_contiguous_parts(&canon_first)?;
    let parent = canon_first
        .parent()
        .ok_or_else(|| anyhow!("Missing parent folder"))?;
    let dest_path = strip_verbatim_prefix(&safe_destination_path(parent, &base_name, true)?);

    let out_file = File::create(&dest_path)?;
    let mut writer = BufWriter::with_capacity(1024 * 1024, out_file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 512 * 1024];
    let mut total_bytes = 0u64;

    for part in &parts {
        let mut reader = File::open(part)?;
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            writer.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            total_bytes = total_bytes.saturating_add(n as u64);
        }
    }
    writer.flush()?;

    let sha256 = hex::encode(hasher.finalize());
    let mut parts_deleted = 0usize;
    if delete_parts {
        for part in &parts {
            if std::fs::remove_file(part).is_ok() {
                parts_deleted += 1;
            }
        }
    }

    Ok(JoinSplitResult {
        output_path: dest_path.to_string_lossy().to_string(),
        total_bytes,
        parts_joined: parts.len(),
        sha256,
        parts_deleted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_storage_scan_categories_orphans_and_cleanup() {
        let base = std::env::temp_dir().join(format!("hp_storage_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let vid_dir = base.join("Video");
        std::fs::create_dir_all(&vid_dir).unwrap();

        let active_vid = vid_dir.join("active.mp4");
        let active_tmp = vid_dir.join("active.v_part.tmp");
        let stale_tmp = vid_dir.join("abandoned.v_part.tmp");
        let stale_hls = vid_dir.join("old.hls_parts");
        std::fs::create_dir_all(&stale_hls).unwrap();

        std::fs::write(&active_vid, vec![1u8; 4096]).unwrap();
        std::fs::write(&active_tmp, vec![2u8; 2048]).unwrap();
        std::fs::write(&stale_tmp, vec![3u8; 8192]).unwrap();
        std::fs::write(stale_hls.join("seg0.ts"), vec![4u8; 4096]).unwrap();

        let active_list = vec![active_vid.to_string_lossy().to_string()];
        let rep = scan_storage_overview(&base, &active_list);
        assert_eq!(rep.total_files, 1);
        assert_eq!(rep.total_used_bytes, 4096);
        assert_eq!(rep.orphans.len(), 2);
        assert_eq!(rep.orphan_total_bytes, 12288);

        let cleaned = clean_orphan_artifacts(&base, &active_list).unwrap();
        assert_eq!(cleaned.removed_count, 2);
        assert_eq!(cleaned.reclaimed_bytes, 12288);
        assert!(active_tmp.exists());
        assert!(!stale_tmp.exists());
        assert!(!stale_hls.exists());

        // Verify orphaned yt-dlp fragment (`hp_*.f*.mp4`) & interrupted FFmpeg temp (`*.hpconv.*`) are reclaimed
        let ytdlp_frag = vid_dir.join("hp_30522447a7.f399.mp4");
        let conv_tmp = vid_dir.join("clip.hpconv.mp4");
        std::fs::write(&ytdlp_frag, vec![5u8; 4096]).unwrap();
        std::fs::write(&conv_tmp, vec![6u8; 2048]).unwrap();
        let rep2 = scan_storage_overview(&base, &active_list);
        assert_eq!(rep2.orphans.len(), 2);
        assert_eq!(rep2.orphan_total_bytes, 6144);
        let cleaned2 = clean_orphan_artifacts(&base, &active_list).unwrap();
        assert_eq!(cleaned2.removed_count, 2);
        assert!(!ytdlp_frag.exists());
        assert!(!conv_tmp.exists());
        assert!(active_vid.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_storage_duplicate_file_detection_sha256() {
        let base = std::env::temp_dir().join(format!("hp_dup_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let docs = base.join("Documents");
        std::fs::create_dir_all(&docs).unwrap();

        let payload = vec![0x5Au8; 70 * 1024];
        let f1 = docs.join("book.pdf");
        let f2 = docs.join("book (1).pdf");
        let mut diff_payload = vec![0x5Au8; 70 * 1024];
        diff_payload[100] = 0x99;
        let f3 = docs.join("different_same_size.pdf");

        std::fs::write(&f1, &payload).unwrap();
        std::fs::write(&f2, &payload).unwrap();
        std::fs::write(&f3, &diff_payload).unwrap();

        let rep = scan_storage_overview(&base, &[]);
        assert_eq!(rep.duplicates.len(), 1);
        assert_eq!(rep.duplicates[0].files.len(), 2);
        assert_eq!(rep.duplicates[0].reclaimable_bytes, 70 * 1024);

        let removed_sz = delete_file_inside_download_dir(&base, &f2).unwrap();
        assert_eq!(removed_sz, 70 * 1024);
        assert!(!f2.exists());
        assert!(f1.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_split_file_scan_and_join_with_sha256() {
        let base = std::env::temp_dir().join(format!("hp_split_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let arc_dir = base.join("Archives");
        std::fs::create_dir_all(&arc_dir).unwrap();

        let p1 = arc_dir.join("bundle.bin.001");
        let p2 = arc_dir.join("bundle.bin.002");
        let p3 = arc_dir.join("bundle.bin.003");
        std::fs::write(&p1, b"HYPER").unwrap();
        std::fs::write(&p2, b"PULL_").unwrap();
        std::fs::write(&p3, b"JOINED").unwrap();

        let groups = scan_split_file_groups(&base);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].base_name, "bundle.bin");
        assert_eq!(groups[0].part_count, 3);
        assert_eq!(groups[0].total_bytes, 16);

        let joined = join_split_files(&base, &p1, true).unwrap();
        assert_eq!(joined.parts_joined, 3);
        assert_eq!(joined.parts_deleted, 3);
        assert_eq!(joined.total_bytes, 16);
        assert_eq!(std::fs::read(&joined.output_path).unwrap(), b"HYPERPULL_JOINED");
        assert!(!p1.exists() && !p2.exists() && !p3.exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
