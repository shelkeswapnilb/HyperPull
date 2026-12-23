use crate::engine::build_header_map;
use crate::security::{matches_routing_pattern, validate_url_ssrf};
use anyhow::{anyhow, bail, Result};
use reqwest::Client;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use url::Url;

const MAX_FEED_XML_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct RssFeedItem {
    pub guid: String,
    pub title: String,
    pub download_url: String,
    pub link: String,
    pub pub_date: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParsedFeed {
    pub feed_title: String,
    pub feed_kind: String, // "RSS 2.0" | "Atom 1.0"
    pub items: Vec<RssFeedItem>,
}

fn resolve_item_url(raw: &str, base: Option<&Url>) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("magnet:?")
        || t.starts_with("http://")
        || t.starts_with("https://")
        || t.starts_with("ftp://")
    {
        return Some(t.to_string());
    }
    if let Some(b) = base {
        if let Ok(joined) = b.join(t) {
            return Some(joined.to_string());
        }
    }
    None
}

/// Parses RSS 2.0 (`<channel><item>`) and Atom 1.0 (`<feed><entry>`) XML cleanly.
pub fn parse_feed_xml(xml: &str, source_url: &str) -> Result<ParsedFeed> {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        bail!("Feed XML is empty");
    }
    let doc = roxmltree::Document::parse(trimmed)
        .map_err(|e| anyhow!("Invalid RSS/Atom XML: {e}"))?;
    let root = doc.root_element();
    let root_tag = root.tag_name().name().to_ascii_lowercase();
    let base_url = Url::parse(source_url.trim()).ok();

    let mut feed_title = String::new();
    let mut items = Vec::new();
    let mut seen_guids = HashSet::new();

    if root_tag == "feed" {
        // Atom 1.0
        for child in root.children().filter(|n| n.is_element()) {
            let tag = child.tag_name().name().to_ascii_lowercase();
            if tag == "title" && feed_title.is_empty() {
                feed_title = child.text().unwrap_or("").trim().to_string();
            } else if tag == "entry" {
                let mut guid = String::new();
                let mut title = String::new();
                let mut enclosure_url = String::new();
                let mut fallback_link = String::new();
                let mut pub_date = String::new();
                let mut size_bytes = 0u64;

                for ec in child.children().filter(|n| n.is_element()) {
                    let et = ec.tag_name().name().to_ascii_lowercase();
                    match et.as_str() {
                        "id" => guid = ec.text().unwrap_or("").trim().to_string(),
                        "title" => title = ec.text().unwrap_or("").trim().to_string(),
                        "published" | "updated" => {
                            if pub_date.is_empty() {
                                pub_date = ec.text().unwrap_or("").trim().to_string();
                            }
                        }
                        "link" => {
                            if let Some(href) = ec.attribute("href") {
                                let rel = ec.attribute("rel").unwrap_or("alternate").to_ascii_lowercase();
                                if let Some(res) = resolve_item_url(href, base_url.as_ref()) {
                                    if rel == "enclosure" && enclosure_url.is_empty() {
                                        enclosure_url = res;
                                        size_bytes = ec
                                            .attribute("length")
                                            .and_then(|s| s.parse::<u64>().ok())
                                            .unwrap_or(0);
                                    } else if fallback_link.is_empty() {
                                        fallback_link = res;
                                    }
                                }
                            }
                        }
                        "content" if ec.attribute("url").is_some() => {
                            if enclosure_url.is_empty() {
                                if let Some(u) = ec.attribute("url").and_then(|s| resolve_item_url(s, base_url.as_ref())) {
                                    enclosure_url = u;
                                    size_bytes = ec
                                        .attribute("fileSize")
                                        .and_then(|s| s.parse::<u64>().ok())
                                        .unwrap_or(size_bytes);
                                }
                            }
                        }
                        _ => {}
                    }
                }

                let download_url = if !enclosure_url.is_empty() {
                    enclosure_url
                } else {
                    fallback_link.clone()
                };
                if download_url.is_empty() {
                    continue;
                }
                if guid.is_empty() {
                    guid = download_url.clone();
                }
                if title.is_empty() {
                    title = download_url.clone();
                }
                if seen_guids.insert(guid.clone()) {
                    items.push(RssFeedItem {
                        guid,
                        title,
                        download_url,
                        link: fallback_link,
                        pub_date,
                        size_bytes,
                    });
                }
            }
        }
        return Ok(ParsedFeed {
            feed_title: if feed_title.is_empty() { "Atom Feed".into() } else { feed_title },
            feed_kind: "Atom 1.0".into(),
            items,
        });
    }

    // RSS 2.0 / RDF
    let channel = root
        .children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("channel"))
        .unwrap_or(root);

    for child in channel.children().filter(|n| n.is_element()) {
        let tag = child.tag_name().name().to_ascii_lowercase();
        if tag == "title" && feed_title.is_empty() {
            feed_title = child.text().unwrap_or("").trim().to_string();
        } else if tag == "item" {
            let mut guid = String::new();
            let mut title = String::new();
            let mut enclosure_url = String::new();
            let mut link_url = String::new();
            let mut pub_date = String::new();
            let mut size_bytes = 0u64;

            for ic in child.children().filter(|n| n.is_element()) {
                let it = ic.tag_name().name().to_ascii_lowercase();
                match it.as_str() {
                    "guid" => guid = ic.text().unwrap_or("").trim().to_string(),
                    "title" => title = ic.text().unwrap_or("").trim().to_string(),
                    "pubdate" | "date" => {
                        if pub_date.is_empty() {
                            pub_date = ic.text().unwrap_or("").trim().to_string();
                        }
                    }
                    "link" => {
                        if link_url.is_empty() {
                            if let Some(res) = resolve_item_url(ic.text().unwrap_or(""), base_url.as_ref()) {
                                link_url = res;
                            }
                        }
                    }
                    "enclosure" => {
                        if enclosure_url.is_empty() {
                            if let Some(u) = ic.attribute("url").and_then(|s| resolve_item_url(s, base_url.as_ref())) {
                                enclosure_url = u;
                                size_bytes = ic
                                    .attribute("length")
                                    .and_then(|s| s.parse::<u64>().ok())
                                    .unwrap_or(0);
                            }
                        }
                    }
                    "content" => {
                        if enclosure_url.is_empty() {
                            if let Some(u) = ic.attribute("url").and_then(|s| resolve_item_url(s, base_url.as_ref())) {
                                enclosure_url = u;
                                size_bytes = ic
                                    .attribute("fileSize")
                                    .and_then(|s| s.parse::<u64>().ok())
                                    .unwrap_or(0);
                            }
                        }
                    }
                    _ => {}
                }
            }

            let download_url = if !enclosure_url.is_empty() {
                enclosure_url
            } else {
                link_url.clone()
            };
            if download_url.is_empty() {
                continue;
            }
            if guid.is_empty() {
                guid = download_url.clone();
            }
            if title.is_empty() {
                title = download_url.clone();
            }
            if seen_guids.insert(guid.clone()) {
                items.push(RssFeedItem {
                    guid,
                    title,
                    download_url,
                    link: link_url,
                    pub_date,
                    size_bytes,
                });
            }
        }
    }

    if items.is_empty() && feed_title.is_empty() {
        bail!("No valid RSS/Atom entries found in XML document");
    }

    Ok(ParsedFeed {
        feed_title: if feed_title.is_empty() { "RSS Feed".into() } else { feed_title },
        feed_kind: "RSS 2.0".into(),
        items,
    })
}

