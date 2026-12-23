use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

const ENGINE_ADDR: &str = "127.0.0.1:49217";

fn read_token() -> Option<String> {
    let dir = directories::ProjectDirs::from("io", "HyperPull", "HyperPull")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::read_to_string(dir.join("session.token"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn http_request(method: &str, path: &str, token: &str, body: Option<&[u8]>) -> io::Result<(u16, String)> {
    let addr: SocketAddr = ENGINE_ADDR.parse().unwrap();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));

    let payload = body.unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {ENGINE_ADDR}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n"
    );
    if body.is_some() {
        req.push_str(&format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        ));
    }
    req.push_str("\r\n");

    stream.write_all(req.as_bytes())?;
    if !payload.is_empty() {
        stream.write_all(payload)?;
    }
    stream.flush()?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid HTTP response"))?;
    let hdr = String::from_utf8_lossy(&raw[..split]);
    let status = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let body_raw = &raw[split + 4..];
    let body_bytes = if hdr.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        decode_chunked(body_raw)
    } else {
        body_raw.to_vec()
    };
    Ok((status, String::from_utf8_lossy(&body_bytes).to_string()))
}

fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let Some(end) = data[i..].windows(2).position(|w| w == b"\r\n") else { break; };
        let hex_str = String::from_utf8_lossy(&data[i..i + end]);
        let Ok(len) = usize::from_str_radix(hex_str.split(';').next().unwrap_or("").trim(), 16) else { break; };
        i += end + 2;
        if len == 0 || i + len > data.len() {
            break;
        }
        out.extend_from_slice(&data[i..i + len]);
        i += len + 2;
    }
    out
}

#[derive(Debug, PartialEq)]
enum CliCmd {
    Add {
        url: String,
        lanes: Option<usize>,
        dir: Option<String>,
        checksum: Option<String>,
        tags: Vec<String>,
        mirrors: Vec<String>,
        preview: bool,
        priority: Option<u8>,
        queue_id: Option<String>,
    },
    List { json_out: bool },
    Pause { target: String },
    Resume { target: String, force: bool },
    Remove { id: String, delete_file: bool },
    Priority { id: String, level: u8 },
    Refresh { id: String, url: String, force: bool },
    Curl { command: String },
    Rename { id: String, filename: String },
    Move { id: String, dest_dir: String },
    Queues,
    Storage,
    Benchmark { url: Option<String>, lanes: Option<usize> },
    ExportEf2,
    WebDav { url: String },
    CheckUpdate,
    RetryFailed,
    Status,
    Help,
}

fn parse_priority_level(raw: &str) -> Result<u8, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "high" | "2" => Ok(2),
        "normal" | "med" | "medium" | "1" => Ok(1),
        "low" | "0" => Ok(0),
        other => Err(format!("Invalid priority '{other}' (expected high, normal, or low)")),
    }
}

