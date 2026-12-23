use crate::engine::build_header_map;
use crate::security::validate_url_ssrf;
use anyhow::{anyhow, bail, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const MAX_METALINK_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetalinkMirror {
    pub url: String,
    pub priority: u32,
    pub location: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetalinkFile {
    pub filename: String,
    pub size: u64,
    pub expected_checksum: Option<String>,
    pub hashes: HashMap<String, String>,
    pub mirrors: Vec<MetalinkMirror>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetalinkManifest {
    pub source_url: String,
    pub version: String,
    pub files: Vec<MetalinkFile>,
}

fn normalize_hash_type(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().replace('-', "").as_str() {
        "sha512" => Some("sha512"),
        "sha256" => Some("sha256"),
        "sha1" => Some("sha1"),
        "md5" => Some("md5"),
        _ => None,
    }
}

fn pick_strongest_checksum(hashes: &HashMap<String, String>) -> Option<String> {
    for algo in ["sha256", "sha512", "sha1", "md5"] {
        if let Some(val) = hashes.get(algo) {
            return Some(format!("{algo}:{val}"));
        }
    }
    None
}

/// Parses both Metalink v4 (RFC 5854 `.meta4`) and Metalink v3 (`.metalink`) XML documents.
pub fn parse_metalink_xml(xml: &str, source_url: &str) -> Result<MetalinkManifest> {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        bail!("Metalink XML content is empty");
    }
    let doc = roxmltree::Document::parse(trimmed)
        .map_err(|e| anyhow!("Invalid Metalink XML: {e}"))?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("metalink") {
        bail!("XML root element is not <metalink>");
    }

    let is_v3 = root
        .attribute("version")
        .map(|v| v.starts_with("3."))
        .unwrap_or(false)
        || root
            .children()
            .any(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("files"));

    let version = if is_v3 { "Metalink v3" } else { "Metalink v4" }.to_string();
    let mut files = Vec::new();

    for node in doc.descendants() {
        if !node.is_element() || !node.tag_name().name().eq_ignore_ascii_case("file") {
            continue;
        }
        let filename = node
            .attribute("name")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("metalink_file_{}.bin", files.len() + 1));

        let mut size = 0u64;
        let mut hashes: HashMap<String, String> = HashMap::new();
        let mut mirrors: Vec<MetalinkMirror> = Vec::new();
        let mut seen_urls: HashSet<String> = HashSet::new();

        for child in node.descendants() {
            if !child.is_element() {
                continue;
            }
            let tag = child.tag_name().name().to_ascii_lowercase();
            match tag.as_str() {
                "size" => {
                    if let Some(txt) = child.text() {
                        if let Ok(v) = txt.trim().parse::<u64>() {
                            size = v;
                        }
                    }
                }
                "hash" => {
                    if let (Some(ht), Some(val)) = (child.attribute("type"), child.text()) {
                        if let Some(norm) = normalize_hash_type(ht) {
                            let hex_clean: String = val
                                .chars()
                                .filter(|c| c.is_ascii_hexdigit())
                                .map(|c| c.to_ascii_lowercase())
                                .collect();
                            if !hex_clean.is_empty() {
                                hashes.insert(norm.to_string(), hex_clean);
                            }
                        }
                    }
                }
                "url" => {
                    if let Some(raw_u) = child.text() {
                        let u = raw_u.trim();
                        if !(u.starts_with("http://") || u.starts_with("https://")) {
                            continue;
                        }
                        if !seen_urls.insert(u.to_string()) {
                            continue;
                        }
                        // Metalink v4 uses `priority` (1 = highest); v3 uses `preference` (100 = highest)
                        let prio = if let Some(p) = child.attribute("priority").and_then(|s| s.parse::<u32>().ok()) {
                            p
                        } else if let Some(pref) = child.attribute("preference").and_then(|s| s.parse::<u32>().ok()) {
                            101u32.saturating_sub(pref.min(100))
                        } else {
                            50
                        };
                        let loc = child
                            .attribute("location")
                            .unwrap_or("")
                            .trim()
                            .to_ascii_uppercase();
                        mirrors.push(MetalinkMirror {
                            url: u.to_string(),
                            priority: prio,
                            location: loc,
                        });
                    }
                }
                _ => {}
            }
        }

        mirrors.sort_by_key(|m| m.priority);
        if !mirrors.is_empty() {
            let expected_checksum = pick_strongest_checksum(&hashes);
            files.push(MetalinkFile {
                filename,
                size,
                expected_checksum,
                hashes,
                mirrors,
            });
        }
    }

    if files.is_empty() {
        bail!("No downloadable HTTP/HTTPS file entries found in Metalink document");
    }

    Ok(MetalinkManifest {
        source_url: source_url.to_string(),
        version,
        files,
    })
}

/// Fetches a remote `.meta4` / `.metalink` URL (SSRF-guarded) and parses its file & mirror list.
pub async fn fetch_and_parse_metalink(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<MetalinkManifest> {
    let parsed = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let hdrs = build_header_map(raw_headers);
    let resp = client
        .get(parsed.as_str())
        .headers(hdrs)
        .send()
        .await?
        .error_for_status()?;
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_METALINK_BYTES {
        bail!("Metalink XML exceeds 2 MB limit");
    }
    let xml_text = String::from_utf8_lossy(&bytes);
    parse_metalink_xml(&xml_text, parsed.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_metalink_v4_xml() {
        let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
        <metalink xmlns="urn:ietf:params:xml:ns:metalink">
          <file name="ubuntu-24.04.iso">
            <size>1073741824</size>
            <hash type="md5">d41d8cd98f00b204e9800998ecf8427e</hash>
            <hash type="sha-256">ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad</hash>
            <url location="de" priority="2">https://mirror-eu.example.org/ubuntu-24.04.iso</url>
            <url location="us" priority="1">https://mirror-us.example.org/ubuntu-24.04.iso</url>
            <url priority="3">ftp://ignored.example.org/ubuntu.iso</url>
          </file>
        </metalink>"##;

        let m = parse_metalink_xml(xml, "https://example.org/ubuntu.meta4").unwrap();
        assert_eq!(m.version, "Metalink v4");
        assert_eq!(m.files.len(), 1);
        let f = &m.files[0];
        assert_eq!(f.filename, "ubuntu-24.04.iso");
        assert_eq!(f.size, 1073741824);
        assert_eq!(
            f.expected_checksum.as_deref(),
            Some("sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(f.mirrors.len(), 2);
        assert_eq!(f.mirrors[0].url, "https://mirror-us.example.org/ubuntu-24.04.iso");
        assert_eq!(f.mirrors[0].location, "US");
    }

    #[test]
    fn test_parse_metalink_v3_xml() {
        let xml = r##"<?xml version="1.0" encoding="UTF-8"?>
        <metalink version="3.0" xmlns="http://www.metalinker.org/">
          <files>
            <file name="tool-setup.zip">
              <size>52428800</size>
              <verification>
                <hash type="sha1">a9993e364706816aba3e25717850c26c9cd0d89d</hash>
              </verification>
              <resources>
                <url type="http" preference="40" location="jp">https://jp.example.net/tool.zip</url>
                <url type="https" preference="95" location="in">https://in.example.net/tool.zip</url>
              </resources>
            </file>
          </files>
        </metalink>"##;

        let m = parse_metalink_xml(xml, "local").unwrap();
        assert_eq!(m.version, "Metalink v3");
        assert_eq!(m.files[0].mirrors.len(), 2);
        assert_eq!(m.files[0].mirrors[0].url, "https://in.example.net/tool.zip");
        assert_eq!(
            m.files[0].expected_checksum.as_deref(),
            Some("sha1:a9993e364706816aba3e25717850c26c9cd0d89d")
        );
    }
}