/// Filters parsed feed entries using HyperPull's glob/OR pattern matcher (`*1080p*|*.mp3`).
pub fn filter_feed_items(
    items: Vec<RssFeedItem>,
    include_pattern: &str,
    exclude_pattern: &str,
) -> Vec<RssFeedItem> {
    let inc = include_pattern.trim();
    let exc = exclude_pattern.trim();
    items
        .into_iter()
        .filter(|it| {
            let hay = format!("{} {}", it.title, it.download_url);
            if !inc.is_empty() && !matches_routing_pattern(inc, &hay) {
                return false;
            }
            if !exc.is_empty() && matches_routing_pattern(exc, &hay) {
                return false;
            }
            true
        })
        .collect()
}

/// Fetches a remote RSS/Atom feed (SSRF-guarded) and parses all downloadable entries.
pub async fn fetch_and_parse_feed(
    client: &Client,
    raw_url: &str,
    raw_headers: &HashMap<String, String>,
    allow_lan: bool,
) -> Result<ParsedFeed> {
    let parsed = validate_url_ssrf(raw_url.trim(), allow_lan).await?;
    let hdrs = build_header_map(raw_headers);
    let resp = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        client.get(parsed.as_str()).headers(hdrs).send(),
    )
    .await
    .map_err(|_| anyhow!("RSS feed request timed out"))??
    .error_for_status()?;
    let bytes = resp.bytes().await?;
    if bytes.len() > MAX_FEED_XML_BYTES {
        bail!("RSS/Atom XML exceeds 4 MB safety cap");
    }
    let text = String::from_utf8_lossy(&bytes);
    parse_feed_xml(&text, parsed.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_rss2_and_atom1_feeds() {
        let rss_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
        <rss version="2.0">
          <channel>
            <title>Linux Weekly Podcast</title>
            <item>
              <guid>ep-42</guid>
              <title>Episode 42 - Rust 2026</title>
              <link>https://pod.example.org/42</link>
              <enclosure url="https://cdn.example.org/ep42.mp3" length="24500000" type="audio/mpeg" />
              <pubDate>Mon, 21 Dec 2026 07:00:00 GMT</pubDate>
            </item>
          </channel>
        </rss>"##;
        let p1 = parse_feed_xml(rss_xml, "https://pod.example.org/feed.xml").unwrap();
        assert_eq!(p1.feed_kind, "RSS 2.0");
        assert_eq!(p1.feed_title, "Linux Weekly Podcast");
        assert_eq!(p1.items.len(), 1);
        assert_eq!(p1.items[0].download_url, "https://cdn.example.org/ep42.mp3");
        assert_eq!(p1.items[0].size_bytes, 24_500_000);

        let atom_xml = r##"<?xml version="1.0" encoding="utf-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom">
          <title>Nightly Builds</title>
          <entry>
            <id>tag:build:99</id>
            <title>Release v9.9 Win64</title>
            <link rel="enclosure" href="/dl/app-v9.9.zip" length="10485760" />
            <updated>2026-12-21T07:30:00Z</updated>
          </entry>
        </feed>"##;
        let p2 = parse_feed_xml(atom_xml, "https://builds.example.net/atom.xml").unwrap();
        assert_eq!(p2.feed_kind, "Atom 1.0");
        assert_eq!(p2.items.len(), 1);
        assert_eq!(p2.items[0].download_url, "https://builds.example.net/dl/app-v9.9.zip");
    }

    #[test]
    fn test_filter_feed_items_include_and_exclude() {
        let items = vec![
            RssFeedItem {
                guid: "1".into(),
                title: "Episode 10 1080p".into(),
                download_url: "https://cdn.example.org/ep10_1080p.mp4".into(),
                link: String::new(),
                pub_date: String::new(),
                size_bytes: 0,
            },
            RssFeedItem {
                guid: "2".into(),
                title: "Episode 10 1080p Trailer".into(),
                download_url: "https://cdn.example.org/ep10_trailer.mp4".into(),
                link: String::new(),
                pub_date: String::new(),
                size_bytes: 0,
            },
            RssFeedItem {
                guid: "3".into(),
                title: "Episode 10 480p".into(),
                download_url: "https://cdn.example.org/ep10_480p.mp4".into(),
                link: String::new(),
                pub_date: String::new(),
                size_bytes: 0,
            },
        ];
        let matched = filter_feed_items(items, "*1080p*", "*trailer*");
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].guid, "1");
    }
}