fn parse_cli_args(args: &[String]) -> Result<CliCmd, String> {
    let Some(sub) = args.first().map(|s| s.to_ascii_lowercase()) else {
        return Ok(CliCmd::Help);
    };
    match sub.as_str() {
        "add" => {
            let mut url = String::new();
            let mut lanes = None;
            let mut dir = None;
            let mut checksum = None;
            let mut tags = Vec::new();
            let mut mirrors = Vec::new();
            let mut preview = false;
            let mut priority = None;
            let mut queue_id = None;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--lanes" | "-n" => {
                        i += 1;
                        lanes = args.get(i).and_then(|v| v.parse::<usize>().ok());
                    }
                    "--dir" | "-d" => {
                        i += 1;
                        dir = args.get(i).cloned();
                    }
                    "--checksum" | "-c" => {
                        i += 1;
                        checksum = args.get(i).cloned();
                    }
                    "--tag" | "-t" => {
                        i += 1;
                        if let Some(v) = args.get(i) {
                            tags.push(v.clone());
                        }
                    }
                    "--mirror" | "-m" => {
                        i += 1;
                        if let Some(v) = args.get(i) {
                            mirrors.push(v.clone());
                        }
                    }
                    "--preview" | "--sequential" => preview = true,
                    "--priority" | "-p" => {
                        i += 1;
                        let raw = args.get(i).ok_or_else(|| "Missing value for --priority".to_string())?;
                        priority = Some(parse_priority_level(raw)?);
                    }
                    "--queue" | "-q" => {
                        i += 1;
                        queue_id = args.get(i).cloned();
                    }
                    other if !other.starts_with('-') && url.is_empty() => url = other.to_string(),
                    other => return Err(format!("Unknown argument: {other}")),
                }
                i += 1;
            }
            if url.is_empty() {
                return Err("Usage: hyperpull-cli add <url> [--lanes N] [--dir PATH] [--checksum HASH] [--tag TAG] [--mirror URL] [--preview]".into());
            }
            Ok(CliCmd::Add { url, lanes, dir, checksum, tags, mirrors, preview, priority, queue_id })
        }
        "list" | "ls" => Ok(CliCmd::List {
            json_out: args.iter().any(|a| a == "--json"),
        }),
        "pause" => {
            let target = args.get(1).cloned().unwrap_or_else(|| "all".into());
            Ok(CliCmd::Pause { target })
        }
        "resume" => {
            let target = args.get(1).cloned().unwrap_or_else(|| "all".into());
            let force = args.iter().any(|a| a == "--force");
            Ok(CliCmd::Resume { target, force })
        }
        "remove" | "rm" => {
            let id = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli remove <id> [--delete-file]".to_string())?;
            let delete_file = args.iter().any(|a| a == "--delete-file");
            Ok(CliCmd::Remove { id, delete_file })
        }
        "priority" => {
            let id = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli priority <id> <high|normal|low>".to_string())?;
            let raw = args.get(2).ok_or_else(|| "Usage: hyperpull-cli priority <id> <high|normal|low>".to_string())?;
            let level = parse_priority_level(raw)?;
            Ok(CliCmd::Priority { id, level })
        }
        "refresh" => {
            let id = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli refresh <id> <new-url> [--force]".to_string())?;
            let url = args.get(2).cloned().ok_or_else(|| "Usage: hyperpull-cli refresh <id> <new-url> [--force]".to_string())?;
            let force = args.iter().any(|a| a == "--force");
            Ok(CliCmd::Refresh { id, url, force })
        }
        "curl" => {
            let command = args[1..].join(" ");
            if command.trim().is_empty() {
                return Err("Usage: hyperpull-cli curl <command>".into());
            }
            Ok(CliCmd::Curl { command })
        }
        "rename" => {
            let id = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli rename <id> <new-filename>".to_string())?;
            let filename = args[2..].join(" ");
            if filename.trim().is_empty() {
                return Err("Usage: hyperpull-cli rename <id> <new-filename>".into());
            }
            Ok(CliCmd::Rename { id, filename })
        }
        "move" | "mv" => {
            let id = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli move <id> <dest-dir>".to_string())?;
            let dest_dir = args[2..].join(" ");
            if dest_dir.trim().is_empty() {
                return Err("Usage: hyperpull-cli move <id> <dest-dir>".into());
            }
            Ok(CliCmd::Move { id, dest_dir })
        }
        "queues" => Ok(CliCmd::Queues),
        "storage" => Ok(CliCmd::Storage),
        "benchmark" | "bench" => {
            let mut url = None;
            let mut lanes = None;
            let mut i = 1usize;
            while i < args.len() {
                match args[i].as_str() {
                    "--lanes" | "-n" => {
                        i += 1;
                        lanes = args.get(i).and_then(|v| v.parse::<usize>().ok());
                    }
                    other if !other.starts_with('-') && url.is_none() => url = Some(other.to_string()),
                    other => return Err(format!("Unknown benchmark argument: {other}")),
                }
                i += 1;
            }
            Ok(CliCmd::Benchmark { url, lanes })
        }
        "export-ef2" => Ok(CliCmd::ExportEf2),
        "webdav" => {
            let url = args.get(1).cloned().ok_or_else(|| "Usage: hyperpull-cli webdav <webdav-url>".to_string())?;
            Ok(CliCmd::WebDav { url })
        }
        "check-update" => Ok(CliCmd::CheckUpdate),
        "retry-failed" => Ok(CliCmd::RetryFailed),
        "status" => Ok(CliCmd::Status),
        _ => Ok(CliCmd::Help),
    }
}

