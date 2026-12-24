use crate::engine::DownloadJob;
use crate::media_convert::convert_ts_to_mp4;
use crate::security::{strip_verbatim_prefix, validate_url_ssrf};
use anyhow::{anyhow, bail, Context, Result};
use futures_util::stream::{self, StreamExt};
use reqwest::header::HeaderMap;
use reqwest::Client;
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use url::Url;

// ==============================================================================
// PURE-RUST FIPS 197 AES-128-CBC DECRYPTOR (ZERO EXTERNAL CRATES!)
// ==============================================================================
const SBOX: [u8; 256] = [
    0x63,0x7c,0x77,0x7b,0xf2,0x6b,0x6f,0xc5,0x30,0x01,0x67,0x2b,0xfe,0xd7,0xab,0x76,
    0xca,0x82,0xc9,0x7d,0xfa,0x59,0x47,0xf0,0xad,0xd4,0xa2,0xaf,0x9c,0xa4,0x72,0xc0,
    0xb7,0xfd,0x93,0x26,0x36,0x3f,0xf7,0xcc,0x34,0xa5,0xe5,0xf1,0x71,0xd8,0x31,0x15,
    0x04,0xc7,0x23,0xc3,0x18,0x96,0x05,0x9a,0x07,0x12,0x80,0xe2,0xeb,0x27,0xb2,0x75,
    0x09,0x83,0x2c,0x1a,0x1b,0x6e,0x5a,0xa0,0x52,0x3b,0xd6,0xb3,0x29,0xe3,0x2f,0x84,
    0x53,0xd1,0x00,0xed,0x20,0xfc,0xb1,0x5b,0x6a,0xcb,0xbe,0x39,0x4a,0x4c,0x58,0xcf,
    0xd0,0xef,0xaa,0xfb,0x43,0x4d,0x33,0x85,0x45,0xf9,0x02,0x7f,0x50,0x3c,0x9f,0xa8,
    0x51,0xa3,0x40,0x8f,0x92,0x9d,0x38,0xf5,0xbc,0xb6,0xda,0x21,0x10,0xff,0xf3,0xd2,
    0xcd,0x0c,0x13,0xec,0x5f,0x97,0x44,0x17,0xc4,0xa7,0x7e,0x3d,0x64,0x5d,0x19,0x73,
    0x60,0x81,0x4f,0xdc,0x22,0x2a,0x90,0x88,0x46,0xee,0xb8,0x14,0xde,0x5e,0x0b,0xdb,
    0xe0,0x32,0x3a,0x0a,0x49,0x06,0x24,0x5c,0xc2,0xd3,0xac,0x62,0x91,0x95,0xe4,0x79,
    0xe7,0xc8,0x37,0x6d,0x8d,0xd5,0x4e,0xa9,0x6c,0x56,0xf4,0xea,0x65,0x7a,0xae,0x08,
    0xba,0x78,0x25,0x2e,0x1c,0xa6,0xb4,0xc6,0xe8,0xdd,0x74,0x1f,0x4b,0xbd,0x8b,0x8a,
    0x70,0x3e,0xb5,0x66,0x48,0x03,0xf6,0x0e,0x61,0x35,0x57,0xb9,0x86,0xc1,0x1d,0x9e,
    0xe1,0xf8,0x98,0x11,0x69,0xd9,0x8e,0x94,0x9b,0x1e,0x87,0xe9,0xce,0x55,0x28,0xdf,
    0x8c,0xa1,0x89,0x0d,0xbf,0xe6,0x42,0x68,0x41,0x99,0x2d,0x0f,0xb0,0x54,0xbb,0x16,
];

