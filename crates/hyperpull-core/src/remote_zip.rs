use crate::engine::{build_header_map, probe_target};
use crate::security::{apply_mark_of_the_web, sanitize_filename_stem, strip_verbatim_prefix, validate_url_ssrf};
use anyhow::{anyhow, bail, Context, Result};
use flate2::read::DeflateDecoder;
use reqwest::header::RANGE;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

const EOCD_SIG: u32 = 0x0605_4b50;
const ZIP64_LOCATOR_SIG: u32 = 0x0706_4b50;
const ZIP64_EOCD_SIG: u32 = 0x0606_4b50;
const CD_HEADER_SIG: u32 = 0x0201_4b50;
const LOCAL_HEADER_SIG: u32 = 0x0403_4b50;
const MAX_CD_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SINGLE_ENTRY_UNCOMPRESSED: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteZipEntry {
    pub index: usize,
    pub path: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
    pub method: u16,
    pub method_name: String,
    pub crc32: u32,
    pub local_header_offset: u64,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemoteZipManifest {
    pub url: String,
    pub archive_name: String,
    pub archive_size: u64,
    pub entry_count: usize,
    pub total_uncompressed: u64,
    pub entries: Vec<RemoteZipEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RemoteZipExtractResult {
    pub entry_path: String,
    pub saved_path: String,
    pub bytes_written: u64,
    pub crc_verified: bool,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let sl = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([sl[0], sl[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let sl = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]))
}

fn read_u64_le(buf: &[u8], off: usize) -> Option<u64> {
    let sl = buf.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        sl[0], sl[1], sl[2], sl[3], sl[4], sl[5], sl[6], sl[7],
    ]))
}

/// Validates and normalizes an entry path from inside a ZIP archive, rejecting Zip-Slip attempts.
pub fn sanitize_zip_entry_path(raw: &str) -> Result<PathBuf> {
    let norm = raw.replace('\\', "/");
    let trimmed = norm.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('/')
        || trimmed.contains('\0')
        || trimmed.contains(':')
    {
        bail!("Unsafe ZIP entry path rejected: {raw}");
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s.is_empty() || s == "." || s == ".." {
                    bail!("Traversal component rejected in ZIP path: {raw}");
                }
                let safe_part = s
                    .chars()
                    .map(|c| match c {
                        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
                        c if c.is_control() => '_',
                        c => c,
                    })
                    .collect::<String>();
                clean.push(safe_part.trim().trim_end_matches('.'));
            }
            Component::CurDir => continue,
            _ => bail!("Disallowed path component in ZIP entry: {raw}"),
        }
    }
    if clean.as_os_str().is_empty() {
        bail!("Empty sanitized ZIP entry path");
    }
    Ok(clean)
}

#[derive(Debug, Clone, Copy)]
struct EocdInfo {
    cd_offset: u64,
    cd_size: u64,
    zip64_eocd_offset: Option<u64>,
}

