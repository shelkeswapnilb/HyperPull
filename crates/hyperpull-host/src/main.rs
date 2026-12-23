use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

const MAX_IPC_BYTES: usize = 1024 * 1024;
const ENGINE_ADDR: &str = "127.0.0.1:49217";

fn token_file_path() -> PathBuf {
    directories::ProjectDirs::from("io", "HyperPull", "HyperPull")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
        .join("session.token")
}

fn read_token_from_disk() -> Option<String> {
    std::fs::read_to_string(token_file_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn get_cached_token(cache: &RwLock<Option<String>>, force_reload: bool) -> Option<String> {
    if !force_reload {
        if let Ok(r) = cache.read() {
            if let Some(tok) = r.as_ref() {
                return Some(tok.clone());
            }
        }
    }
    let fresh = read_token_from_disk();
    if let Ok(mut w) = cache.write() {
        *w = fresh.clone();
    }
    fresh
}

fn write_native_msg(out_lock: &Mutex<io::Stdout>, val: &Value) {
    if let Ok(bytes) = serde_json::to_vec(val) {
        let len = (bytes.len() as u32).to_le_bytes();
        if let Ok(mut stdout) = out_lock.lock() {
            let _ = stdout.write_all(&len);
            let _ = stdout.write_all(&bytes);
            let _ = stdout.flush();
        }
    }
}

/// Raw TCP HTTP/1.1 loopback POST (<0.5ms, zero TLS/proxy overhead, zero hang).
fn post_local_json(path: &str, token: &str, body_bytes: &[u8], read_timeout_secs: u64) -> io::Result<(u16, Vec<u8>)> {
    let addr: SocketAddr = ENGINE_ADDR.parse().unwrap();
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(read_timeout_secs)));

    let header = format!(
        "POST {path} HTTP/1.1\r\nHost: {ENGINE_ADDR}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body_bytes)?;
    stream.flush()?;

    let mut raw = Vec::with_capacity(4096);
    stream.read_to_end(&mut raw)?;

    // Split HTTP headers & body
    let split_idx = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Malformed HTTP response"))?;
    let hdr_str = String::from_utf8_lossy(&raw[..split_idx]);
    let status = hdr_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);

    let is_chunked = hdr_str
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    let raw_body = &raw[split_idx + 4..];
    let body = if is_chunked {
        decode_chunked(raw_body)
    } else {
        raw_body.to_vec()
    };

    Ok((status, body))
}

fn decode_chunked(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let Some(rel_end) = data[i..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size_line = String::from_utf8_lossy(&data[i..i + rel_end]);
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let Ok(chunk_len) = usize::from_str_radix(hex_part, 16) else {
            break;
        };
        i += rel_end + 2;
        if chunk_len == 0 || i + chunk_len > data.len() {
            break;
        }
        out.extend_from_slice(&data[i..i + chunk_len]);
        i += chunk_len + 2;
    }
    out
}

fn main() {
    let out_lock = Arc::new(Mutex::new(io::stdout()));
    let token_cache = Arc::new(RwLock::new(read_token_from_disk()));
    let mut stdin = io::stdin().lock();

    loop {
        let mut len_buf = [0u8; 4];
        if stdin.read_exact(&mut len_buf).is_err() {
            break;
        }
        let msg_len = u32::from_le_bytes(len_buf) as usize;
        if msg_len == 0 || msg_len > MAX_IPC_BYTES {
            write_native_msg(&out_lock, &json!({ "ok": false, "error": "Invalid IPC frame size" }));
            break;
        }

        let mut payload = vec![0u8; msg_len];
        if stdin.read_exact(&mut payload).is_err() {
            break;
        }

        let parsed: Value = match serde_json::from_slice(&payload) {
            Ok(v) => v,
            Err(_) => {
                write_native_msg(&out_lock, &json!({ "ok": false, "error": "Malformed JSON" }));
                continue;
            }
        };

        let o = out_lock.clone();
        let tc = token_cache.clone();

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let req_id = parsed.get("req_id").cloned().unwrap_or(Value::Null);

            let Some(mut token) = get_cached_token(&tc, false) else {
                write_native_msg(
                    &o,
                    &json!({ "req_id": req_id, "ok": false, "error": "HyperPull engine not running" }),
                );
                return;
            };

            let action = parsed.get("action").and_then(|v| v.as_str()).unwrap_or("download");
            if action == "handshake" {
                let fresh = get_cached_token(&tc, true);
                match fresh {
                    Some(tok) => write_native_msg(
                        &o,
                        &json!({ "req_id": req_id, "ok": true, "token": tok, "ipc_ms": t0.elapsed().as_millis() as u64 }),
                    ),
                    None => write_native_msg(
                        &o,
                        &json!({ "req_id": req_id, "ok": false, "error": "HyperPull engine not running" }),
                    ),
                }
                return;
            }
            let is_probe = action == "probe";
            let path = if is_probe { "/api/v1/probe" } else { "/api/v1/downloads" };
            let timeout = if is_probe { 40 } else { 5 };

            let mut res = post_local_json(path, &token, &payload, timeout);

            // Auto-refresh token ONCE if hyperpull-core restarted (401)
            if let Ok((401, _)) = res {
                if let Some(fresh) = get_cached_token(&tc, true) {
                    token = fresh;
                    res = post_local_json(path, &token, &payload, timeout);
                }
            }

            let elapsed_ms = t0.elapsed().as_millis() as u64;
            match res {
                Ok((status, body_bytes)) if (200..300).contains(&status) => {
                    let body: Value = serde_json::from_slice(&body_bytes).unwrap_or_else(|_| json!({ "ok": true }));
                    if is_probe {
                        write_native_msg(&o, &json!({ "req_id": req_id, "ok": true, "ipc_ms": elapsed_ms, "probe": body }));
                    } else {
                        write_native_msg(&o, &json!({ "req_id": req_id, "ok": true, "ipc_ms": elapsed_ms, "job": body }));
                    }
                }
                Ok((status, body_bytes)) => {
                    let err_txt = String::from_utf8_lossy(&body_bytes).to_string();
                    write_native_msg(&o, &json!({ "req_id": req_id, "ok": false, "status": status, "error": err_txt }));
                }
                Err(e) => {
                    write_native_msg(&o, &json!({ "req_id": req_id, "ok": false, "error": format!("Engine unreachable: {e}") }));
                }
            }
        });
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decode_chunked_http_body() {
        let wire = b"5\r\nHello\r\n7\r\n, World\r\n0\r\n\r\n";
        assert_eq!(decode_chunked(wire), b"Hello, World");
    }
}