const INV_SBOX: [u8; 256] = [
    0x52,0x09,0x6a,0xd5,0x30,0x36,0xa5,0x38,0xbf,0x40,0xa3,0x9e,0x81,0xf3,0xd7,0xfb,
    0x7c,0xe3,0x39,0x82,0x9b,0x2f,0xff,0x87,0x34,0x8e,0x43,0x44,0xc4,0xde,0xe9,0xcb,
    0x54,0x7b,0x94,0x32,0xa6,0xc2,0x23,0x3d,0xee,0x4c,0x95,0x0b,0x42,0xfa,0xc3,0x4e,
    0x08,0x2e,0xa1,0x66,0x28,0xd9,0x24,0xb2,0x76,0x5b,0xa2,0x49,0x6d,0x8b,0xd1,0x25,
    0x72,0xf8,0xf6,0x64,0x86,0x68,0x98,0x16,0xd4,0xa4,0x5c,0xcc,0x5d,0x65,0xb6,0x92,
    0x6c,0x70,0x48,0x50,0xfd,0xed,0xb9,0xda,0x5e,0x15,0x46,0x57,0xa7,0x8d,0x9d,0x84,
    0x90,0xd8,0xab,0x00,0x8c,0xbc,0xd3,0x0a,0xf7,0xe4,0x58,0x05,0xb8,0xb3,0x45,0x06,
    0xd0,0x2c,0x1e,0x8f,0xca,0x3f,0x0f,0x02,0xc1,0xaf,0xbd,0x03,0x01,0x13,0x8a,0x6b,
    0x3a,0x91,0x11,0x41,0x4f,0x67,0xdc,0xea,0x97,0xf2,0xcf,0xce,0xf0,0xb4,0xe6,0x73,
    0x96,0xac,0x74,0x22,0xe7,0xad,0x35,0x85,0xe2,0xf9,0x37,0xe8,0x1c,0x75,0xdf,0x6e,
    0x47,0xf1,0x1a,0x71,0x1d,0x29,0xc5,0x89,0x6f,0xb7,0x62,0x0e,0xaa,0x18,0xbe,0x1b,
    0xfc,0x56,0x3e,0x4b,0xc6,0xd2,0x79,0x20,0x9a,0xdb,0xc0,0xfe,0x78,0xcd,0x5a,0xf4,
    0x1f,0xdd,0xa8,0x33,0x88,0x07,0xc7,0x31,0xb1,0x12,0x10,0x59,0x27,0x80,0xec,0x5f,
    0x60,0x51,0x7f,0xa9,0x19,0xb5,0x4a,0x0d,0x2d,0xe5,0x7a,0x9f,0x93,0xc9,0x9c,0xef,
    0xa0,0xe0,0x3b,0x4d,0xae,0x2a,0xf5,0xb0,0xc8,0xeb,0xbb,0x3c,0x83,0x53,0x99,0x61,
    0x17,0x2b,0x04,0x7e,0xba,0x77,0xd6,0x26,0xe1,0x69,0x14,0x63,0x55,0x21,0x0c,0x7d,
];

const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

fn aes128_expand_key(key: &[u8; 16]) -> [[u8; 16]; 11] {
    let mut w = [[0u8; 4]; 44];
    for i in 0..4 {
        w[i] = [key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]];
    }
    for i in 4..44 {
        let mut temp = w[i - 1];
        if i % 4 == 0 {
            temp = [
                SBOX[temp[1] as usize] ^ RCON[(i / 4) - 1],
                SBOX[temp[2] as usize],
                SBOX[temp[3] as usize],
                SBOX[temp[0] as usize],
            ];
        }
        w[i] = [
            w[i - 4][0] ^ temp[0],
            w[i - 4][1] ^ temp[1],
            w[i - 4][2] ^ temp[2],
            w[i - 4][3] ^ temp[3],
        ];
    }
    let mut rk = [[0u8; 16]; 11];
    for r in 0..11 {
        for c in 0..4 {
            rk[r][c * 4..c * 4 + 4].copy_from_slice(&w[r * 4 + c]);
        }
    }
    rk
}

fn aes128_decrypt_block(rk: &[[u8; 16]; 11], input: &[u8; 16]) -> [u8; 16] {
    let mut s = *input;
    // Initial AddRoundKey(10)
    for i in 0..16 {
        s[i] ^= rk[10][i];
    }

    for round in (1..10).rev() {
        // InvShiftRows (column-major layout: col c, row r -> index c*4 + r)
        let t1 = s[13]; s[13] = s[9]; s[9] = s[5]; s[5] = s[1]; s[1] = t1;
        let t2a = s[2]; let t2b = s[6]; s[2] = s[10]; s[6] = s[14]; s[10] = t2a; s[14] = t2b;
        let t3 = s[3]; s[3] = s[7]; s[7] = s[11]; s[11] = s[15]; s[15] = t3;

        // InvSubBytes
        for b in &mut s {
            *b = INV_SBOX[*b as usize];
        }

        // AddRoundKey
        for i in 0..16 {
            s[i] ^= rk[round][i];
        }

        // InvMixColumns
        for c in 0..4 {
            let idx = c * 4;
            let (s0, s1, s2, s3) = (s[idx], s[idx + 1], s[idx + 2], s[idx + 3]);
            s[idx] = gf_mul(0x0e, s0) ^ gf_mul(0x0b, s1) ^ gf_mul(0x0d, s2) ^ gf_mul(0x09, s3);
            s[idx + 1] = gf_mul(0x09, s0) ^ gf_mul(0x0e, s1) ^ gf_mul(0x0b, s2) ^ gf_mul(0x0d, s3);
            s[idx + 2] = gf_mul(0x0d, s0) ^ gf_mul(0x09, s1) ^ gf_mul(0x0e, s2) ^ gf_mul(0x0b, s3);
            s[idx + 3] = gf_mul(0x0b, s0) ^ gf_mul(0x0d, s1) ^ gf_mul(0x09, s2) ^ gf_mul(0x0e, s3);
        }
    }

    // Final round (no InvMixColumns)
    let t1 = s[13]; s[13] = s[9]; s[9] = s[5]; s[5] = s[1]; s[1] = t1;
    let t2a = s[2]; let t2b = s[6]; s[2] = s[10]; s[6] = s[14]; s[10] = t2a; s[14] = t2b;
    let t3 = s[3]; s[3] = s[7]; s[7] = s[11]; s[11] = s[15]; s[15] = t3;
    for b in &mut s {
        *b = INV_SBOX[*b as usize];
    }
    for i in 0..16 {
        s[i] ^= rk[0][i];
    }
    s
}

