use crate::engine::DownloadJob;
use crate::security::verify_token;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

pub fn extract_rpc_auth<'a>(params: &'a [Value]) -> (Option<&'a str>, &'a [Value]) {
    if let Some(first) = params.first().and_then(|v| v.as_str()) {
        if let Some(tok) = first.strip_prefix("token:") {
            return (Some(tok), &params[1..]);
        }
    }
    (None, params)
}

pub fn check_rpc_token(header_tok: Option<&str>, param_tok: Option<&str>, expected: &str) -> bool {
    if let Some(h) = header_tok {
        if verify_token(h, expected) {
            return true;
        }
    }
    if let Some(p) = param_tok {
        if verify_token(p, expected) {
            return true;
        }
    }
    false
}

pub fn job_to_aria2_status(job: &DownloadJob) -> Value {
    let st = job.status.lock().clone();
    let aria_status = match st.as_str() {
        "Completed" => "complete",
        "Paused" => "paused",
        "Queued" | "Scheduled" => "waiting",
        "Cancelled" => "removed",
        s if s.starts_with("Error") => "error",
        _ => "active",
    };
    json!({
        "gid": job.id,
        "status": aria_status,
        "totalLength": job.total_bytes.load(Ordering::Relaxed).to_string(),
        "completedLength": job.downloaded_bytes.load(Ordering::Relaxed).to_string(),
        "downloadSpeed": job.speed_bps.load(Ordering::Relaxed).to_string(),
        "connections": job.active_sockets.load(Ordering::Relaxed).to_string(),
        "dir": job.dest_path.lock().clone(),
        "files": [{
            "index": "1",
            "path": job.dest_path.lock().clone(),
            "length": job.total_bytes.load(Ordering::Relaxed).to_string(),
            "completedLength": job.downloaded_bytes.load(Ordering::Relaxed).to_string(),
            "selected": "true",
            "uris": [{ "uri": job.url.lock().clone(), "status": "used" }]
        }]
    })
}

pub fn rpc_ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn rpc_err(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn supported_rpc_methods() -> Value {
    json!([
        "aria2.addUri",
        "aria2.pause",
        "aria2.pauseAll",
        "aria2.unpause",
        "aria2.unpauseAll",
        "aria2.remove",
        "aria2.tellActive",
        "aria2.tellWaiting",
        "aria2.tellStopped",
        "aria2.getGlobalStat",
        "aria2.getVersion",
        "system.listMethods"
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rpc_token_extraction_and_verify() {
        let params = vec![json!("token:secret123"), json!(["https://example.com/a.pdf"])];
        let (tok, rest) = extract_rpc_auth(&params);
        assert_eq!(tok, Some("secret123"));
        assert_eq!(rest.len(), 1);
        assert!(check_rpc_token(None, tok, "secret123"));
        assert!(!check_rpc_token(None, tok, "wrong"));
    }

    #[test]
    fn test_rpc_envelope_helpers() {
        let ok = rpc_ok(json!(1), json!("v9.0.0"));
        assert_eq!(ok["jsonrpc"], "2.0");
        assert_eq!(ok["result"], "v9.0.0");
        let err = rpc_err(json!("req1"), -32601, "Method not found");
        assert_eq!(err["error"]["code"], -32601);
    }
}