fn locate_eocd(tail: &[u8]) -> Result<EocdInfo> {
    if tail.len() < 22 {
        bail!("ZIP tail too small ({} bytes)", tail.len());
    }
    let max_start = tail.len() - 22;
    let mut found = None;
    for pos in (0..=max_start).rev() {
        if read_u32_le(tail, pos) == Some(EOCD_SIG) {
            let comment_len = read_u16_le(tail, pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len <= tail.len() {
                found = Some(pos);
                break;
            }
        }
    }
    let pos = found.ok_or_else(|| anyhow!("Not a valid ZIP archive (EOCD signature not found)"))?;
    let cd_size_32 = read_u32_le(tail, pos + 12).ok_or_else(|| anyhow!("Truncated EOCD"))? as u64;
    let cd_off_32 = read_u32_le(tail, pos + 16).ok_or_else(|| anyhow!("Truncated EOCD"))? as u64;

    let mut zip64_eocd_offset = None;
    if (cd_size_32 == 0xFFFF_FFFF || cd_off_32 == 0xFFFF_FFFF) && pos >= 20 {
        let loc_pos = pos - 20;
        if read_u32_le(tail, loc_pos) == Some(ZIP64_LOCATOR_SIG) {
            zip64_eocd_offset = read_u64_le(tail, loc_pos + 8);
        }
    }

    Ok(EocdInfo {
        cd_offset: cd_off_32,
        cd_size: cd_size_32,
        zip64_eocd_offset,
    })
}

fn parse_zip64_eocd(buf: &[u8]) -> Result<(u64, u64)> {
    if buf.len() < 56 || read_u32_le(buf, 0) != Some(ZIP64_EOCD_SIG) {
        bail!("Invalid ZIP64 EOCD record");
    }
    let cd_size = read_u64_le(buf, 40).ok_or_else(|| anyhow!("Truncated ZIP64 CD size"))?;
    let cd_offset = read_u64_le(buf, 48).ok_or_else(|| anyhow!("Truncated ZIP64 CD offset"))?;
    Ok((cd_offset, cd_size))
}

/// Parses Central Directory bytes into a clean list of selectable files.
pub fn parse_central_directory(cd: &[u8]) -> Result<Vec<RemoteZipEntry>> {
    let mut out = Vec::new();
    let mut off = 0usize;
    let mut idx = 0usize;

    while off + 46 <= cd.len() {
        if read_u32_le(cd, off) != Some(CD_HEADER_SIG) {
            break;
        }
        let flags = read_u16_le(cd, off + 8).unwrap_or(0);
        let method = read_u16_le(cd, off + 10).unwrap_or(0);
        let crc32 = read_u32_le(cd, off + 16).unwrap_or(0);
        let mut comp_size = read_u32_le(cd, off + 20).unwrap_or(0) as u64;
        let mut uncomp_size = read_u32_le(cd, off + 24).unwrap_or(0) as u64;
        let name_len = read_u16_le(cd, off + 28).unwrap_or(0) as usize;
        let extra_len = read_u16_le(cd, off + 30).unwrap_or(0) as usize;
        let comment_len = read_u16_le(cd, off + 32).unwrap_or(0) as usize;
        let mut local_off = read_u32_le(cd, off + 42).unwrap_or(0) as u64;

        let name_start = off + 46;
        let extra_start = name_start + name_len;
        let next_off = extra_start + extra_len + comment_len;
        if next_off > cd.len() {
            break;
        }

        // Parse ZIP64 Extended Information Extra Field (0x0001) if any field is 0xFFFFFFFF
        if comp_size == 0xFFFF_FFFF || uncomp_size == 0xFFFF_FFFF || local_off == 0xFFFF_FFFF {
            let extra = &cd[extra_start..extra_start + extra_len];
            let mut ep = 0usize;
            while ep + 4 <= extra.len() {
                let tag = read_u16_le(extra, ep).unwrap_or(0);
                let sz = read_u16_le(extra, ep + 2).unwrap_or(0) as usize;
                ep += 4;
                if ep + sz > extra.len() {
                    break;
                }
                if tag == 0x0001 {
                    let mut cur = ep;
                    if uncomp_size == 0xFFFF_FFFF && cur + 8 <= ep + sz {
                        uncomp_size = read_u64_le(extra, cur).unwrap_or(uncomp_size);
                        cur += 8;
                    }
                    if comp_size == 0xFFFF_FFFF && cur + 8 <= ep + sz {
                        comp_size = read_u64_le(extra, cur).unwrap_or(comp_size);
                        cur += 8;
                    }
                    if local_off == 0xFFFF_FFFF && cur + 8 <= ep + sz {
                        local_off = read_u64_le(extra, cur).unwrap_or(local_off);
                    }
                    break;
                }
                ep += sz;
            }
        }

        let raw_name = String::from_utf8_lossy(&cd[name_start..name_start + name_len]).to_string();
        off = next_off;

        // Skip directory entries and unsafe traversal entries
        if raw_name.ends_with('/') || raw_name.ends_with('\\') {
            continue;
        }
        if sanitize_zip_entry_path(&raw_name).is_err() {
            continue;
        }

        let method_name = match method {
            0 => "Store".into(),
            8 => "Deflate".into(),
            other => format!("Method {other}"),
        };

        out.push(RemoteZipEntry {
            index: idx,
            path: raw_name,
            compressed_size: comp_size,
            uncompressed_size: uncomp_size,
            method,
            method_name,
            crc32,
            local_header_offset: local_off,
            encrypted: (flags & 0x1) != 0,
        });
        idx += 1;
    }

    Ok(out)
}

async fn fetch_range_bytes(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    start: u64,
    end: u64,
) -> Result<Vec<u8>> {
    let resp = client
        .get(url)
        .headers(headers.clone())
        .header(RANGE, format!("bytes={start}-{end}"))
        .send()
        .await?;
    if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT && !resp.status().is_success() {
        bail!("Remote server returned HTTP {} for Range bytes={start}-{end}", resp.status());
    }
    Ok(resp.bytes().await?.to_vec())
}

/// Inspects a remote ZIP archive using only 2 small HTTP Range requests (never downloads the full ZIP!).
pub async fn inspect_remote_zip(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<RemoteZipManifest> {
    let parsed = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let hdrs = build_header_map(raw_headers);

    let info = probe_target(client, parsed.as_str(), &hdrs).await?;
    if !info.supports_ranges {
        bail!("Remote server does not support HTTP Range requests (required for Remote ZIP browsing)");
    }
    if info.total_size < 22 {
        bail!("Remote file is too small ({} bytes) to be a ZIP archive", info.total_size);
    }

    let tail_len = info.total_size.min(65_557);
    let tail_start = info.total_size - tail_len;
    let tail_bytes = fetch_range_bytes(client, parsed.as_str(), &hdrs, tail_start, info.total_size - 1).await?;

    let eocd = locate_eocd(&tail_bytes)?;
    let (cd_offset, cd_size) = if let Some(z64_off) = eocd.zip64_eocd_offset {
        let z64_end = (z64_off + 55).min(info.total_size - 1);
        let z64_bytes = fetch_range_bytes(client, parsed.as_str(), &hdrs, z64_off, z64_end).await?;
        parse_zip64_eocd(&z64_bytes)?
    } else {
        (eocd.cd_offset, eocd.cd_size)
    };

    if cd_size == 0 || cd_size > MAX_CD_BYTES || cd_offset + cd_size > info.total_size {
        bail!("Invalid or oversized ZIP Central Directory ({cd_size} bytes)");
    }

    let cd_bytes = fetch_range_bytes(client, parsed.as_str(), &hdrs, cd_offset, cd_offset + cd_size - 1).await?;
    let entries = parse_central_directory(&cd_bytes)?;
    let total_uncompressed: u64 = entries.iter().map(|e| e.uncompressed_size).sum();

    let archive_name = info
        .cd_name
        .or_else(|| {
            parsed
                .path_segments()
                .and_then(|s| s.last())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
        })
        .unwrap_or_else(|| "remote_archive.zip".into());

    Ok(RemoteZipManifest {
        url: parsed.to_string(),
        archive_name,
        archive_size: info.total_size,
        entry_count: entries.len(),
        total_uncompressed,
        entries,
    })
}

/// Decompresses a single ZIP entry's raw payload (`0=Store`, `8=Deflate`) and verifies its CRC-32.
pub fn decompress_and_verify_entry(
    payload: &[u8],
    method: u16,
    expected_crc32: u32,
    max_uncompressed: u64,
) -> Result<Vec<u8>> {
    let out = match method {
        0 => payload.to_vec(),
        8 => {
            let mut dec = DeflateDecoder::new(payload).take(max_uncompressed.saturating_add(1));
            let mut buf = Vec::new();
            dec.read_to_end(&mut buf)
                .context("Deflate decompression failed")?;
            if buf.len() as u64 > max_uncompressed {
                bail!("ZIP entry exceeded safety decompression limit");
            }
            buf
        }
        other => bail!("Unsupported ZIP compression method ({other}); only Store and Deflate are supported for partial pulling"),
    };

    let actual_crc = crc32fast::hash(&out);
    if actual_crc != expected_crc32 {
        bail!("CRC-32 mismatch (expected {expected_crc32:08x}, got {actual_crc:08x})");
    }
    Ok(out)
}

/// Downloads ONLY the exact byte ranges of the selected entries from a remote ZIP, inflates & CRC-verifies them.
pub async fn extract_remote_zip_entries(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    archive_name: &str,
    archive_size: u64,
    dest_base_dir: &Path,
    entries: &[RemoteZipEntry],
    allow_lan: bool,
) -> Result<Vec<RemoteZipExtractResult>> {
    let parsed = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let hdrs = build_header_map(raw_headers);

    let folder_stem = sanitize_filename_stem(
        Path::new(archive_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("remote_zip"),
    );
    let root_out = strip_verbatim_prefix(dest_base_dir).join(folder_stem);
    std::fs::create_dir_all(&root_out)?;

    let mut results = Vec::new();
    for entry in entries {
        if entry.encrypted {
            bail!("Entry '{}' is encrypted; download the full archive to decrypt via DPAPI Archive Vault", entry.path);
        }
        if entry.uncompressed_size > MAX_SINGLE_ENTRY_UNCOMPRESSED {
            bail!("Entry '{}' exceeds 4 GB partial-extract limit", entry.path);
        }

        let safe_rel = sanitize_zip_entry_path(&entry.path)?;
        // Fetch local file header + compressed payload in a single Range GET (generous +1024 bytes for LFH extra fields)
        let fetch_start = entry.local_header_offset;
        let fetch_end = (fetch_start + 30 + entry.path.len() as u64 + 1024 + entry.compressed_size)
            .min(archive_size.saturating_sub(1));
        let mut raw_buf = fetch_range_bytes(client, parsed.as_str(), &hdrs, fetch_start, fetch_end).await?;

        if raw_buf.len() < 30 || read_u32_le(&raw_buf, 0) != Some(LOCAL_HEADER_SIG) {
            bail!("Invalid ZIP local file header for '{}'", entry.path);
        }
        let lfh_name_len = read_u16_le(&raw_buf, 26).unwrap_or(0) as usize;
        let lfh_extra_len = read_u16_le(&raw_buf, 28).unwrap_or(0) as usize;
        let data_start = 30 + lfh_name_len + lfh_extra_len;
        let data_end = data_start + entry.compressed_size as usize;

        // If LFH extra field was unusually large (>1024 bytes), top up the remaining bytes cleanly
        if data_end > raw_buf.len() {
            let exact_end = (fetch_start + data_end as u64 - 1).min(archive_size.saturating_sub(1));
            raw_buf = fetch_range_bytes(client, parsed.as_str(), &hdrs, fetch_start, exact_end).await?;
        }
        if data_end > raw_buf.len() {
            bail!("Truncated compressed data for '{}'", entry.path);
        }

        let payload = &raw_buf[data_start..data_end];
        let max_allowed = entry.uncompressed_size.max(1024 * 1024).saturating_add(1024 * 1024);
        let decoded = decompress_and_verify_entry(payload, entry.method, entry.crc32, max_allowed)?;

        let out_file = root_out.join(&safe_rel);
        if let Some(parent) = out_file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&out_file, &decoded)?;
        apply_mark_of_the_web(&out_file, parsed.as_str());

        results.push(RemoteZipExtractResult {
            entry_path: entry.path.clone(),
            saved_path: out_file.to_string_lossy().to_string(),
            bytes_written: decoded.len() as u64,
            crc_verified: true,
        });
    }

    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn build_minimal_zip(entries: &[(&str, &[u8], u16)]) -> Vec<u8> {
        let mut zip = Vec::new();
        let mut cd = Vec::new();

        for &(name, content, method) in entries {
            let lfh_off = zip.len() as u32;
            let crc = crc32fast::hash(content);
            let payload = if method == 8 {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(content).unwrap();
                enc.finish().unwrap()
            } else {
                content.to_vec()
            };

            // Local file header
            zip.extend_from_slice(&LOCAL_HEADER_SIG.to_le_bytes());
            zip.extend_from_slice(&20u16.to_le_bytes()); // version
            zip.extend_from_slice(&0u16.to_le_bytes());  // flags
            zip.extend_from_slice(&method.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());  // time
            zip.extend_from_slice(&0u16.to_le_bytes());  // date
            zip.extend_from_slice(&crc.to_le_bytes());
            zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(content.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());  // extra len
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(&payload);

            // Central directory header
            cd.extend_from_slice(&CD_HEADER_SIG.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lfh_off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }

        let cd_off = zip.len() as u32;
        let cd_size = cd.len() as u32;
        zip.extend_from_slice(&cd);

        // EOCD
        zip.extend_from_slice(&EOCD_SIG.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_off.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    #[test]
    fn test_parse_zip_eocd_cd_and_deflate_crc() {
        let big_text = "HyperPull Turbo Remote ZIP Partial Pull!\n".repeat(40);
        let blob = build_minimal_zip(&[
            ("notes/readme.txt", b"Hello Stored Entry!", 0),
            ("data/report.txt", big_text.as_bytes(), 8),
        ]);

        let eocd = locate_eocd(&blob).unwrap();
        let cd = &blob[eocd.cd_offset as usize..(eocd.cd_offset + eocd.cd_size) as usize];
        let entries = parse_central_directory(cd).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "notes/readme.txt");
        assert_eq!(entries[0].method, 0);
        assert_eq!(entries[1].path, "data/report.txt");
        assert_eq!(entries[1].method, 8);

        for (entry, expected) in [(&entries[0], &b"Hello Stored Entry!"[..]), (&entries[1], big_text.as_bytes())] {
            let lfh = entry.local_header_offset as usize;
            let nlen = read_u16_le(&blob, lfh + 26).unwrap() as usize;
            let elen = read_u16_le(&blob, lfh + 28).unwrap() as usize;
            let dstart = lfh + 30 + nlen + elen;
            let payload = &blob[dstart..dstart + entry.compressed_size as usize];
            let dec = decompress_and_verify_entry(payload, entry.method, entry.crc32, 1024 * 1024).unwrap();
            assert_eq!(dec, expected);
        }
    }

    #[test]
    fn test_sanitize_zip_entry_path_blocks_zip_slip() {
        assert!(sanitize_zip_entry_path("../../Windows/evil.dll").is_err());
        assert!(sanitize_zip_entry_path("/etc/passwd").is_err());
        assert!(sanitize_zip_entry_path("C:\\Users\\bad.exe").is_err());
        assert!(sanitize_zip_entry_path("\\\\server\\share\\x.bin").is_err());
        let ok = sanitize_zip_entry_path("assets/models/car.glb").unwrap();
        assert_eq!(ok, PathBuf::from("assets").join("models").join("car.glb"));
    }
}