/// Decrypts an AES-128-CBC encrypted HLS media segment and removes PKCS#7 padding.
pub fn aes128_cbc_decrypt(key: &[u8; 16], iv: &[u8; 16], ciphertext: &[u8]) -> Result<Vec<u8>> {
    if ciphertext.is_empty() || ciphertext.len() % 16 != 0 {
        bail!("AES-128-CBC ciphertext length ({}) must be a non-zero multiple of 16", ciphertext.len());
    }
    let rk = aes128_expand_key(key);
    let mut out = Vec::with_capacity(ciphertext.len());
    let mut prev = *iv;

    for chunk in ciphertext.chunks_exact(16) {
        let mut blk = [0u8; 16];
        blk.copy_from_slice(chunk);
        let mut dec = aes128_decrypt_block(&rk, &blk);
        for i in 0..16 {
            dec[i] ^= prev[i];
        }
        out.extend_from_slice(&dec);
        prev = blk;
    }

    // Strip valid PKCS#7 padding (1..=16)
    if let Some(&pad) = out.last() {
        let pad_len = pad as usize;
        if (1..=16).contains(&pad_len)
            && out.len() >= pad_len
            && out[out.len() - pad_len..].iter().all(|&b| b == pad)
        {
            out.truncate(out.len() - pad_len);
        }
    }
    Ok(out)
}

// ==============================================================================
// HLS PLAYLIST & AES-128 KEY PARSING (RFC 8216)
// ==============================================================================
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsKeySpec {
    pub uri: String,
    pub explicit_iv: Option<[u8; 16]>,
}

#[derive(Debug, Clone)]
pub struct HlsSegmentSpec {
    pub seq: u64,
    pub url: Url,
    pub duration_secs: f64,
    pub key: Option<HlsKeySpec>,
}

#[derive(Debug, Clone)]
pub struct ParsedHlsMediaPlaylist {
    #[allow(dead_code)]
    pub media_sequence: u64,
    pub target_duration: u64,
    pub is_live: bool,
    pub init_map_url: Option<Url>,
    pub segments: Vec<HlsSegmentSpec>,
}

pub fn sequence_to_iv(seq: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..16].copy_from_slice(&seq.to_be_bytes());
    iv
}

fn parse_hls_hex_iv(raw: &str) -> Option<[u8; 16]> {
    let stripped = raw
        .trim()
        .trim_matches('"')
        .strip_prefix("0x")
        .or_else(|| raw.trim().trim_matches('"').strip_prefix("0X"))
        .unwrap_or(raw.trim().trim_matches('"'));
    let padded = if stripped.len() < 32 {
        format!("{:0>32}", stripped)
    } else {
        stripped[stripped.len() - 32..].to_string()
    };
    let bytes = hex::decode(padded).ok()?;
    if bytes.len() == 16 {
        let mut arr = [0u8; 16];
        arr.copy_from_slice(&bytes);
        Some(arr)
    } else {
        None
    }
}

/// Parses `#EXT-X-KEY:METHOD=...,URI="...",IV=0x...` attributes safely (handles commas inside quoted URIs).
pub fn parse_ext_x_key(base: &Url, attrs: &str) -> Option<Option<HlsKeySpec>> {
    let mut method = String::new();
    let mut uri = String::new();
    let mut iv: Option<[u8; 16]> = None;

    let mut cur = attrs.trim();
    while !cur.is_empty() {
        let Some(eq) = cur.find('=') else { break; };
        let k = cur[..eq].trim().to_ascii_uppercase();
        cur = &cur[eq + 1..];
        let val = if let Some(rest) = cur.strip_prefix('"') {
            let end_q = rest.find('"').unwrap_or(rest.len());
            let v = &rest[..end_q];
            cur = rest.get(end_q + 1..).unwrap_or("").trim_start_matches(',').trim();
            v
        } else {
            let end_c = cur.find(',').unwrap_or(cur.len());
            let v = cur[..end_c].trim();
            cur = cur.get(end_c..).unwrap_or("").trim_start_matches(',').trim();
            v
        };

        match k.as_str() {
            "METHOD" => method = val.to_ascii_uppercase(),
            "URI" => uri = val.to_string(),
            "IV" => iv = parse_hls_hex_iv(val),
            _ => {}
        }
    }

    if method == "NONE" {
        return Some(None);
    }
    if method == "AES-128" && !uri.is_empty() {
        if let Ok(resolved) = base.join(&uri) {
            return Some(Some(HlsKeySpec {
                uri: resolved.to_string(),
                explicit_iv: iv,
            }));
        }
    }
    None
}