fn print_help() {
    println!("HyperPull v12.0.1 CLI Companion");
    println!("Usage:");
    println!("  hyperpull-cli add <url|magnet> [--lanes 1-64] [--dir PATH] [--checksum HASH] [--tag TAG] [--mirror URL] [--priority high|normal|low] [--preview]");
    println!("  hyperpull-cli priority <id> <high|normal|low>");
    println!("  hyperpull-cli refresh <id> <new-url|curl> [--force]");
    println!(r#"  hyperpull-cli curl "curl 'https://...'" "#);
    println!("  hyperpull-cli rename <id> <new-filename>");
    println!("  hyperpull-cli move <id> <dest-dir>");
    println!("  hyperpull-cli queues");
    println!("  hyperpull-cli storage");
    println!("  hyperpull-cli benchmark [url] [--lanes 4-48]");
    println!("  hyperpull-cli export-ef2");
    println!("  hyperpull-cli webdav <webdav-url>");
    println!("  hyperpull-cli check-update");
    println!("  hyperpull-cli retry-failed");
    println!("  hyperpull-cli list [--json]");
    println!("  hyperpull-cli pause <id|all>");
    println!("  hyperpull-cli resume <id|all> [--force]");
    println!("  hyperpull-cli remove <id> [--delete-file]");
    println!("  hyperpull-cli status");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse_cli_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[ERROR] {e}");
            std::process::exit(2);
        }
    };
    if matches!(cmd, CliCmd::Help) {
        print_help();
        return;
    }

    let Some(token) = read_token() else {
        eprintln!("[ERROR] HyperPull engine is not running (session.token not found). Launch HyperPull.exe first.");
        std::process::exit(1);
    };

    let res = match cmd {
        CliCmd::Add { url, lanes, dir, checksum, tags, mirrors, preview, priority, queue_id } => {
            let payload = json!({
                "url": url,
                "max_connections": lanes,
                "custom_save_dir": dir,
                "expected_checksum": checksum,
                "tags": if tags.is_empty() { Value::Null } else { json!(tags) },
                "mirrors": if mirrors.is_empty() { Value::Null } else { json!(mirrors) },
                "sequential": preview,
                "priority": priority,
                "queue_id": queue_id
            });
            let bytes = serde_json::to_vec(&payload).unwrap();
            http_request("POST", "/api/v1/downloads", &token, Some(&bytes)).map(|(st, body)| {
                if (200..300).contains(&st) {
                    if let Ok(v) = serde_json::from_str::<Value>(&body) {
                        println!(
                            "[OK] Queued: {} (id: {}, category: {})",
                            v["filename"].as_str().unwrap_or("download"),
                            v["id"].as_str().unwrap_or("?"),
                            v["category"].as_str().unwrap_or("General")
                        );
                    } else {
                        println!("[OK] Queued.");
                    }
                } else {
                    eprintln!("[ERROR] HTTP {st}: {body}");
                    std::process::exit(1);
                }
            })
        }
        CliCmd::List { json_out } => http_request("GET", "/api/v1/downloads", &token, None).map(|(st, body)| {
            if st != 200 {
                eprintln!("[ERROR] HTTP {st}: {body}");
                std::process::exit(1);
            }
            if json_out {
                println!("{body}");
                return;
            }
            let items: Vec<Value> = serde_json::from_str(&body).unwrap_or_default();
            if items.is_empty() {
                println!("No downloads in HyperPull.");
                return;
            }
            for j in items {
                let id = j["id"].as_str().unwrap_or("");
                let short_id = &id[..id.len().min(8)];
                let fname = j["filename"].as_str().unwrap_or("");
                let status = j["status"].as_str().unwrap_or("");
                let cat = j["category"].as_str().unwrap_or("");
                let dl = j["downloaded_bytes"].as_u64().unwrap_or(0);
                let tot = j["total_bytes"].as_u64().unwrap_or(0);
                let pct = if tot > 0 { (dl as f64 / tot as f64) * 100.0 } else { 0.0 };
                let spd = j["speed_bps"].as_u64().unwrap_or(0) as f64 / 1_048_576.0;
                println!("{short_id}  [{status:<12}]  {pct:5.1}%  {spd:6.2} MB/s  ({cat})  {fname}");
            }
        }),
        CliCmd::Pause { target } => {
            let path = if target.eq_ignore_ascii_case("all") {
                "/api/v1/downloads/pause-all".to_string()
            } else {
                format!("/api/v1/downloads/{target}/pause")
            };
            http_request("POST", &path, &token, None).map(|(st, _)| println!("[OK] Pause sent (HTTP {st})"))
        }
        CliCmd::Resume { target, force } => {
            let path = if target.eq_ignore_ascii_case("all") {
                "/api/v1/downloads/resume-all".to_string()
            } else if force {
                format!("/api/v1/downloads/{target}/resume?force=true")
            } else {
                format!("/api/v1/downloads/{target}/resume")
            };
            http_request("POST", &path, &token, None).map(|(st, _)| println!("[OK] Resume sent (HTTP {st})"))
        }
        CliCmd::Remove { id, delete_file } => {
            let path = if delete_file {
                format!("/api/v1/downloads/{id}?delete_file=true")
            } else {
                format!("/api/v1/downloads/{id}")
            };
            http_request("DELETE", &path, &token, None).map(|(st, _)| println!("[OK] Removed (HTTP {st})"))
        }
        CliCmd::Priority { id, level } => {
            let bytes = serde_json::to_vec(&json!({ "priority": level })).unwrap();
            let path = format!("/api/v1/downloads/{id}/priority");
            http_request("POST", &path, &token, Some(&bytes)).map(|(st, _)| println!("[OK] Priority updated (HTTP {st})"))
        }
        CliCmd::Refresh { id, url, force } => {
            let bytes = serde_json::to_vec(&json!({ "url": url, "force_mismatch": force })).unwrap();
            let path = format!("/api/v1/downloads/{id}/refresh-url");
            http_request("POST", &path, &token, Some(&bytes)).map(|(st, body)| {
                if (200..300).contains(&st) {
                    println!("[OK] Download address refreshed (HTTP {st})");
                } else {
                    eprintln!("[ERROR] HTTP {st}: {body}");
                    std::process::exit(1);
                }
            })
        }
        CliCmd::Curl { command } => {
            let bytes = serde_json::to_vec(&json!({ "command": command })).unwrap();
            http_request("POST", "/api/v1/import/curl", &token, Some(&bytes)).map(|(st, body)| {
                if (200..300).contains(&st) {
                    println!("[OK] Imported cURL download: {body}");
                } else {
                    eprintln!("[ERROR] HTTP {st}: {body}");
                    std::process::exit(1);
                }
            })
        }
        CliCmd::Rename { id, filename } => {
            let bytes = serde_json::to_vec(&json!({ "filename": filename })).unwrap();
            let path = format!("/api/v1/downloads/{id}/rename");
            http_request("POST", &path, &token, Some(&bytes)).map(|(st, body)| {
                if (200..300).contains(&st) {
                    println!("[OK] Renamed download (HTTP {st})");
                } else {
                    eprintln!("[ERROR] HTTP {st}: {body}");
                    std::process::exit(1);
                }
            })
        }
        CliCmd::Move { id, dest_dir } => {
            let bytes = serde_json::to_vec(&json!({ "dest_dir": dest_dir })).unwrap();
            let path = format!("/api/v1/downloads/{id}/move");
            http_request("POST", &path, &token, Some(&bytes)).map(|(st, body)| {
                if (200..300).contains(&st) {
                    println!("[OK] Moved download (HTTP {st})");
                } else {
                    eprintln!("[ERROR] HTTP {st}: {body}");
                    std::process::exit(1);
                }
            })
        }
        CliCmd::Queues => http_request("GET", "/api/v1/queues", &token, None)
            .map(|(_, body)| println!("{body}")),
        CliCmd::Storage => http_request("GET", "/api/v1/storage/overview", &token, None)
            .map(|(_, body)| println!("{body}")),
        CliCmd::Benchmark { url, lanes } => {
            let bytes = serde_json::to_vec(&json!({ "url": url, "lanes": lanes })).unwrap();
            http_request("POST", "/api/v1/system/benchmark", &token, Some(&bytes))
                .map(|(_, body)| println!("{body}"))
        }
        CliCmd::ExportEf2 => http_request("GET", "/api/v1/downloads/export.ef2", &token, None)
            .map(|(_, body)| print!("{body}")),
        CliCmd::WebDav { url } => {
            let bytes = serde_json::to_vec(&json!({ "url": url })).unwrap();
            http_request("POST", "/api/v1/webdav/list", &token, Some(&bytes))
                .map(|(_, body)| println!("{body}"))
        }
        CliCmd::CheckUpdate => http_request("GET", "/api/v1/system/check-update", &token, None)
            .map(|(_, body)| println!("{body}")),
        CliCmd::RetryFailed => http_request("POST", "/api/v1/downloads/retry-failed", &token, None)
            .map(|(_, body)| println!("[OK] {body}")),
        CliCmd::Status => http_request("GET", "/api/v1/system/status", &token, None).map(|(_, body)| println!("{body}")),
        CliCmd::Help => Ok(()),
    };

    if let Err(e) = res {
        eprintln!("[ERROR] Engine communication failed: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_cli_arg_parsing() {
        let args: Vec<String> = vec![
            "add", "https://example.com/book.pdf", "--lanes", "24", "--tag", "docs", "--preview",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let parsed = parse_cli_args(&args).unwrap();
        assert_eq!(
            parsed,
            CliCmd::Add {
                url: "https://example.com/book.pdf".into(),
                lanes: Some(24),
                dir: None,
                checksum: None,
                tags: vec!["docs".into()],
                mirrors: vec![],
                preview: true,
                priority: None,
                queue_id: None,
            }
        );

        let rm_args: Vec<String> = vec!["remove", "abc123", "--delete-file"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            parse_cli_args(&rm_args).unwrap(),
            CliCmd::Remove { id: "abc123".into(), delete_file: true }
        );
    }

    #[test]
    fn test_cli_priority_and_retry_failed_args() {
        let p_args: Vec<String> = vec!["priority", "job42", "high"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&p_args).unwrap(), CliCmd::Priority { id: "job42".into(), level: 2 });

        let rf_args: Vec<String> = vec!["retry-failed"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&rf_args).unwrap(), CliCmd::RetryFailed);
    }

    #[test]
    fn test_cli_refresh_and_curl_args() {
        let r_args: Vec<String> = vec!["refresh", "abc123", "https://cdn.example.org/new.mp4", "--force"]
            .into_iter().map(String::from).collect();
        assert_eq!(
            parse_cli_args(&r_args).unwrap(),
            CliCmd::Refresh { id: "abc123".into(), url: "https://cdn.example.org/new.mp4".into(), force: true }
        );
        let c_args: Vec<String> = vec!["curl", "curl", "https://example.org/a.zip"]
            .into_iter().map(String::from).collect();
        assert_eq!(
            parse_cli_args(&c_args).unwrap(),
            CliCmd::Curl { command: "curl https://example.org/a.zip".into() }
        );
    }

    #[test]
    fn test_cli_rename_and_storage_args() {
        let r_args: Vec<String> = vec!["rename", "j99", "Final", "Report.pdf"]
            .into_iter().map(String::from).collect();
        assert_eq!(
            parse_cli_args(&r_args).unwrap(),
            CliCmd::Rename { id: "j99".into(), filename: "Final Report.pdf".into() }
        );
        let s_args: Vec<String> = vec!["storage"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&s_args).unwrap(), CliCmd::Storage);
    }

    #[test]
    fn test_cli_benchmark_and_export_ef2_args() {
        let b_args: Vec<String> = vec!["benchmark", "--lanes", "24"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&b_args).unwrap(), CliCmd::Benchmark { url: None, lanes: Some(24) });
        let e_args: Vec<String> = vec!["export-ef2"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&e_args).unwrap(), CliCmd::ExportEf2);
    }

    #[test]
    fn test_cli_queue_and_move_args() {
        let m_args: Vec<String> = vec!["move", "j77", r"D:\Archive\2026"]
            .into_iter().map(String::from).collect();
        assert_eq!(
            parse_cli_args(&m_args).unwrap(),
            CliCmd::Move { id: "j77".into(), dest_dir: r"D:\Archive\2026".into() }
        );
        let q_args: Vec<String> = vec!["queues"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&q_args).unwrap(), CliCmd::Queues);
    }

    #[test]
    fn test_cli_webdav_and_check_update_args() {
        let w_args: Vec<String> = vec!["webdav", "webdavs://nas.local/files/"]
            .into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&w_args).unwrap(), CliCmd::WebDav { url: "webdavs://nas.local/files/".into() });
        let u_args: Vec<String> = vec!["check-update"].into_iter().map(String::from).collect();
        assert_eq!(parse_cli_args(&u_args).unwrap(), CliCmd::CheckUpdate);
    }
}
