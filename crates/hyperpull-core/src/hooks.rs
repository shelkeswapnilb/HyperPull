use crate::db::AppSettings;
use crate::media_convert::new_hidden_cmd;
use crate::security::{strip_verbatim_prefix, validate_url_ssrf};
use anyhow::Result;
use reqwest::Client;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HookContext {
    pub job_id: String,
    pub filename: String,
    pub dest_path: String,
    pub dir: String,
    pub category: String,
    pub url: String,
    pub total_bytes: u64,
    pub peak_bps: u64,
    pub sha256: String,
}

/// Strips Windows cmd.exe shell metacharacters so untrusted filenames/URLs can never inject OS commands.
pub fn sanitize_hook_value(raw: &str) -> String {
    raw.chars()
        .filter(|&c| {
            !matches!(
                c,
                '&' | '|' | '<' | '>' | '^' | '%' | '!' | ';' | '`' | '"' | '\'' | '\r' | '\n' | '\0'
            ) && !c.is_control()
        })
        .collect()
}

pub fn expand_hook_template(template: &str, ctx: &HookContext) -> String {
    template
        .replace("{file}", &sanitize_hook_value(&ctx.dest_path))
        .replace("{dir}", &sanitize_hook_value(&ctx.dir))
        .replace("{filename}", &sanitize_hook_value(&ctx.filename))
        .replace("{sha256}", &sanitize_hook_value(&ctx.sha256))
        .replace("{category}", &sanitize_hook_value(&ctx.category))
        .replace("{url}", &sanitize_hook_value(&ctx.url))
}

pub async fn send_webhook_notification(
    client: &Client,
    webhook_url: &str,
    allow_lan: bool,
    event_name: &str,
    ctx: &HookContext,
) -> Result<()> {
    let valid = validate_url_ssrf(webhook_url.trim(), allow_lan).await?;
    let mb = ctx.total_bytes as f64 / 1_048_576.0;
    let peak_mbps = ctx.peak_bps as f64 / 1_048_576.0;
    let summary = format!(
        "HyperPull {event_name}: {} ({:.2} MB, Peak {:.2} MB/s) -> {}",
        ctx.filename, mb, peak_mbps, ctx.category
    );
    let payload = json!({
        "event": event_name,
        "content": summary,
        "text": summary,
        "id": ctx.job_id,
        "filename": ctx.filename,
        "dest_path": ctx.dest_path,
        "category": ctx.category,
        "total_bytes": ctx.total_bytes,
        "peak_mbps": (peak_mbps * 100.0).round() / 100.0,
        "sha256": ctx.sha256
    });
    tokio::time::timeout(
        Duration::from_secs(10),
        client.post(valid.as_str()).json(&payload).send(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("Webhook request timed out"))??
    .error_for_status()?;
    Ok(())
}

pub fn spawn_post_download_hooks(
    client: Client,
    settings: AppSettings,
    final_path: &Path,
    job_id: String,
    category: String,
    url: String,
    total_bytes: u64,
    peak_bps: u64,
    sha256: String,
) {
    let webhook = settings.webhook_url.trim().to_string();
    let cmd_tpl = settings.post_download_cmd.trim().to_string();
    if webhook.is_empty() && cmd_tpl.is_empty() {
        return;
    }

    let clean_path = strip_verbatim_prefix(final_path);
    let filename = clean_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("download")
        .to_string();
    let dir = clean_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let ctx = HookContext {
        job_id,
        filename,
        dest_path: clean_path.to_string_lossy().to_string(),
        dir,
        category,
        url,
        total_bytes,
        peak_bps,
        sha256,
    };

    tokio::spawn(async move {
        if !webhook.is_empty() {
            let _ = send_webhook_notification(&client, &webhook, settings.allow_lan, "download.completed", &ctx).await;
        }
        if !cmd_tpl.is_empty() {
            let expanded = expand_hook_template(&cmd_tpl, &ctx);
            #[cfg(target_os = "windows")]
            {
                let _ = tokio::time::timeout(
                    Duration::from_secs(30),
                    new_hidden_cmd(Path::new("cmd.exe"))
                        .args(["/C", &expanded])
                        .status(),
                )
                .await;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_hook_template_placeholders() {
        let ctx = HookContext {
            job_id: "j1".into(),
            filename: "report.pdf".into(),
            dest_path: r"C:\Downloads\Documents\report.pdf".into(),
            dir: r"C:\Downloads\Documents".into(),
            category: "Documents".into(),
            url: "https://example.com/report.pdf".into(),
            total_bytes: 2048,
            peak_bps: 10_485_760,
            sha256: "abc123".into(),
        };
        let cmd = expand_hook_template("echo \"{filename}\" in \"{dir}\" [{category}] {sha256}", &ctx);
        assert_eq!(cmd, "echo \"report.pdf\" in \"C:\\Downloads\\Documents\" [Documents] abc123");
    }

    #[test]
    fn test_expand_hook_template_blocks_cmd_injection() {
        let ctx = HookContext {
            job_id: "j2".into(),
            filename: "evil\"&calc.exe|%USERPROFILE%^>.mp4".into(),
            dest_path: r"C:\Downloads\evil&calc.mp4".into(),
            dir: r"C:\Downloads".into(),
            category: "Video".into(),
            url: "https://evil.example/x.mp4?a=1&b=2|whoami".into(),
            total_bytes: 1024,
            peak_bps: 1024,
            sha256: "deadbeef".into(),
        };
        let expanded = expand_hook_template("notify.exe \"{filename}\" \"{url}\"", &ctx);
        for bad in ['&', '|', '<', '>', '^', '%', '!', ';', '`', '\r', '\n'] {
            assert!(!expanded.contains(bad), "Shell metacharacter `{bad}` leaked into: {expanded}");
        }
        assert!(!expanded.contains("evil\"&"));
    }
}