pub fn parse_hls_media_playlist(base: &Url, body: &str) -> ParsedHlsMediaPlaylist {
    let mut media_sequence = 0u64;
    let mut target_duration = 6u64;
    let mut has_endlist = false;
    let mut init_map_url = None;
    let mut current_key: Option<HlsKeySpec> = None;
    let mut pending_dur = 0.0f64;
    let mut segments = Vec::new();
    let mut seq_offset = 0u64;

    for raw_line in body.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            media_sequence = rest.trim().parse::<u64>().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target_duration = rest.trim().parse::<u64>().unwrap_or(6).max(1);
        } else if line.starts_with("#EXT-X-ENDLIST") {
            has_endlist = true;
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            for part in rest.split(',') {
                if let Some(raw_uri) = part.trim().strip_prefix("URI=") {
                    let clean = raw_uri.trim_matches('"');
                    if let Ok(u) = base.join(clean) {
                        init_map_url = Some(u);
                    }
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            if let Some(parsed_key) = parse_ext_x_key(base, rest) {
                current_key = parsed_key;
            }
        } else if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let dur_part = rest.split(',').next().unwrap_or("0").trim();
            pending_dur = dur_part.parse::<f64>().unwrap_or(0.0);
        } else if !line.starts_with('#') {
            if let Ok(seg_url) = base.join(line) {
                segments.push(HlsSegmentSpec {
                    seq: media_sequence + seq_offset,
                    url: seg_url,
                    duration_secs: pending_dur,
                    key: current_key.clone(),
                });
                seq_offset += 1;
                pending_dur = 0.0;
            }
        }
    }

    ParsedHlsMediaPlaylist {
        media_sequence,
        target_duration,
        is_live: !has_endlist,
        init_map_url,
        segments,
    }
}

async fn resolve_aes_key(
    client: &Client,
    headers: &HeaderMap,
    key_uri: &str,
    allow_lan: bool,
    cache: &tokio::sync::Mutex<HashMap<String, [u8; 16]>>,
) -> Result<[u8; 16]> {
    {
        let guard = cache.lock().await;
        if let Some(&k) = guard.get(key_uri) {
            return Ok(k);
        }
    }
    let validated = validate_url_ssrf(key_uri, allow_lan).await?;
    let bytes = client
        .get(validated.as_str())
        .headers(headers.clone())
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    if bytes.len() != 16 {
        bail!("HLS AES-128 key must be exactly 16 bytes (got {})", bytes.len());
    }
    let mut arr = [0u8; 16];
    arr.copy_from_slice(&bytes);
    cache.lock().await.insert(key_uri.to_string(), arr);
    Ok(arr)
}

