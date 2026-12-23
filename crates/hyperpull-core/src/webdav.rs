use crate::engine::build_header_map;
use crate::security::{percent_decode, validate_url_ssrf};
use anyhow::{anyhow, bail, Result};
use reqwest::header::CONTENT_TYPE;
use reqwest::{Client, Method};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Duration;
use url::Url;

const MAX_WEBDAV_XML_BYTES: usize = 2 * 1024 * 1024;
const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getcontenttype/>
    <d:getlastmodified/>
  </d:prop>
</d:propfind>"#;

#[derive(Debug, Clone, Serialize)]
pub struct WebDavEntry {
    pub name: String,
    pub href: String,
    pub size_bytes: u64,
    pub content_type: String,
    pub is_dir: bool,
    pub last_modified: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WebDavListResponse {
    pub url: String,
    pub entries: Vec<WebDavEntry>,
}

/// Parses a standard RFC 4918 WebDAV `207 Multi-Status` XML response into sorted files & directories.
pub fn parse_webdav_propfind_xml(xml: &str, base_url: &str) -> Result<Vec<WebDavEntry>> {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        bail!("WebDAV server returned an empty PROPFIND body");
    }
    let doc = roxmltree::Document::parse(trimmed)
        .map_err(|e| anyhow!("Invalid WebDAV XML response: {e}"))?;
    let base = Url::parse(base_url).map_err(|e| anyhow!("Invalid base WebDAV URL: {e}"))?;
    let base_path_norm = base.path().trim_end_matches('/').to_string();

    let mut entries = Vec::new();
    for node in doc.descendants().filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("response")) {
        let mut raw_href = String::new();
        let mut size_bytes = 0u64;
        let mut content_type = String::new();
        let mut last_modified = String::new();
        let mut is_dir = false;

        for child in node.children().filter(|n| n.is_element()) {
            let cname = child.tag_name().name();
            if cname.eq_ignore_ascii_case("href") {
                raw_href = child.text().unwrap_or("").trim().to_string();
            } else if cname.eq_ignore_ascii_case("propstat") {
                for ps_child in child.children().filter(|n| n.is_element()) {
                    if ps_child.tag_name().name().eq_ignore_ascii_case("prop") {
                        for prop in ps_child.children().filter(|n| n.is_element()) {
                            let pname = prop.tag_name().name().to_ascii_lowercase();
                            match pname.as_str() {
                                "getcontentlength" => {
                                    if let Some(sz) = prop.text().and_then(|s| s.trim().parse::<u64>().ok()) {
                                        size_bytes = sz;
                                    }
                                }
                                "getcontenttype" => {
                                    if content_type.is_empty() {
                                        content_type = prop.text().unwrap_or("").trim().to_string();
                                    }
                                }
                                "getlastmodified" => {
                                    if last_modified.is_empty() {
                                        last_modified = prop.text().unwrap_or("").trim().to_string();
                                    }
                                }
                                "resourcetype" => {
                                    if prop
                                        .children()
                                        .any(|r| r.is_element() && r.tag_name().name().eq_ignore_ascii_case("collection"))
                                    {
                                        is_dir = true;
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        if raw_href.is_empty() {
            continue;
        }
        let Ok(resolved) = base.join(&raw_href) else {
            continue;
        };
        let resolved_path_norm = resolved.path().trim_end_matches('/');
        if resolved_path_norm == base_path_norm {
            continue;
        }
        if raw_href.ends_with('/') {
            is_dir = true;
        }

        let raw_leaf = resolved_path_norm
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim();
        if raw_leaf.is_empty() {
            continue;
        }
        let name = percent_decode(raw_leaf);
        entries.push(WebDavEntry {
            name,
            href: resolved.to_string(),
            size_bytes,
            content_type,
            is_dir,
            last_modified,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    Ok(entries)
}

/// Lists files and subfolders in a WebDAV directory (`webdav://`, `webdavs://`, `http://`, `https://`).
pub async fn list_webdav_directory(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<WebDavListResponse> {
    let validated = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let mut url_str = validated.to_string();
    if !url_str.ends_with('/') && !url_str.contains('?') {
        url_str.push('/');
    }
    let hdrs = build_header_map(raw_headers);
    let method = Method::from_bytes(b"PROPFIND")
        .map_err(|e| anyhow!("Failed to construct PROPFIND method: {e}"))?;

    let resp = tokio::time::timeout(
        Duration::from_secs(15),
        client
            .request(method, &url_str)
            .headers(hdrs)
            .header("Depth", "1")
            .header(CONTENT_TYPE, "application/xml; charset=utf-8")
            .body(PROPFIND_BODY)
            .send(),
    )
    .await
    .map_err(|_| anyhow!("WebDAV PROPFIND request timed out"))??;

    let status = resp.status();
    if status.as_u16() != 207 && !status.is_success() {
        bail!("WebDAV server returned HTTP {status}");
    }
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_WEBDAV_XML_BYTES {
        bail!("WebDAV XML directory listing exceeds 2 MB cap");
    }
    let xml_str = String::from_utf8_lossy(&bytes);
    let entries = parse_webdav_propfind_xml(&xml_str, &url_str)?;
    Ok(WebDavListResponse {
        url: url_str,
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_webdav_propfind_xml_files_and_dirs() {
        let xml = r#"<?xml version="1.0" encoding="utf-8"?>
        <D:multistatus xmlns:D="DAV:">
          <D:response>
            <D:href>/dav/media/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/media/Season%201/</D:href>
            <D:propstat><D:prop><D:resourcetype><D:collection/></D:resourcetype></D:prop></D:propstat>
          </D:response>
          <D:response>
            <D:href>/dav/media/Clip%2001.mp4</D:href>
            <D:propstat>
              <D:prop>
                <D:getcontentlength>52428800</D:getcontentlength>
                <D:getcontenttype>video/mp4</D:getcontenttype>
                <D:getlastmodified>Wed, 23 Dec 2026 10:00:00 GMT</D:getlastmodified>
              </D:prop>
            </D:propstat>
          </D:response>
        </D:multistatus>"#;

        let entries = parse_webdav_propfind_xml(xml, "https://nas.example.org/dav/media/").unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].name, "Season 1");
        assert!(!entries[1].is_dir);
        assert_eq!(entries[1].name, "Clip 01.mp4");
        assert_eq!(entries[1].size_bytes, 52_428_800);
        assert_eq!(entries[1].href, "https://nas.example.org/dav/media/Clip%2001.mp4");
    }
}
