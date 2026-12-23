use crate::security::{matches_routing_pattern, normalize_tags};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

fn default_true() -> bool {
    true
}
fn default_max_concurrent() -> usize {
    3
}
fn default_sched_start() -> String {
    "00:00".to_string()
}
fn default_sched_stop() -> String {
    "07:00".to_string()
}
fn default_alt_speed_start() -> String {
    "23:00".to_string()
}
fn default_alt_speed_stop() -> String {
    "07:00".to_string()
}
fn default_auto_retry_max() -> u32 {
    3
}
fn default_auto_retry_delay() -> u64 {
    15
}
fn default_rss_interval() -> u64 {
    30
}
fn default_sched_days() -> String {
    "Mon,Tue,Wed,Thu,Fri,Sat,Sun".to_string()
}
fn default_conflict_policy() -> String {
    "rename".to_string()
}
fn default_none() -> String {
    "none".to_string()
}
fn default_smart_preset() -> String {
    "1080p_mp4".to_string()
}
fn default_lan_port() -> u16 {
    49218
}
fn default_min_free_disk_mb() -> u64 {
    512
}
fn default_lan_pin() -> String {
    crate::remote::generate_six_digit_pin()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedSegment {
    pub lane_id: usize,
    pub start: u64,
    pub current: u64,
    pub end: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedJob {
    pub id: String,
    pub url: String,
    pub filename: String,
    pub dest_path: String,
    pub host: String,
    pub category: String,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub status: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub sha256: Option<String>,
    pub max_connections: usize,
    pub media_type: String,
    pub format_id: Option<String>,
    pub output_format: Option<String>,
    pub sequential: bool,
    pub expected_checksum: Option<String>,
    pub checksum_status: String,
    pub tags: Vec<String>,
    pub custom_save_dir: Option<String>,
    pub mirrors: Vec<String>,
    pub priority: u8,
    pub queue_order: i64,
    pub queue_id: String,
    pub headers: HashMap<String, String>,
    pub segments: Vec<PersistedSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivePasswordSummary {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct ArchivePasswordSecret {
    #[allow(dead_code)]
    pub id: String,
    #[allow(dead_code)]
    pub label: String,
    pub password_dpapi_hex: String,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteCookieSummary {
    pub domain: String,
    pub cookie_count: usize,
}

#[derive(Debug, Clone)]
pub struct SiteCookieSecret {
    pub domain: String,
    pub cookie_dpapi_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteLoginSummary {
    pub domain: String,
    pub username: String,
}

#[derive(Debug, Clone)]
pub struct SiteLoginSecret {
    pub domain: String,
    pub username: String,
    pub password_dpapi_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostRule {
    pub domain: String,
    pub max_connections: usize,
    pub protocol: String,
    pub skip_capture: bool,
    #[serde(default)]
    pub connect_delay_ms: u64,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub custom_headers: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RssFeedRule {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub include_pattern: String,
    #[serde(default)]
    pub exclude_pattern: String,
    #[serde(default)]
    pub save_dir: String,
    #[serde(default)]
    pub auto_tags: Vec<String>,
    #[serde(default = "default_rss_interval")]
    pub poll_interval_mins: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub last_checked_at: i64,
    #[serde(default)]
    pub last_error: String,
    #[serde(default)]
    pub items_queued_count: u64,
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadQueue {
    pub id: String,
    pub name: String,
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent: usize,
    #[serde(default)]
    pub speed_limit_mbps: f64,
    #[serde(default)]
    pub schedule_enabled: bool,
    #[serde(default = "default_sched_start")]
    pub schedule_start: String,
    #[serde(default = "default_sched_stop")]
    pub schedule_stop: String,
    #[serde(default = "default_sched_days")]
    pub schedule_days: String,
    #[serde(default = "default_none")]
    pub on_complete: String,
    #[serde(default)]
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoutingRule {
    pub id: String,
    pub name: String,
    pub match_field: String,
    pub pattern: String,
    pub save_dir: String,
    pub add_tags: Vec<String>,
    pub max_connections: Option<usize>,
}


#[derive(Debug, Clone, Serialize)]
pub struct CategoryStat {
    pub category: String,
    pub count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HostStat {
    pub host: String,
    pub count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferRecord {
    pub id: String,
    pub completed_at: i64,
    pub host: String,
    pub category: String,
    pub bytes: u64,
    pub peak_bps: u64,
    pub duration_secs: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct TransferAnalytics {
    pub today_bytes: u64,
    pub week_bytes: u64,
    pub all_time_bytes: u64,
    pub total_completed: u64,
    pub all_time_peak_bps: u64,
    pub by_category: Vec<CategoryStat>,
    pub top_hosts: Vec<HostStat>,
    pub recent_transfers: Vec<TransferRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub download_dir: String,
    pub default_connections: usize,
    pub speed_limit_mbps: f64,
    pub proxy_url: String,
    pub allow_lan: bool,
    pub auto_defender_scan: bool,
    #[serde(default = "default_true")]
    pub auto_compress_ts: bool,
    #[serde(default)]
    pub extension_ids: String,
    #[serde(default = "default_max_concurrent")]
    pub max_concurrent_downloads: usize,
    #[serde(default)]
    pub schedule_enabled: bool,
    #[serde(default = "default_sched_start")]
    pub schedule_start: String,
    #[serde(default = "default_sched_stop")]
    pub schedule_stop: String,
    #[serde(default = "default_sched_days")]
    pub schedule_days: String,
    #[serde(default = "default_none")]
    pub on_queue_complete: String,
    #[serde(default)]
    pub ytdlp_cookies_browser: String,
    #[serde(default = "default_true")]
    pub enable_sounds: bool,
    #[serde(default)]
    pub auto_extract_archives: bool,
    #[serde(default)]
    pub delete_archive_after_extract: bool,
    #[serde(default)]
    pub smart_mode_enabled: bool,
    #[serde(default = "default_smart_preset")]
    pub smart_mode_preset: String,
    #[serde(default)]
    pub smart_mode_dir: String,
    #[serde(default)]
    pub lan_remote_enabled: bool,
    #[serde(default = "default_lan_port")]
    pub lan_remote_port: u16,
    #[serde(default = "default_lan_pin")]
    pub lan_remote_pin: String,
    #[serde(default)]
    pub torrent_seed_ratio: f64,
    #[serde(default = "default_min_free_disk_mb")]
    pub min_free_disk_mb: u64,
    #[serde(default)]
    pub webhook_url: String,
    #[serde(default)]
    pub post_download_cmd: String,
    #[serde(default)]
    pub skip_duplicate_urls: bool,
    #[serde(default)]
    pub alt_speed_enabled: bool,
    #[serde(default)]
    pub alt_speed_limit_mbps: f64,
    #[serde(default = "default_alt_speed_start")]
    pub alt_speed_start: String,
    #[serde(default = "default_alt_speed_stop")]
    pub alt_speed_stop: String,
    #[serde(default = "default_auto_retry_max")]
    pub auto_retry_max: u32,
    #[serde(default = "default_auto_retry_delay")]
    pub auto_retry_delay_secs: u64,
    #[serde(default)]
    pub watch_dir: String,
    #[serde(default = "default_conflict_policy")]
    pub file_conflict_policy: String,
    #[serde(default)]
    pub category_dirs: HashMap<String, String>,
    #[serde(default)]
    pub auto_prune_completed_days: u32,
    #[serde(default)]
    pub ytdlp_embed_subs: bool,
    #[serde(default)]
    pub ytdlp_embed_thumbnail: bool,
    #[serde(default)]
    pub ytdlp_embed_chapters: bool,
    #[serde(default = "default_none")]
    pub ytdlp_sponsorblock: String,
}

impl AppSettings {
    pub fn default_with_dir(download_dir: String) -> Self {
        Self {
            download_dir,
            default_connections: 16,
            speed_limit_mbps: 0.0,
            proxy_url: String::new(),
            allow_lan: false,
            auto_defender_scan: true,
            auto_compress_ts: true,
            extension_ids: String::new(),
            max_concurrent_downloads: 3,
            schedule_enabled: false,
            schedule_start: "00:00".to_string(),
            schedule_stop: "07:00".to_string(),
            schedule_days: "Mon,Tue,Wed,Thu,Fri,Sat,Sun".to_string(),
            on_queue_complete: "none".to_string(),
            ytdlp_cookies_browser: String::new(),
            enable_sounds: true,
            auto_extract_archives: false,
            delete_archive_after_extract: false,
            smart_mode_enabled: false,
            smart_mode_preset: "1080p_mp4".to_string(),
            smart_mode_dir: String::new(),
            lan_remote_enabled: false,
            lan_remote_port: 49218,
            lan_remote_pin: default_lan_pin(),
            torrent_seed_ratio: 0.0,
            min_free_disk_mb: 512,
            webhook_url: String::new(),
            post_download_cmd: String::new(),
            skip_duplicate_urls: false,
            alt_speed_enabled: false,
            alt_speed_limit_mbps: 0.0,
            alt_speed_start: "23:00".to_string(),
            alt_speed_stop: "07:00".to_string(),
            auto_retry_max: 3,
            auto_retry_delay_secs: 15,
            watch_dir: String::new(),
            file_conflict_policy: "rename".to_string(),
            category_dirs: HashMap::new(),
            auto_prune_completed_days: 0,
            ytdlp_embed_subs: false,
            ytdlp_embed_thumbnail: false,
            ytdlp_embed_chapters: false,
            ytdlp_sponsorblock: "none".to_string(),
        }
    }
}

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(db_path: &Path) -> Result<Self> {
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent).context("Failed to create DB directory")?;
        }
        let conn = Connection::open(db_path).context("Failed to open SQLite database")?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;
             CREATE TABLE IF NOT EXISTS downloads (
                id TEXT PRIMARY KEY,
                url TEXT NOT NULL,
                filename TEXT NOT NULL,
                dest_path TEXT NOT NULL,
                host TEXT NOT NULL,
                category TEXT NOT NULL,
                total_bytes INTEGER NOT NULL,
                downloaded_bytes INTEGER NOT NULL,
                status TEXT NOT NULL,
                etag TEXT,
                last_modified TEXT,
                sha256 TEXT,
                max_connections INTEGER NOT NULL,
                media_type TEXT NOT NULL,
                headers_json TEXT NOT NULL,
                segments_json TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS site_logins (
                domain TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                password_dpapi_hex TEXT NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS host_rules (
                domain TEXT PRIMARY KEY,
                max_connections INTEGER NOT NULL,
                protocol TEXT NOT NULL,
                skip_capture INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS routing_rules (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                match_field TEXT NOT NULL,
                pattern TEXT NOT NULL,
                save_dir TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                max_connections INTEGER,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS archive_passwords (
                id TEXT PRIMARY KEY,
                label TEXT NOT NULL,
                password_dpapi_hex TEXT NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS transfer_history (
                id TEXT PRIMARY KEY,
                completed_at INTEGER NOT NULL,
                host TEXT NOT NULL,
                category TEXT NOT NULL,
                bytes INTEGER NOT NULL,
                peak_bps INTEGER NOT NULL,
                duration_secs REAL NOT NULL
             );
             CREATE TABLE IF NOT EXISTS rss_feeds (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                url TEXT NOT NULL,
                include_pattern TEXT NOT NULL DEFAULT '',
                exclude_pattern TEXT NOT NULL DEFAULT '',
                save_dir TEXT NOT NULL DEFAULT '',
                auto_tags_json TEXT NOT NULL DEFAULT '[]',
                poll_interval_mins INTEGER NOT NULL DEFAULT 30,
                enabled INTEGER NOT NULL DEFAULT 1,
                last_checked_at INTEGER NOT NULL DEFAULT 0,
                last_error TEXT NOT NULL DEFAULT '',
                items_queued_count INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS rss_seen_items (
                feed_id TEXT NOT NULL,
                item_guid TEXT NOT NULL,
                seen_at INTEGER NOT NULL,
                PRIMARY KEY (feed_id, item_guid)
             );
             CREATE TABLE IF NOT EXISTS site_cookies (
                domain TEXT PRIMARY KEY,
                cookie_count INTEGER NOT NULL DEFAULT 1,
                cookie_dpapi_hex TEXT NOT NULL,
                updated_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS download_queues (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                max_concurrent INTEGER NOT NULL DEFAULT 3,
                speed_limit_mbps REAL NOT NULL DEFAULT 0.0,
                schedule_enabled INTEGER NOT NULL DEFAULT 0,
                schedule_start TEXT NOT NULL DEFAULT '00:00',
                schedule_stop TEXT NOT NULL DEFAULT '07:00',
                schedule_days TEXT NOT NULL DEFAULT 'Mon,Tue,Wed,Thu,Fri,Sat,Sun',
                on_complete TEXT NOT NULL DEFAULT 'none',
                paused INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
             );",
        )
        .context("Failed to initialize SQLite schema")?;

        for sql in [
            "ALTER TABLE downloads ADD COLUMN format_id TEXT",
            "ALTER TABLE downloads ADD COLUMN output_format TEXT",
            "ALTER TABLE downloads ADD COLUMN sequential INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE downloads ADD COLUMN expected_checksum TEXT",
            "ALTER TABLE downloads ADD COLUMN checksum_status TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE downloads ADD COLUMN tags_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE downloads ADD COLUMN custom_save_dir TEXT",
            "ALTER TABLE downloads ADD COLUMN mirrors_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE host_rules ADD COLUMN connect_delay_ms INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE host_rules ADD COLUMN proxy_url TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE downloads ADD COLUMN priority INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE host_rules ADD COLUMN custom_headers_json TEXT NOT NULL DEFAULT '{}'",
            "ALTER TABLE downloads ADD COLUMN queue_order INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE downloads ADD COLUMN queue_id TEXT NOT NULL DEFAULT 'main'",
        ] {
            let _ = conn.execute(sql, []);
        }

        let now_seed = now_unix();
        let _ = conn.execute(
            "INSERT OR IGNORE INTO download_queues (
                id, name, max_concurrent, speed_limit_mbps, schedule_enabled,
                schedule_start, schedule_stop, schedule_days, on_complete, paused, updated_at
             ) VALUES ('main', 'Main Queue', 3, 0.0, 0, '00:00', '07:00', 'Mon,Tue,Wed,Thu,Fri,Sat,Sun', 'none', 0, ?1)",
            params![now_seed],
        );
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn upsert_job(&self, job: &PersistedJob) -> Result<()> {
        let now = now_unix();
        let mut safe_headers = job.headers.clone();
        safe_headers.remove("authorization");
        let headers_json = serde_json::to_string(&safe_headers)?;
        let segments_json = serde_json::to_string(&job.segments)?;
        let tags_json = serde_json::to_string(&job.tags)?;
        let mirrors_json = serde_json::to_string(&job.mirrors)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO downloads (
                id, url, filename, dest_path, host, category,
                total_bytes, downloaded_bytes, status, etag, last_modified,
                sha256, max_connections, media_type, headers_json, segments_json,
                created_at, updated_at, format_id, output_format,
                sequential, expected_checksum, checksum_status, tags_json, custom_save_dir, mirrors_json, priority, queue_order, queue_id
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29)
             ON CONFLICT(id) DO UPDATE SET
                url = excluded.url,
                filename = excluded.filename,
                dest_path = excluded.dest_path,
                total_bytes = excluded.total_bytes,
                downloaded_bytes = excluded.downloaded_bytes,
                status = excluded.status,
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                sha256 = excluded.sha256,
                max_connections = excluded.max_connections,
                media_type = excluded.media_type,
                headers_json = excluded.headers_json,
                segments_json = excluded.segments_json,
                updated_at = excluded.updated_at,
                format_id = excluded.format_id,
                output_format = excluded.output_format,
                sequential = excluded.sequential,
                expected_checksum = excluded.expected_checksum,
                checksum_status = excluded.checksum_status,
                tags_json = excluded.tags_json,
                custom_save_dir = excluded.custom_save_dir,
                mirrors_json = excluded.mirrors_json,
                priority = excluded.priority,
                queue_order = excluded.queue_order,
                queue_id = excluded.queue_id",
            params![
                job.id,
                job.url,
                job.filename,
                job.dest_path,
                job.host,
                job.category,
                job.total_bytes as i64,
                job.downloaded_bytes as i64,
                job.status,
                job.etag,
                job.last_modified,
                job.sha256,
                job.max_connections as i64,
                job.media_type,
                headers_json,
                segments_json,
                now,
                now,
                job.format_id,
                job.output_format,
                if job.sequential { 1i64 } else { 0i64 },
                job.expected_checksum,
                job.checksum_status,
                tags_json,
                job.custom_save_dir,
                mirrors_json,
                job.priority.min(2) as i64,
                job.queue_order,
                if job.queue_id.trim().is_empty() { "main" } else { job.queue_id.trim() },
            ],
        )?;
        Ok(())
    }

    pub fn load_all_jobs(&self) -> Result<Vec<PersistedJob>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, url, filename, dest_path, host, category,
                    total_bytes, downloaded_bytes, status, etag, last_modified,
                    sha256, max_connections, media_type, headers_json, segments_json,
                    format_id, output_format, sequential, expected_checksum,
                    checksum_status, tags_json, custom_save_dir, mirrors_json, priority, queue_order, queue_id
             FROM downloads
             ORDER BY created_at DESC",
        )?;

        let rows = stmt.query_map([], |row| {
            let headers_str: String = row.get(14)?;
            let segments_str: String = row.get(15)?;
            let mut status: String = row.get(8)?;
            if matches!(
                status.as_str(),
                "Downloading" | "Probing" | "Queued" | "Retry Scheduled" | "Muxing" | "Compressing MP4" | "Extracting"
            ) {
                status = "Paused".to_string();
            }
            let tags_str: String = row.get(21).unwrap_or_else(|_| "[]".into());
            let mirrors_str: String = row.get(23).unwrap_or_else(|_| "[]".into());
            Ok(PersistedJob {
                id: row.get(0)?,
                url: row.get(1)?,
                filename: row.get(2)?,
                dest_path: row.get(3)?,
                host: row.get(4)?,
                category: row.get(5)?,
                total_bytes: row.get::<_, i64>(6)?.max(0) as u64,
                downloaded_bytes: row.get::<_, i64>(7)?.max(0) as u64,
                status,
                etag: row.get(9)?,
                last_modified: row.get(10)?,
                sha256: row.get(11)?,
                max_connections: row.get::<_, i64>(12)?.clamp(1, 64) as usize,
                media_type: row.get(13)?,
                format_id: row.get(16).ok().flatten(),
                output_format: row.get(17).ok().flatten(),
                sequential: row.get::<_, i64>(18).unwrap_or(0) != 0,
                expected_checksum: row.get(19).ok().flatten(),
                checksum_status: row.get(20).unwrap_or_default(),
                tags: serde_json::from_str(&tags_str).unwrap_or_default(),
                custom_save_dir: row.get(22).ok().flatten(),
                mirrors: serde_json::from_str(&mirrors_str).unwrap_or_default(),
                priority: row.get::<_, i64>(24).unwrap_or(1).clamp(0, 2) as u8,
                queue_order: row.get::<_, i64>(25).unwrap_or(0),
                queue_id: row.get::<_, String>(26).ok().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "main".into()),
                headers: serde_json::from_str(&headers_str).unwrap_or_default(),
                segments: serde_json::from_str(&segments_str).unwrap_or_default(),
            })
        })?;

        let mut list = Vec::new();
        for item in rows {
            list.push(item?);
        }
        Ok(list)
    }


    /// Removes completed download metadata rows older than `max_age_days` (never touches files on disk).
    pub fn prune_old_completed_jobs(&self, max_age_days: u32) -> Result<Vec<String>> {
        if max_age_days == 0 {
            return Ok(Vec::new());
        }
        let cutoff = now_unix().saturating_sub((max_age_days as i64) * 86_400);
        let conn = self.conn.lock();
        let mut ids = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id FROM downloads WHERE status = 'Completed' AND updated_at < ?1",
            )?;
            let rows = stmt.query_map(params![cutoff], |r| r.get::<_, String>(0))?;
            for item in rows {
                ids.push(item?);
            }
        }
        if !ids.is_empty() {
            conn.execute(
                "DELETE FROM downloads WHERE status = 'Completed' AND updated_at < ?1",
                params![cutoff],
            )?;
        }
        Ok(ids)
    }

    pub fn delete_job(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM downloads WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn load_settings(&self, fallback_dir: String) -> AppSettings {
        let conn = self.conn.lock();
        let res: rusqlite::Result<String> = conn.query_row(
            "SELECT value FROM settings WHERE key = 'app_settings'",
            [],
            |r| r.get(0),
        );
        match res {
            Ok(json_str) => serde_json::from_str(&json_str)
                .unwrap_or_else(|_| AppSettings::default_with_dir(fallback_dir)),
            Err(_) => AppSettings::default_with_dir(fallback_dir),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let json_str = serde_json::to_string(settings)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('app_settings', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![json_str],
        )?;
        Ok(())
    }

    pub fn list_site_logins(&self) -> Result<Vec<SiteLoginSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT domain, username FROM site_logins ORDER BY domain ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(SiteLoginSummary {
                domain: r.get(0)?,
                username: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_site_login(&self, domain: &str, username: &str, password_dpapi_hex: &str) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO site_logins (domain, username, password_dpapi_hex, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(domain) DO UPDATE SET
                username = excluded.username,
                password_dpapi_hex = excluded.password_dpapi_hex,
                updated_at = excluded.updated_at",
            params![domain, username, password_dpapi_hex, now],
        )?;
        Ok(())
    }

    pub fn delete_site_login(&self, domain: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM site_logins WHERE domain = ?1", params![domain])?;
        Ok(())
    }

    pub fn find_matching_login(&self, host: &str) -> Option<SiteLoginSecret> {
        let target = host.trim().to_ascii_lowercase();
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT domain, username, password_dpapi_hex FROM site_logins")
            .ok()?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SiteLoginSecret {
                    domain: r.get(0)?,
                    username: r.get(1)?,
                    password_dpapi_hex: r.get(2)?,
                })
            })
            .ok()?;

        let mut best: Option<SiteLoginSecret> = None;
        for row in rows.flatten() {
            let d = row.domain.to_ascii_lowercase();
            let matched = target == d || target.ends_with(&format!(".{d}"));
            if matched {
                if best.as_ref().map(|b| d.len() > b.domain.len()).unwrap_or(true) {
                    best = Some(row);
                }
            }
        }
        best
    }

    pub fn list_host_rules(&self) -> Result<Vec<HostRule>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT domain, max_connections, protocol, skip_capture, connect_delay_ms, proxy_url, custom_headers_json FROM host_rules ORDER BY domain ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let hdr_str: String = r.get(6).unwrap_or_else(|_| "{}".into());
            Ok(HostRule {
                domain: r.get(0)?,
                max_connections: r.get::<_, i64>(1)?.clamp(1, 64) as usize,
                protocol: r.get(2)?,
                skip_capture: r.get::<_, i64>(3)? != 0,
                connect_delay_ms: r.get::<_, i64>(4).unwrap_or(0).clamp(0, 10_000) as u64,
                proxy_url: r.get::<_, String>(5).unwrap_or_default(),
                custom_headers: serde_json::from_str(&hdr_str).unwrap_or_default(),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_host_rule(&self, rule: &HostRule) -> Result<()> {
        let now = now_unix();
        let hdr_json = serde_json::to_string(&rule.custom_headers).unwrap_or_else(|_| "{}".into());
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO host_rules (domain, max_connections, protocol, skip_capture, connect_delay_ms, proxy_url, custom_headers_json, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(domain) DO UPDATE SET
                max_connections = excluded.max_connections,
                protocol = excluded.protocol,
                skip_capture = excluded.skip_capture,
                connect_delay_ms = excluded.connect_delay_ms,
                proxy_url = excluded.proxy_url,
                custom_headers_json = excluded.custom_headers_json,
                updated_at = excluded.updated_at",
            params![
                rule.domain,
                rule.max_connections.clamp(1, 64) as i64,
                rule.protocol,
                if rule.skip_capture { 1i64 } else { 0i64 },
                rule.connect_delay_ms.min(10_000) as i64,
                rule.proxy_url.trim(),
                hdr_json,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_host_rule(&self, domain: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM host_rules WHERE domain = ?1", params![domain])?;
        Ok(())
    }

    pub fn find_matching_host_rule(&self, host: &str) -> Option<HostRule> {
        let target = host.trim().to_ascii_lowercase();
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT domain, max_connections, protocol, skip_capture, connect_delay_ms, proxy_url, custom_headers_json FROM host_rules")
            .ok()?;
        let rows = stmt
            .query_map([], |r| {
                let hdr_str: String = r.get(6).unwrap_or_else(|_| "{}".into());
                Ok(HostRule {
                    domain: r.get(0)?,
                    max_connections: r.get::<_, i64>(1)?.clamp(1, 64) as usize,
                    protocol: r.get(2)?,
                    skip_capture: r.get::<_, i64>(3)? != 0,
                    connect_delay_ms: r.get::<_, i64>(4).unwrap_or(0).clamp(0, 10_000) as u64,
                    proxy_url: r.get::<_, String>(5).unwrap_or_default(),
                    custom_headers: serde_json::from_str(&hdr_str).unwrap_or_default(),
                })
            })
            .ok()?;

        let mut best: Option<HostRule> = None;
        for row in rows.flatten() {
            let d = row.domain.to_ascii_lowercase();
            let matched = target == d || target.ends_with(&format!(".{d}"));
            if matched {
                if best.as_ref().map(|b| d.len() > b.domain.len()).unwrap_or(true) {
                    best = Some(row);
                }
            }
        }
        best
    }

    pub fn list_routing_rules(&self) -> Result<Vec<RoutingRule>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, match_field, pattern, save_dir, tags_json, max_connections
             FROM routing_rules ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let tags_str: String = r.get(5)?;
            let mc: Option<i64> = r.get(6)?;
            Ok(RoutingRule {
                id: r.get(0)?,
                name: r.get(1)?,
                match_field: r.get(2)?,
                pattern: r.get(3)?,
                save_dir: r.get(4)?,
                add_tags: serde_json::from_str(&tags_str).unwrap_or_default(),
                max_connections: mc.map(|v| v.clamp(1, 64) as usize),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_routing_rule(&self, rule: &RoutingRule) -> Result<()> {
        let now = now_unix();
        let tags_json = serde_json::to_string(&normalize_tags(&rule.add_tags))?;
        let mc = rule.max_connections.map(|v| v.clamp(1, 64) as i64);
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO routing_rules (id, name, match_field, pattern, save_dir, tags_json, max_connections, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                match_field = excluded.match_field,
                pattern = excluded.pattern,
                save_dir = excluded.save_dir,
                tags_json = excluded.tags_json,
                max_connections = excluded.max_connections,
                updated_at = excluded.updated_at",
            params![
                rule.id,
                rule.name,
                rule.match_field,
                rule.pattern,
                rule.save_dir,
                tags_json,
                mc,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_routing_rule(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM routing_rules WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn evaluate_routing_rules(
        &self,
        filename: &str,
        url: &str,
        host: &str,
    ) -> (Option<String>, Vec<String>, Option<usize>) {
        let rules = match self.list_routing_rules() {
            Ok(r) => r,
            Err(_) => return (None, Vec::new(), None),
        };
        let mut custom_dir: Option<String> = None;
        let mut tags: Vec<String> = Vec::new();
        let mut lanes: Option<usize> = None;

        for r in rules {
            let target = match r.match_field.as_str() {
                "url" => url,
                "host" => host,
                _ => filename,
            };
            if matches_routing_pattern(&r.pattern, target) {
                if custom_dir.is_none() && !r.save_dir.trim().is_empty() {
                    custom_dir = Some(r.save_dir.trim().to_string());
                }
                if lanes.is_none() && r.max_connections.is_some() {
                    lanes = r.max_connections;
                }
                tags.extend(r.add_tags);
            }
        }
        (custom_dir, normalize_tags(&tags), lanes)
    }


    pub fn list_archive_passwords(&self) -> Result<Vec<ArchivePasswordSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id, label FROM archive_passwords ORDER BY label ASC")?;
        let rows = stmt.query_map([], |r| {
            Ok(ArchivePasswordSummary {
                id: r.get(0)?,
                label: r.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn list_archive_password_secrets(&self) -> Result<Vec<ArchivePasswordSecret>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, label, password_dpapi_hex FROM archive_passwords ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ArchivePasswordSecret {
                id: r.get(0)?,
                label: r.get(1)?,
                password_dpapi_hex: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_archive_password(&self, id: &str, label: &str, password_dpapi_hex: &str) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO archive_passwords (id, label, password_dpapi_hex, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                password_dpapi_hex = excluded.password_dpapi_hex,
                updated_at = excluded.updated_at",
            params![id, label, password_dpapi_hex, now],
        )?;
        Ok(())
    }

    pub fn delete_archive_password(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM archive_passwords WHERE id = ?1", params![id])?;
        Ok(())
    }


    pub fn record_transfer_stat(
        &self,
        id: &str,
        host: &str,
        category: &str,
        bytes: u64,
        peak_bps: u64,
        duration_secs: f64,
    ) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO transfer_history (id, completed_at, host, category, bytes, peak_bps, duration_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                now,
                host,
                category,
                bytes as i64,
                peak_bps as i64,
                duration_secs.max(0.01)
            ],
        )?;
        Ok(())
    }

    pub fn get_transfer_analytics(&self) -> Result<TransferAnalytics> {
        let now = now_unix();
        let day_cutoff = now.saturating_sub(86_400);
        let week_cutoff = now.saturating_sub(7 * 86_400);
        let conn = self.conn.lock();

        let (today_bytes, week_bytes, all_time_bytes, total_completed, all_time_peak_bps): (
            i64,
            i64,
            i64,
            i64,
            i64,
        ) = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN completed_at >= ?1 THEN bytes ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN completed_at >= ?2 THEN bytes ELSE 0 END), 0),
                COALESCE(SUM(bytes), 0),
                COUNT(*),
                COALESCE(MAX(peak_bps), 0)
             FROM transfer_history",
            params![day_cutoff, week_cutoff],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?;

        let mut by_category = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT category, COUNT(*), COALESCE(SUM(bytes), 0)
                 FROM transfer_history
                 GROUP BY category
                 ORDER BY SUM(bytes) DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(CategoryStat {
                    category: r.get(0)?,
                    count: r.get::<_, i64>(1)?.max(0) as u64,
                    total_bytes: r.get::<_, i64>(2)?.max(0) as u64,
                })
            })?;
            for item in rows {
                by_category.push(item?);
            }
        }

        let mut top_hosts = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT host, COUNT(*), COALESCE(SUM(bytes), 0)
                 FROM transfer_history
                 GROUP BY host
                 ORDER BY SUM(bytes) DESC
                 LIMIT 6",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(HostStat {
                    host: r.get(0)?,
                    count: r.get::<_, i64>(1)?.max(0) as u64,
                    total_bytes: r.get::<_, i64>(2)?.max(0) as u64,
                })
            })?;
            for item in rows {
                top_hosts.push(item?);
            }
        }

        let mut recent_transfers = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, completed_at, host, category, bytes, peak_bps, duration_secs
                 FROM transfer_history
                 ORDER BY completed_at DESC, rowid DESC
                 LIMIT 25",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(TransferRecord {
                    id: r.get(0)?,
                    completed_at: r.get(1)?,
                    host: r.get(2)?,
                    category: r.get(3)?,
                    bytes: r.get::<_, i64>(4)?.max(0) as u64,
                    peak_bps: r.get::<_, i64>(5)?.max(0) as u64,
                    duration_secs: r.get::<_, f64>(6)?.max(0.01),
                })
            })?;
            for item in rows {
                recent_transfers.push(item?);
            }
        }

        Ok(TransferAnalytics {
            today_bytes: today_bytes.max(0) as u64,
            week_bytes: week_bytes.max(0) as u64,
            all_time_bytes: all_time_bytes.max(0) as u64,
            total_completed: total_completed.max(0) as u64,
            all_time_peak_bps: all_time_peak_bps.max(0) as u64,
            by_category,
            top_hosts,
            recent_transfers,
        })
    }

    pub fn list_transfer_history(&self, limit: usize) -> Result<Vec<TransferRecord>> {
        let cap = limit.clamp(1, 5000) as i64;
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, completed_at, host, category, bytes, peak_bps, duration_secs
             FROM transfer_history
             ORDER BY completed_at DESC, rowid DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![cap], |r| {
            Ok(TransferRecord {
                id: r.get(0)?,
                completed_at: r.get(1)?,
                host: r.get(2)?,
                category: r.get(3)?,
                bytes: r.get::<_, i64>(4)?.max(0) as u64,
                peak_bps: r.get::<_, i64>(5)?.max(0) as u64,
                duration_secs: r.get::<_, f64>(6)?.max(0.01),
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }


    pub fn list_rss_feeds(&self) -> Result<Vec<RssFeedRule>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, url, include_pattern, exclude_pattern, save_dir,
                    auto_tags_json, poll_interval_mins, enabled, last_checked_at,
                    last_error, items_queued_count
             FROM rss_feeds
             ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let tags_str: String = r.get(6).unwrap_or_else(|_| "[]".into());
            Ok(RssFeedRule {
                id: r.get(0)?,
                name: r.get(1)?,
                url: r.get(2)?,
                include_pattern: r.get(3)?,
                exclude_pattern: r.get(4)?,
                save_dir: r.get(5)?,
                auto_tags: serde_json::from_str(&tags_str).unwrap_or_default(),
                poll_interval_mins: r.get::<_, i64>(7).unwrap_or(30).clamp(5, 1440) as u64,
                enabled: r.get::<_, i64>(8).unwrap_or(1) != 0,
                last_checked_at: r.get(9).unwrap_or(0),
                last_error: r.get(10).unwrap_or_default(),
                items_queued_count: r.get::<_, i64>(11).unwrap_or(0).max(0) as u64,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_rss_feed(&self, feed: &RssFeedRule) -> Result<()> {
        let now = now_unix();
        let tags_json = serde_json::to_string(&feed.auto_tags)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO rss_feeds (
                id, name, url, include_pattern, exclude_pattern, save_dir,
                auto_tags_json, poll_interval_mins, enabled, last_checked_at,
                last_error, items_queued_count, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                url = excluded.url,
                include_pattern = excluded.include_pattern,
                exclude_pattern = excluded.exclude_pattern,
                save_dir = excluded.save_dir,
                auto_tags_json = excluded.auto_tags_json,
                poll_interval_mins = excluded.poll_interval_mins,
                enabled = excluded.enabled,
                updated_at = excluded.updated_at",
            params![
                feed.id,
                feed.name,
                feed.url,
                feed.include_pattern,
                feed.exclude_pattern,
                feed.save_dir,
                tags_json,
                feed.poll_interval_mins.clamp(5, 1440) as i64,
                if feed.enabled { 1i64 } else { 0i64 },
                feed.last_checked_at,
                feed.last_error,
                feed.items_queued_count as i64,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_rss_feed(&self, id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM rss_seen_items WHERE feed_id = ?1", params![id])?;
        conn.execute("DELETE FROM rss_feeds WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn update_rss_feed_status(&self, id: &str, last_error: &str, newly_queued: u64) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE rss_feeds
             SET last_checked_at = ?2,
                 last_error = ?3,
                 items_queued_count = items_queued_count + ?4,
                 updated_at = ?2
             WHERE id = ?1",
            params![id, now, last_error, newly_queued as i64],
        )?;
        Ok(())
    }

    pub fn is_rss_item_seen(&self, feed_id: &str, item_guid: &str) -> bool {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT 1 FROM rss_seen_items WHERE feed_id = ?1 AND item_guid = ?2",
            params![feed_id, item_guid],
            |_| Ok(()),
        )
        .is_ok()
    }

    pub fn mark_rss_item_seen(&self, feed_id: &str, item_guid: &str) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO rss_seen_items (feed_id, item_guid, seen_at) VALUES (?1, ?2, ?3)",
            params![feed_id, item_guid, now],
        )?;
        Ok(())
    }


    pub fn list_site_cookies(&self) -> Result<Vec<SiteCookieSummary>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT domain, cookie_count FROM site_cookies ORDER BY domain ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SiteCookieSummary {
                domain: r.get(0)?,
                cookie_count: r.get::<_, i64>(1).unwrap_or(1).max(0) as usize,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_site_cookie(&self, domain: &str, cookie_count: usize, cookie_dpapi_hex: &str) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO site_cookies (domain, cookie_count, cookie_dpapi_hex, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(domain) DO UPDATE SET
                cookie_count = excluded.cookie_count,
                cookie_dpapi_hex = excluded.cookie_dpapi_hex,
                updated_at = excluded.updated_at",
            params![domain, cookie_count as i64, cookie_dpapi_hex, now],
        )?;
        Ok(())
    }

    pub fn delete_site_cookie(&self, domain: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM site_cookies WHERE domain = ?1", params![domain])?;
        Ok(())
    }

    pub fn find_matching_cookie(&self, host: &str) -> Option<SiteCookieSecret> {
        let target = host.trim().to_ascii_lowercase();
        if target.is_empty() {
            return None;
        }
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT domain, cookie_dpapi_hex FROM site_cookies")
            .ok()?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SiteCookieSecret {
                    domain: r.get(0)?,
                    cookie_dpapi_hex: r.get(1)?,
                })
            })
            .ok()?;
        let mut best: Option<SiteCookieSecret> = None;
        for row in rows.flatten() {
            let pat = row.domain.to_ascii_lowercase();
            let matched = target == pat || target.ends_with(&format!(".{pat}"));
            if matched {
                if best.as_ref().map(|b| pat.len() > b.domain.len()).unwrap_or(true) {
                    best = Some(row);
                }
            }
        }
        best
    }


    pub fn list_queues(&self) -> Result<Vec<DownloadQueue>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id, name, max_concurrent, speed_limit_mbps, schedule_enabled,
                    schedule_start, schedule_stop, schedule_days, on_complete, paused
             FROM download_queues
             ORDER BY CASE WHEN id = 'main' THEN 0 ELSE 1 END, name ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(DownloadQueue {
                id: r.get(0)?,
                name: r.get(1)?,
                max_concurrent: r.get::<_, i64>(2).unwrap_or(3).clamp(1, 16) as usize,
                speed_limit_mbps: r.get::<_, f64>(3).unwrap_or(0.0).max(0.0),
                schedule_enabled: r.get::<_, i64>(4).unwrap_or(0) != 0,
                schedule_start: r.get::<_, String>(5).unwrap_or_else(|_| "00:00".into()),
                schedule_stop: r.get::<_, String>(6).unwrap_or_else(|_| "07:00".into()),
                schedule_days: r.get::<_, String>(7).unwrap_or_else(|_| "Mon,Tue,Wed,Thu,Fri,Sat,Sun".into()),
                on_complete: r.get::<_, String>(8).unwrap_or_else(|_| "none".into()),
                paused: r.get::<_, i64>(9).unwrap_or(0) != 0,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn upsert_queue(&self, q: &DownloadQueue) -> Result<()> {
        let now = now_unix();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO download_queues (
                id, name, max_concurrent, speed_limit_mbps, schedule_enabled,
                schedule_start, schedule_stop, schedule_days, on_complete, paused, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                max_concurrent = excluded.max_concurrent,
                speed_limit_mbps = excluded.speed_limit_mbps,
                schedule_enabled = excluded.schedule_enabled,
                schedule_start = excluded.schedule_start,
                schedule_stop = excluded.schedule_stop,
                schedule_days = excluded.schedule_days,
                on_complete = excluded.on_complete,
                paused = excluded.paused,
                updated_at = excluded.updated_at",
            params![
                q.id,
                q.name,
                q.max_concurrent.clamp(1, 16) as i64,
                if q.speed_limit_mbps.is_finite() && q.speed_limit_mbps > 0.0 { q.speed_limit_mbps } else { 0.0 },
                if q.schedule_enabled { 1i64 } else { 0i64 },
                q.schedule_start,
                q.schedule_stop,
                q.schedule_days,
                q.on_complete,
                if q.paused { 1i64 } else { 0i64 },
                now,
            ],
        )?;
        Ok(())
    }

    pub fn delete_queue(&self, id: &str) -> Result<()> {
        if id == "main" {
            return Ok(());
        }
        let conn = self.conn.lock();
        conn.execute("UPDATE downloads SET queue_id = 'main' WHERE queue_id = ?1", params![id])?;
        conn.execute("DELETE FROM download_queues WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn checkpoint(&self) {
        let conn = self.conn.lock();
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_db_logins_and_host_rules_longest_suffix() {
        let tmp = std::env::temp_dir().join(format!("hp_test_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.upsert_site_login("example.com", "root_user", "aabb").unwrap();
        db.upsert_site_login("cdn.example.com", "cdn_user", "ccdd").unwrap();
        let matched = db.find_matching_login("edge.cdn.example.com").unwrap();
        assert_eq!(matched.username, "cdn_user");

        db.upsert_host_rule(&HostRule {
            domain: "example.com".into(),
            max_connections: 8,
            protocol: "auto".into(),
            skip_capture: false,
            connect_delay_ms: 250,
            proxy_url: "socks5://127.0.0.1:1080".into(),
            custom_headers: HashMap::new(),
        })
        .unwrap();
        db.upsert_host_rule(&HostRule {
            domain: "fast.example.com".into(),
            max_connections: 48,
            protocol: "http2".into(),
            skip_capture: false,
            connect_delay_ms: 120,
            proxy_url: "direct".into(),
            custom_headers: HashMap::from([("referer".into(), "https://fast.example.com/".into())]),
        })
        .unwrap();
        let r = db.find_matching_host_rule("sub.fast.example.com").unwrap();
        assert_eq!(r.max_connections, 48);
        assert_eq!(r.protocol, "http2");
        assert_eq!(r.connect_delay_ms, 120);
        assert_eq!(r.proxy_url, "direct");
        let r2 = db.find_matching_host_rule("slow.example.com").unwrap();
        assert_eq!(r2.protocol, "auto");
        assert_eq!(r2.connect_delay_ms, 250);
        assert_eq!(r2.proxy_url, "socks5://127.0.0.1:1080");

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_routing_rules_auto_route_and_tags() {
        let tmp = std::env::temp_dir().join(format!("hp_route_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.upsert_routing_rule(&RoutingRule {
            id: "r1".into(),
            name: "Linux ISOs".into(),
            match_field: "filename".into(),
            pattern: "*.iso|*.img".into(),
            save_dir: r"D:\ISOs".into(),
            add_tags: vec!["#linux".into(), "iso".into()],
            max_connections: Some(32),
        })
        .unwrap();

        let (dir, tags, lanes) = db.evaluate_routing_rules(
            "debian-13.iso",
            "https://mirror.example.org/debian-13.iso",
            "mirror.example.org",
        );
        assert_eq!(dir.as_deref(), Some(r"D:\ISOs"));
        assert_eq!(tags, vec!["linux", "iso"]);
        assert_eq!(lanes, Some(32));

        let (no_dir, no_tags, no_lanes) =
            db.evaluate_routing_rules("photo.png", "https://img.example.org/photo.png", "img.example.org");
        assert!(no_dir.is_none() && no_tags.is_empty() && no_lanes.is_none());

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_archive_passwords_dpapi_vault_crud() {
        let tmp = std::env::temp_dir().join(format!("hp_arcpw_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.upsert_archive_password("pw1", "Work Archives", "deadbeef").unwrap();
        let list = db.list_archive_passwords().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label, "Work Archives");

        let secrets = db.list_archive_password_secrets().unwrap();
        assert_eq!(secrets[0].password_dpapi_hex, "deadbeef");

        db.delete_archive_password("pw1").unwrap();
        assert!(db.list_archive_passwords().unwrap().is_empty());

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_transfer_history_analytics() {
        let tmp = std::env::temp_dir().join(format!("hp_stats_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.record_transfer_stat("j1", "cdn.example.com", "Video", 500_000_000, 25_000_000, 20.0).unwrap();
        db.record_transfer_stat("j2", "docs.example.org", "Documents", 12_000_000, 8_000_000, 2.0).unwrap();

        let stats = db.get_transfer_analytics().unwrap();
        assert_eq!(stats.total_completed, 2);
        assert_eq!(stats.all_time_bytes, 512_000_000);
        assert_eq!(stats.today_bytes, 512_000_000);
        assert_eq!(stats.all_time_peak_bps, 25_000_000);
        assert_eq!(stats.by_category[0].category, "Video");
        assert_eq!(stats.top_hosts[0].host, "cdn.example.com");

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_transfer_history_list_and_recent_ordering() {
        let tmp = std::env::temp_dir().join(format!("hp_hist_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.record_transfer_stat("h1", "alpha.example.com", "Documents", 1_048_576, 5_000_000, 0.5).unwrap();
        db.record_transfer_stat("h2", "beta.example.com", "Video", 50_000_000, 22_000_000, 3.2).unwrap();

        let hist = db.list_transfer_history(10).unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].id, "h2");
        assert_eq!(hist[1].id, "h1");

        let analytics = db.get_transfer_analytics().unwrap();
        assert_eq!(analytics.recent_transfers.len(), 2);
        assert_eq!(analytics.recent_transfers[0].host, "beta.example.com");

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_backup_host_and_routing_rules_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("hp_bkp_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        let s = AppSettings::default_with_dir(r"D:\HyperPull".into());
        db.save_settings(&s).unwrap();
        db.upsert_host_rule(&HostRule {
            domain: "files.example.org".into(),
            max_connections: 12,
            protocol: "auto".into(),
            skip_capture: false,
            connect_delay_ms: 150,
            proxy_url: "direct".into(),
            custom_headers: HashMap::from([("referer".into(), "https://fast.example.com/".into())]),
        })
        .unwrap();
        db.upsert_routing_rule(&RoutingRule {
            id: "rt1".into(),
            name: "PDFs".into(),
            match_field: "filename".into(),
            pattern: "*.pdf".into(),
            save_dir: r"D:\Docs".into(),
            add_tags: vec!["docs".into()],
            max_connections: Some(8),
        })
        .unwrap();

        let loaded_s = db.load_settings(".".into());
        assert_eq!(loaded_s.download_dir, r"D:\HyperPull");
        assert_eq!(db.list_host_rules().unwrap().len(), 1);
        assert_eq!(db.list_routing_rules().unwrap().len(), 1);

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_rss_feeds_and_seen_dedup_crud() {
        let tmp = std::env::temp_dir().join(format!("hp_rss_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        let feed = RssFeedRule {
            id: "feed1".into(),
            name: "Podcast".into(),
            url: "https://pod.example.org/rss.xml".into(),
            include_pattern: "*.mp3".into(),
            exclude_pattern: "*bonus*".into(),
            save_dir: String::new(),
            auto_tags: vec!["podcast".into()],
            poll_interval_mins: 30,
            enabled: true,
            last_checked_at: 0,
            last_error: String::new(),
            items_queued_count: 0,
        };
        db.upsert_rss_feed(&feed).unwrap();
        assert_eq!(db.list_rss_feeds().unwrap().len(), 1);
        assert!(!db.is_rss_item_seen("feed1", "ep-101"));
        db.mark_rss_item_seen("feed1", "ep-101").unwrap();
        assert!(db.is_rss_item_seen("feed1", "ep-101"));

        db.update_rss_feed_status("feed1", "", 2).unwrap();
        let updated = &db.list_rss_feeds().unwrap()[0];
        assert_eq!(updated.items_queued_count, 2);
        assert!(updated.last_checked_at > 0);

        db.delete_rss_feed("feed1").unwrap();
        assert!(db.list_rss_feeds().unwrap().is_empty());

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_site_cookies_dpapi_vault_crud() {
        let tmp = std::env::temp_dir().join(format!("hp_cookies_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        db.upsert_site_cookie("example.com", 3, "deadbeef").unwrap();
        db.upsert_site_cookie("cdn.example.com", 2, "cafebabe").unwrap();
        let list = db.list_site_cookies().unwrap();
        assert_eq!(list.len(), 2);

        let matched = db.find_matching_cookie("edge.cdn.example.com").unwrap();
        assert_eq!(matched.domain, "cdn.example.com");
        assert_eq!(matched.cookie_dpapi_hex, "cafebabe");

        db.delete_site_cookie("cdn.example.com").unwrap();
        let fallback = db.find_matching_cookie("edge.cdn.example.com").unwrap();
        assert_eq!(fallback.domain, "example.com");

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_prune_old_completed_jobs_metadata_only() {
        let tmp = std::env::temp_dir().join(format!("hp_prune_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        let make_job = |id: &str, status: &str| PersistedJob {
            id: id.into(),
            url: format!("https://example.org/{id}.bin"),
            filename: format!("{id}.bin"),
            dest_path: format!("C:\\Downloads\\{id}.bin"),
            host: "example.org".into(),
            category: "General".into(),
            total_bytes: 1024,
            downloaded_bytes: 1024,
            status: status.into(),
            etag: None,
            last_modified: None,
            sha256: None,
            max_connections: 8,
            media_type: "DIRECT".into(),
            format_id: None,
            output_format: None,
            sequential: false,
            expected_checksum: None,
            checksum_status: "None".into(),
            tags: Vec::new(),
            custom_save_dir: None,
            mirrors: Vec::new(),
            priority: 1,
            queue_order: 0,
            queue_id: "main".into(),
            headers: HashMap::new(),
            segments: Vec::new(),
        };

        db.upsert_job(&make_job("old_done", "Completed")).unwrap();
        db.upsert_job(&make_job("old_paused", "Paused")).unwrap();
        db.upsert_job(&make_job("fresh_done", "Completed")).unwrap();

        let old_ts = now_unix() - 40 * 86_400;
        {
            let conn = db.conn.lock();
            conn.execute(
                "UPDATE downloads SET updated_at = ?1 WHERE id IN ('old_done', 'old_paused')",
                params![old_ts],
            )
            .unwrap();
        }

        let pruned = db.prune_old_completed_jobs(30).unwrap();
        assert_eq!(pruned, vec!["old_done".to_string()]);
        let remaining: Vec<String> = db.load_all_jobs().unwrap().into_iter().map(|j| j.id).collect();
        assert!(remaining.contains(&"old_paused".to_string()));
        assert!(remaining.contains(&"fresh_done".to_string()));
        assert!(!remaining.contains(&"old_done".to_string()));

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_named_queues_crud_and_delete_fallback() {
        let tmp = std::env::temp_dir().join(format!("hp_queues_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&tmp);
        let db = Database::open(&tmp).unwrap();

        let init = db.list_queues().unwrap();
        assert_eq!(init.len(), 1);
        assert_eq!(init[0].id, "main");

        let overnight = DownloadQueue {
            id: "overnight".into(),
            name: "Overnight 4K".into(),
            max_concurrent: 2,
            speed_limit_mbps: 12.5,
            schedule_enabled: true,
            schedule_start: "01:00".into(),
            schedule_stop: "06:30".into(),
            schedule_days: "Mon,Tue,Wed,Thu,Fri".into(),
            on_complete: "sleep".into(),
            paused: false,
        };
        db.upsert_queue(&overnight).unwrap();
        let list = db.list_queues().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "main");
        assert_eq!(list[1].id, "overnight");
        assert_eq!(list[1].max_concurrent, 2);

        db.delete_queue("overnight").unwrap();
        assert_eq!(db.list_queues().unwrap().len(), 1);
        db.delete_queue("main").unwrap();
        assert_eq!(db.list_queues().unwrap().len(), 1);

        drop(db);
        let _ = std::fs::remove_file(&tmp);
    }
}