// ==============================================================================
// VOD PARALLEL + AES-128 HLS DOWNLOADER & LIVE STREAM DVR RECORDER
// ==============================================================================
pub async fn download_hls_stream(
    client: &Client,
    playlist_url: &str,
    headers: &HeaderMap,
    output_mp4: &Path,
    concurrency: usize,
    allow_lan: bool,
    auto_compress_ts: bool,
    job: Arc<DownloadJob>,
) -> Result<PathBuf> {
    let base = validate_url_ssrf(playlist_url, allow_lan).await?;
    let body = client
        .get(base.as_str())
        .headers(headers.clone())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    if body.contains("#EXT-X-STREAM-INF") {
        if let Some(best_variant) = pick_highest_bandwidth_variant(&base, &body) {
            return Box::pin(download_hls_stream(
                client,
                best_variant.as_str(),
                headers,
                output_mp4,
                concurrency,
                allow_lan,
                auto_compress_ts,
                job,
            ))
            .await;
        }
    }

    let parsed = parse_hls_media_playlist(&base, &body);
    if parsed.segments.is_empty() {
        return Err(anyhow!("No media segments found in HLS playlist"));
    }

    // LIVE STREAM DVR MODE (No #EXT-X-ENDLIST -> continuously record until user clicks Stop & Save MP4!)
    if parsed.is_live {
        return record_live_hls_dvr(
            client,
            &base,
            parsed,
            headers,
            output_mp4,
            allow_lan,
            auto_compress_ts,
            job,
        )
        .await;
    }

    // VOD MODE (Parallel segment download + transparent AES-128 decryption)
    let has_aes = parsed.segments.iter().any(|s| s.key.is_some());
    let parts_dir = output_mp4.with_extension("hls_parts");
    std::fs::create_dir_all(&parts_dir).context("Failed to create HLS parts directory")?;

    let mut work_items: Vec<(usize, HlsSegmentSpec)> = Vec::new();
    let mut idx_counter = 0usize;
    if let Some(iu) = parsed.init_map_url {
        work_items.push((
            idx_counter,
            HlsSegmentSpec {
                seq: 0,
                url: iu,
                duration_secs: 0.0,
                key: None,
            },
        ));
        idx_counter += 1;
    }
    for s in parsed.segments {
        work_items.push((idx_counter, s));
        idx_counter += 1;
    }

    let total_segs = work_items.len();
    job.total_bytes.store(total_segs as u64, Ordering::Relaxed);
    {
        *job.status.lock() = "Downloading".into();
        if has_aes {
            *job.media_type.lock() = "HLS AES-128".into();
            *job.detail.lock() = format!(
                "Downloading & decrypting {total_segs} AES-128 HLS segments in parallel..."
            );
        }
    }

    let key_cache = Arc::new(tokio::sync::Mutex::new(HashMap::<String, [u8; 16]>::new()));
    let c_clone = client.clone();
    let h_clone = headers.clone();
    let dir_clone = parts_dir.clone();
    let j_clone = job.clone();

    let results: Vec<Result<()>> = stream::iter(work_items.into_iter().map(move |(idx, seg_spec)| {
        let c = c_clone.clone();
        let h = h_clone.clone();
        let p_dir = dir_clone.clone();
        let j = j_clone.clone();
        let kc = key_cache.clone();

        async move {
            if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                return Ok(());
            }
            let seg_path = p_dir.join(format!("seg_{idx:06}.part"));
            if seg_path.exists() && std::fs::metadata(&seg_path).map(|m| m.len() > 0).unwrap_or(false) {
                j.downloaded_bytes.fetch_add(1, Ordering::Relaxed);
                return Ok(());
            }

            let aes_key_opt = if let Some(ref kspec) = seg_spec.key {
                let kbytes = resolve_aes_key(&c, &h, &kspec.uri, allow_lan, &kc).await?;
                let iv = kspec.explicit_iv.unwrap_or_else(|| sequence_to_iv(seg_spec.seq));
                Some((kbytes, iv))
            } else {
                None
            };

            let mut attempt = 0u32;
            loop {
                if j.pause_flag.load(Ordering::Acquire) || j.cancel_flag.load(Ordering::Acquire) {
                    return Ok(());
                }
                match c.get(seg_spec.url.clone()).headers(h.clone()).send().await {
                    Ok(r) if r.status().is_success() => {
                        let raw_data = r.bytes().await?;
                        let byte_len = raw_data.len() as u64;
                        let final_bytes = if let Some((ref k, ref iv)) = aes_key_opt {
                            aes128_cbc_decrypt(k, iv, &raw_data)?
                        } else {
                            raw_data.to_vec()
                        };
                        let tmp_path = p_dir.join(format!("seg_{idx:06}.tmp"));
                        std::fs::write(&tmp_path, &final_bytes)?;
                        std::fs::rename(&tmp_path, &seg_path)?;
                        j.bytes_transferred_meter.fetch_add(byte_len, Ordering::Relaxed);
                        j.downloaded_bytes.fetch_add(1, Ordering::Relaxed);
                        return Ok(());
                    }
                    _ => {
                        attempt += 1;
                        if attempt > 5 {
                            return Err(anyhow!("Failed to fetch HLS segment {idx}"));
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
        *job.status.lock() = if auto_compress_ts {
            "Compressing MP4".into()
        } else {
            "Muxing".into()
        };
    }

    let joined_path = output_mp4.with_extension("hls_joined.ts");
    {
        let mut out = std::io::BufWriter::with_capacity(
            1024 * 1024,
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&joined_path)?,
        );
        for idx in 0..total_segs {
            let seg_path = parts_dir.join(format!("seg_{idx:06}.part"));
            let mut f = File::open(&seg_path)?;
            std::io::copy(&mut f, &mut out)?;
        }
        out.flush()?;
    }

    let _ = std::fs::remove_dir_all(&parts_dir);
    finalize_hls_to_mp4(&joined_path, output_mp4, auto_compress_ts, &job).await
}

async fn record_live_hls_dvr(
    client: &Client,
    playlist_url: &Url,
    initial: ParsedHlsMediaPlaylist,
    headers: &HeaderMap,
    output_mp4: &Path,
    allow_lan: bool,
    auto_compress_ts: bool,
    job: Arc<DownloadJob>,
) -> Result<PathBuf> {
    job.is_live_dvr.store(true, Ordering::Release);
    job.stop_dvr_flag.store(false, Ordering::Release);
    job.total_bytes.store(0, Ordering::Relaxed);
    job.downloaded_bytes.store(0, Ordering::Relaxed);
    {
        *job.media_type.lock() = "LIVE DVR".into();
        *job.status.lock() = "Recording LIVE".into();
        *job.detail.lock() = "Recording live HLS stream — click Stop & Save MP4 anytime...".into();
    }

    let dvr_path = output_mp4.with_extension("dvr.ts");
    let mut writer = std::io::BufWriter::with_capacity(
        512 * 1024,
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&dvr_path)?,
    );

    let key_cache = tokio::sync::Mutex::new(HashMap::<String, [u8; 16]>::new());
    let mut seen_urls: HashSet<String> = HashSet::new();
    let mut recorded_segs = 0u64;
    let mut recorded_secs = 0.0f64;
    let mut init_written = false;
    let mut current_pl = initial;

    loop {
        if !init_written {
            if let Some(ref map_url) = current_pl.init_map_url {
                if let Ok(resp) = client.get(map_url.clone()).headers(headers.clone()).send().await {
                    if resp.status().is_success() {
                        if let Ok(b) = resp.bytes().await {
                            writer.write_all(&b)?;
                            job.downloaded_bytes.fetch_add(b.len() as u64, Ordering::Relaxed);
                            job.bytes_transferred_meter.fetch_add(b.len() as u64, Ordering::Relaxed);
                            init_written = true;
                        }
                    }
                }
            } else {
                init_written = true;
            }
        }

        for seg in &current_pl.segments {
            if job.cancel_flag.load(Ordering::Acquire)
                || job.stop_dvr_flag.load(Ordering::Acquire)
                || job.pause_flag.load(Ordering::Acquire)
            {
                break;
            }
            let u_key = seg.url.to_string();
            if !seen_urls.insert(u_key) {
                continue;
            }

            let aes_key_opt = if let Some(ref kspec) = seg.key {
                if let Ok(kbytes) = resolve_aes_key(client, headers, &kspec.uri, allow_lan, &key_cache).await {
                    let iv = kspec.explicit_iv.unwrap_or_else(|| sequence_to_iv(seg.seq));
                    Some((kbytes, iv))
                } else {
                    None
                }
            } else {
                None
            };

            if let Ok(resp) = client.get(seg.url.clone()).headers(headers.clone()).send().await {
                if resp.status().is_success() {
                    if let Ok(raw) = resp.bytes().await {
                        let chunk_bytes = if let Some((ref k, ref iv)) = aes_key_opt {
                            aes128_cbc_decrypt(k, iv, &raw).unwrap_or_else(|_| raw.to_vec())
                        } else {
                            raw.to_vec()
                        };
                        writer.write_all(&chunk_bytes)?;
                        let n = chunk_bytes.len() as u64;
                        recorded_segs += 1;
                        recorded_secs += seg.duration_secs.max(1.0);
                        job.downloaded_bytes.fetch_add(n, Ordering::Relaxed);
                        job.bytes_transferred_meter.fetch_add(n, Ordering::Relaxed);
                        let mins = (recorded_secs as u64) / 60;
                        let secs = (recorded_secs as u64) % 60;
                        *job.detail.lock() = format!(
                            "LIVE DVR • {recorded_segs} segments • {mins:02}:{secs:02} recorded — click Stop & Save MP4 anytime"
                        );
                    }
                }
            }
        }
        writer.flush()?;

        if job.cancel_flag.load(Ordering::Acquire) {
            drop(writer);
            let _ = std::fs::remove_file(&dvr_path);
            job.is_live_dvr.store(false, Ordering::Release);
            return Err(anyhow!("Cancelled"));
        }
        if job.stop_dvr_flag.load(Ordering::Acquire) || job.pause_flag.load(Ordering::Acquire) || !current_pl.is_live {
            break;
        }

        let poll_secs = (current_pl.target_duration / 2).clamp(2, 5);
        for _ in 0..(poll_secs * 4) {
            if job.stop_dvr_flag.load(Ordering::Acquire)
                || job.cancel_flag.load(Ordering::Acquire)
                || job.pause_flag.load(Ordering::Acquire)
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }

        if job.stop_dvr_flag.load(Ordering::Acquire)
            || job.cancel_flag.load(Ordering::Acquire)
            || job.pause_flag.load(Ordering::Acquire)
        {
            break;
        }

        match client.get(playlist_url.as_str()).headers(headers.clone()).send().await {
            Ok(r) if r.status().is_success() => {
                if let Ok(txt) = r.text().await {
                    current_pl = parse_hls_media_playlist(playlist_url, &txt);
                }
            }
            _ => {
                // Stream went offline: save whatever we already recorded cleanly!
                break;
            }
        }
    }

    drop(writer);
    job.is_live_dvr.store(false, Ordering::Release);
    job.pause_flag.store(false, Ordering::Release);

    if recorded_segs == 0 {
        let _ = std::fs::remove_file(&dvr_path);
        return Err(anyhow!("No live segments were recorded before stopping"));
    }

    {
        *job.status.lock() = "Muxing".into();
        *job.detail.lock() = format!("Finalizing LIVE DVR ({recorded_segs} segments) to MP4...");
    }
    finalize_hls_to_mp4(&dvr_path, output_mp4, auto_compress_ts, &job).await
}

async fn finalize_hls_to_mp4(
    joined_path: &Path,
    output_mp4: &Path,
    auto_compress_ts: bool,
    job: &Arc<DownloadJob>,
) -> Result<PathBuf> {
    let clean_out = strip_verbatim_prefix(output_mp4);
    let want_raw_ts = clean_out
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("ts"))
        .unwrap_or(false);
    let final_path = if want_raw_ts {
        let _ = std::fs::remove_file(&clean_out);
        if std::fs::rename(joined_path, &clean_out).is_ok() {
            clean_out
        } else {
            std::fs::copy(joined_path, &clean_out)?;
            let _ = std::fs::remove_file(joined_path);
            clean_out
        }
    } else {
        match convert_ts_to_mp4(joined_path, &clean_out, auto_compress_ts).await {
        Ok(mp4_path) => {
            let _ = std::fs::remove_file(joined_path);
            mp4_path
        }
        Err(_) => {
            let fallback = clean_out.with_extension("ts");
            let _ = std::fs::rename(joined_path, &fallback);
            fallback
        }
    }
    };

    if let Ok(meta) = std::fs::metadata(&final_path) {
        job.total_bytes.store(meta.len(), Ordering::Relaxed);
        job.downloaded_bytes.store(meta.len(), Ordering::Relaxed);
    }
    Ok(final_path)
}

fn pick_highest_bandwidth_variant(base: &Url, body: &str) -> Option<Url> {
    let mut best_bw = 0u64;
    let mut best_url = None;
    let mut lines = body.lines().peekable();

    while let Some(line) = lines.next() {
        if line.starts_with("#EXT-X-STREAM-INF") {
            let bw = line
                .split(',')
                .find_map(|kv| kv.trim().strip_prefix("BANDWIDTH="))
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
            if let Some(next_line) = lines.next() {
                if bw >= best_bw {
                    if let Ok(u) = base.join(next_line.trim()) {
                        best_bw = bw;
                        best_url = Some(u);
                    }
                }
            }
        }
    }
    best_url
}

/// Lists all HLS master-playlist variants so the user can choose any exact resolution/bitrate.
pub async fn probe_hls_variants(
    client: &Client,
    playlist_url: &str,
    headers: &HeaderMap,
    allow_lan: bool,
) -> Result<Vec<crate::extractor::DiscoveredFormat>> {
    let base = validate_url_ssrf(playlist_url, allow_lan).await?;
    let body = client
        .get(base.as_str())
        .headers(headers.clone())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;

    let mut variants = Vec::new();
    let mut lines = body.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let mut bw = 0u64;
            let mut res = String::new();
            for kv in attrs.split(',') {
                let kv = kv.trim();
                if let Some(v) = kv.strip_prefix("BANDWIDTH=") {
                    bw = v.parse().unwrap_or(0);
                } else if let Some(v) = kv.strip_prefix("RESOLUTION=") {
                    res = v.to_string();
                }
            }
            if let Some(next_line) = lines.next() {
                if let Ok(u) = base.join(next_line.trim()) {
                    let mbps = bw as f64 / 1_000_000.0;
                    let res_lbl = if res.is_empty() { format!("{mbps:.1} Mbps") } else { res.clone() };
                    variants.push(crate::extractor::DiscoveredFormat {
                        format_id: "hls_variant".into(),
                        kind: "video".into(),
                        label: format!("HLS {res_lbl} • {mbps:.1} Mbps (MP4)"),
                        ext: "mp4".into(),
                        resolution: res_lbl,
                        fps: None,
                        vcodec: "HLS".into(),
                        acodec: "AAC".into(),
                        filesize: 0,
                        direct_url: Some(u.to_string()),
                        audio_url: None,
                        stream_headers: None,
                        output_format: "mp4".into(),
                    });
                }
            }
        }
    }

    if variants.is_empty() {
        let is_live = !body.contains("#EXT-X-ENDLIST");
        let is_aes = body.contains("METHOD=AES-128");
        let label = match (is_live, is_aes) {
            (true, true) => "LIVE HLS DVR (AES-128 Decrypted -> MP4)",
            (true, false) => "LIVE HLS Stream DVR (Record -> MP4)",
            (false, true) => "HLS Stream (AES-128 Decrypted -> MP4)",
            (false, false) => "HLS Stream (Auto -> Compact MP4)",
        };
        variants.push(crate::extractor::DiscoveredFormat {
            format_id: "hls_direct".into(),
            kind: "video".into(),
            label: label.into(),
            ext: "mp4".into(),
            resolution: if is_live { "LIVE DVR".into() } else { "Auto".into() },
            fps: None,
            vcodec: if is_aes { "HLS AES-128".into() } else { "HLS".into() },
            acodec: "AAC".into(),
            filesize: 0,
            direct_url: Some(playlist_url.to_string()),
            audio_url: None,
            stream_headers: None,
            output_format: "mp4".into(),
        });
    }
    Ok(variants)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_aes128_fips197_block_and_cbc_pkcs7() {
        // NIST FIPS 197 Appendix C.1 AES-128 test vector
        let key: [u8; 16] = [
            0x00,0x01,0x02,0x03,0x04,0x05,0x06,0x07,
            0x08,0x09,0x0a,0x0b,0x0c,0x0d,0x0e,0x0f,
        ];
        let expected_plain: [u8; 16] = [
            0x00,0x11,0x22,0x33,0x44,0x55,0x66,0x77,
            0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff,
        ];
        let cipher_block: [u8; 16] = [
            0x69,0xc4,0xe0,0xd8,0x6a,0x7b,0x04,0x30,
            0xd8,0xcd,0xb7,0x80,0x70,0xb4,0xc5,0x5a,
        ];
        let rk = aes128_expand_key(&key);
        assert_eq!(aes128_decrypt_block(&rk, &cipher_block), expected_plain);

        // CBC with zero IV -> should return exact plaintext (last byte 0xff is not valid PKCS#7 pad so untouched)
        let cbc_out = aes128_cbc_decrypt(&key, &[0u8; 16], &cipher_block).unwrap();
        assert_eq!(cbc_out, expected_plain);
    }

    #[test]
    fn test_parse_hls_key_and_sequence_iv() {
        let base = Url::parse("https://cdn.example.com/hls/master.m3u8").unwrap();
        let k1 = parse_ext_x_key(&base, "METHOD=AES-128,URI=\"keys/k1.key\",IV=0x0000000000000000000000000000002a")
            .unwrap()
            .unwrap();
        assert_eq!(k1.uri, "https://cdn.example.com/hls/keys/k1.key");
        assert_eq!(k1.explicit_iv.unwrap()[15], 0x2a);

        let k_none = parse_ext_x_key(&base, "METHOD=NONE").unwrap();
        assert!(k_none.is_none());

        let seq_iv = sequence_to_iv(42);
        assert_eq!(seq_iv[15], 42);
        assert_eq!(seq_iv[0], 0);
    }

    #[test]
    fn test_parse_hls_media_playlist_live_and_key_rotation() {
        let base = Url::parse("https://live.example.com/stream/index.m3u8").unwrap();
        let live_pl = r##"#EXTM3U
#EXT-X-VERSION:3
#EXT-X-TARGETDURATION:4
#EXT-X-MEDIA-SEQUENCE:100
#EXT-X-KEY:METHOD=AES-128,URI="key1.bin"
#EXTINF:4.0,
seg100.ts
#EXT-X-KEY:METHOD=AES-128,URI="key2.bin",IV=0x00000000000000000000000000000001
#EXTINF:4.0,
seg101.ts
"##;
        let parsed = parse_hls_media_playlist(&base, live_pl);
        assert!(parsed.is_live);
        assert_eq!(parsed.target_duration, 4);
        assert_eq!(parsed.segments.len(), 2);
        assert_eq!(parsed.segments[0].seq, 100);
        assert_eq!(parsed.segments[0].key.as_ref().unwrap().uri, "https://live.example.com/stream/key1.bin");
        assert!(parsed.segments[0].key.as_ref().unwrap().explicit_iv.is_none());
        assert_eq!(parsed.segments[1].seq, 101);
        assert_eq!(parsed.segments[1].key.as_ref().unwrap().uri, "https://live.example.com/stream/key2.bin");
        assert_eq!(parsed.segments[1].key.as_ref().unwrap().explicit_iv.unwrap()[15], 1);
    }
}
