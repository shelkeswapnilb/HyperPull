use crate::linkgrabber::expand_wildcard_text;
use crate::metalink::parse_metalink_xml;
use crate::torrent::parse_torrent_bytes;
use std::path::{Path, PathBuf};

const MAX_TORRENT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_METALINK_BYTES: u64 = 2 * 1024 * 1024;
const MAX_URL_LIST_BYTES: u64 = 512 * 1024;

#[derive(Debug, Clone)]
pub struct WatchedQueueItem {
    pub url: String,
    pub filename: Option<String>,
    pub mirrors: Option<Vec<String>>,
    pub expected_checksum: Option<String>,
    pub known_size: Option<u64>,
    pub category: Option<String>,
    pub tags: Vec<String>,
}

fn mark_file_imported(path: &Path) {
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("watched");
    let renamed = path.with_file_name(format!("{fname}.imported"));
    if std::fs::rename(path, &renamed).is_err() {
        let _ = std::fs::remove_file(path);
    }
}

/// Scans `watch_dir` for newly dropped `.torrent`, `.meta4`/`.metalink`, and `.txt`/`.urls` files.
/// Processed files are renamed to `<filename>.imported` so they are never queued twice.
pub fn scan_watch_folder(watch_dir: &Path, torrents_store_dir: &Path) -> Vec<WatchedQueueItem> {
    let mut queued = Vec::new();
    if watch_dir.as_os_str().is_empty() || !watch_dir.is_dir() {
        return queued;
    }

    let Ok(entries) = std::fs::read_dir(watch_dir) else {
        return queued;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        if fname.is_empty() || fname.starts_with('.') {
            continue;
        }
        let low = fname.to_ascii_lowercase();
        if low.ends_with(".imported")
            || low.ends_with(".tmp")
            || low.ends_with(".part")
            || low.ends_with(".crdownload")
        {
            continue;
        }

        let file_len = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if file_len == 0 {
            continue;
        }

        if low.ends_with(".torrent") && file_len <= MAX_TORRENT_BYTES {
            if let Ok(raw) = std::fs::read(&path) {
                if let Ok(parsed) = parse_torrent_bytes(&raw) {
                    let _ = std::fs::create_dir_all(torrents_store_dir);
                    let stored: PathBuf = torrents_store_dir.join(format!("{}.torrent", parsed.info_hash));
                    if std::fs::write(&stored, &raw).is_ok() {
                        queued.push(WatchedQueueItem {
                            url: stored.to_string_lossy().to_string(),
                            filename: Some(parsed.name),
                            mirrors: None,
                            expected_checksum: None,
                            known_size: if parsed.total_size > 0 { Some(parsed.total_size) } else { None },
                            category: Some("Archives".into()),
                            tags: vec!["watch-folder".into(), "torrent".into()],
                        });
                        mark_file_imported(&path);
                    }
                }
            }
        } else if (low.ends_with(".meta4") || low.ends_with(".metalink")) && file_len <= MAX_METALINK_BYTES {
            if let Ok(xml) = std::fs::read_to_string(&path) {
                if let Ok(manifest) = parse_metalink_xml(&xml, fname) {
                    let mut added_any = false;
                    for f in manifest.files {
                        if let Some(first) = f.mirrors.first() {
                            let extras: Vec<String> = f.mirrors.iter().skip(1).map(|m| m.url.clone()).collect();
                            queued.push(WatchedQueueItem {
                                url: first.url.clone(),
                                filename: Some(f.filename),
                                mirrors: if extras.is_empty() { None } else { Some(extras) },
                                expected_checksum: f.expected_checksum,
                                known_size: if f.size > 0 { Some(f.size) } else { None },
                                category: None,
                                tags: vec!["watch-folder".into(), "metalink".into()],
                            });
                            added_any = true;
                        }
                    }
                    if added_any {
                        mark_file_imported(&path);
                    }
                }
            }
        } else if (low.ends_with(".txt") || low.ends_with(".urls")) && file_len <= MAX_URL_LIST_BYTES {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let (mut expanded, _) = expand_wildcard_text(&text, 250);
                // Also capture direct ftp:// and magnet:? lines cleanly
                for raw_line in text.lines() {
                    let t = raw_line.trim();
                    let t_low = t.to_ascii_lowercase();
                    if (t_low.starts_with("ftp://") || t_low.starts_with("magnet:?"))
                        && !expanded.iter().any(|x| x == t)
                    {
                        expanded.push(t.to_string());
                    }
                }
                if !expanded.is_empty() {
                    for u in expanded {
                        queued.push(WatchedQueueItem {
                            url: u,
                            filename: None,
                            mirrors: None,
                            expected_checksum: None,
                            known_size: None,
                            category: None,
                            tags: vec!["watch-folder".into()],
                        });
                    }
                    mark_file_imported(&path);
                }
            }
        }
    }

    queued
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_watch_folder_imports_txt_wildcards_and_marks_imported() {
        let base = std::env::temp_dir().join(format!("hp_watch_txt_{}", std::process::id()));
        let store = base.join("torrents");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let drop_file = base.join("batch.txt");
        std::fs::write(
            &drop_file,
            "https://cdn.example.com/file_[01-03].zip\nftp://files.example.org/pub/doc.pdf\n",
        )
        .unwrap();

        let items = scan_watch_folder(&base, &store);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].url, "https://cdn.example.com/file_01.zip");
        assert_eq!(items[3].url, "ftp://files.example.org/pub/doc.pdf");
        assert!(base.join("batch.txt.imported").is_file());

        // Second scan must be idempotent (0 duplicates)
        let second = scan_watch_folder(&base, &store);
        assert!(second.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_watch_folder_imports_metalink_and_torrent() {
        let base = std::env::temp_dir().join(format!("hp_watch_mt_{}", std::process::id()));
        let store = base.join("torrents");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let meta_xml = r##"<?xml version="1.0" encoding="UTF-8"?>
        <metalink xmlns="urn:ietf:params:xml:ns:metalink">
          <file name="release.iso">
            <size>10485760</size>
            <hash type="sha-256">ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad</hash>
            <url priority="1">https://m1.example.org/release.iso</url>
            <url priority="2">https://m2.example.org/release.iso</url>
          </file>
        </metalink>"##;
        std::fs::write(base.join("release.meta4"), meta_xml).unwrap();

        let raw_tor = b"d8:announce26:http://tracker.example/ann4:infod6:lengthi4096e4:name9:watch.iso12:piece lengthi16384e6:pieces20:01234567890123456789ee";
        std::fs::write(base.join("watch.torrent"), raw_tor).unwrap();

        let items = scan_watch_folder(&base, &store);
        assert_eq!(items.len(), 2);
        assert!(items.iter().any(|i| i.filename.as_deref() == Some("release.iso") && i.mirrors.as_ref().map(|m| m.len()) == Some(1)));
        assert!(items.iter().any(|i| i.filename.as_deref() == Some("watch.iso") && i.tags.contains(&"torrent".to_string())));
        assert!(base.join("release.meta4.imported").is_file());
        assert!(base.join("watch.torrent.imported").is_file());

        let _ = std::fs::remove_dir_all(&base);
    }
}
