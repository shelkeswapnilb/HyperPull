mod activity_log;
mod archive_extract;
mod benchmark;
mod db;
mod engine;
mod extractor;
mod ftp_client;
mod grabber;
mod hooks;
mod linkgrabber;
mod remote;
mod remote_zip;
mod rpc;
mod rss_feeds;
mod media_convert;
mod metalink;
mod security;
mod storage;
mod stream_dash;
mod stream_hls;
mod torrent;
mod watch_folder;
mod webdav;

use axum::{
    extract::{Path as AxumPath, Query, Request, State},
    http::{header, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{delete, get, post},
    Json, Router,
};
use activity_log::{activity_log, ActivityEvent};
use archive_extract::{archive_tool_label, extract_archive_safe, ExtractOutcome};
use benchmark::{run_bandwidth_benchmark, BenchmarkReport};
use db::{AppSettings, ArchivePasswordSummary, Database, DownloadQueue, HostRule, RoutingRule, RssFeedRule, SiteCookieSummary, SiteLoginSummary, TransferAnalytics};
use directories::{ProjectDirs, UserDirs};
use engine::{
    build_high_speed_client, build_http2_client, clean_page_title_with_host,
    compute_active_speed_cap, diagnose_url_connection, host_governor,
    infer_category_from_url_or_name, is_document_ext, probe_remote_size, probe_url_universal,
    run_download_job, set_live_global_speed_cap_bps,
    ConnectionDiagnosticReport, DownloadJob, DownloadRequest, HostGovernorSnapshot, JobSnapshot,
};
use extractor::{probe_playlist_via_extractor, PlaylistProbeResponse, ProbeResponse};
use grabber::{crawl_site, GrabberRequest, GrabberResponse};
use hooks::{send_webhook_notification, HookContext};
use linkgrabber::{expand_wildcard_text, preflight_check_urls, LinkGrabberCheckRequest, LinkGrabberCheckResponse};
use remote::{detect_lan_ipv4, generate_six_digit_pin, render_qr_svg, LanAuthState};
use rss_feeds::{fetch_and_parse_feed, filter_feed_items, ParsedFeed};
use remote_zip::{extract_remote_zip_entries, inspect_remote_zip, RemoteZipEntry, RemoteZipExtractResult, RemoteZipManifest};
use metalink::{fetch_and_parse_metalink, parse_metalink_xml, MetalinkManifest};
use media_convert::{convert_local_media, detect_nvenc_caps, normalize_target_format, scan_local_media_files, update_ytdlp, ConvertJobSnapshot, ConvertOptions, LocalMediaFile, NvencCaps};
use futures_util::stream;
use parking_lot::RwLock;
use reqwest::Client;
use security::{
    base64_encode, dpapi_protect, dpapi_unprotect, escape_csv_field, format_idm_ef2,
    generate_session_token,
    get_free_disk_bytes, sanitize_headers,
    is_newer_semver, is_within_schedule_days_and_window, normalize_schedule_days, normalize_tags, normalize_webdav_url, parse_expected_checksum, resolve_effective_proxy,
    parse_checksum_manifest, parse_curl_command, parse_idm_ef2, parse_netscape_cookies_txt,
    safe_destination_path, sanitize_queue_id,
    strip_verbatim_prefix, validate_conflict_policy, validate_cookies_browser, validate_domain_pattern,
    validate_extension_id, validate_protocol_mode, validate_proxy_url, validate_sponsorblock_mode, verify_file_checksum,
    verify_token,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use torrent::{base64_decode, find_aria2c, parse_magnet_uri, parse_torrent_bytes, TorrentInspectResult};
use storage::{clean_orphan_artifacts, delete_file_inside_download_dir, join_split_files, scan_split_file_groups, scan_storage_overview, CleanOrphansResult, JoinSplitResult, SplitFileGroup, StorageOverviewReport};
use watch_folder::scan_watch_folder;
use webdav::{list_webdav_directory, WebDavListResponse};
use std::collections::{HashMap, HashSet, VecDeque};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::sync::{watch, Notify, Semaphore};
use url::Url;
use uuid::Uuid;

const BIND_PORT: u16 = 49217;

static FAVICON_ICO: &[u8] = include_bytes!("../../../assets/hyperpull.ico");
static ICON_192_PNG: &[u8] = include_bytes!("../../../assets/icon_192.png");
static ICON_512_PNG: &[u8] = include_bytes!("../../../assets/icon_512.png");


#[derive(Debug, Clone, Serialize)]
struct RefreshCaptureTarget {
    job_id: String,
    host: String,
    filename: String,
    expires_at_ms: u64,
}

#[derive(Deserialize)]
struct ArmRefreshCaptureRequest {
    job_id: String,
}

#[derive(Deserialize)]
struct TestWebhookRequest {
    webhook_url: String,
}

#[derive(Debug, Clone, Serialize)]
struct ThroughputSample {
    timestamp_unix: u64,
    speed_bps: u64,
    active_jobs: usize,
    active_sockets: usize,
}

struct AppState {
    token: String,
    db: Arc<Database>,
    settings: RwLock<AppSettings>,
    client_h1: RwLock<Client>,
    client_h2: RwLock<Client>,
    proxy_clients: RwLock<HashMap<String, (Client, Client)>>,
    jobs: RwLock<HashMap<String, Arc<DownloadJob>>>,
    shutdown_tx: watch::Sender<bool>,
    ui_notify: Arc<Notify>,
    allowed_ext_origins: RwLock<HashSet<String>>,
    had_active_for_power_action: AtomicBool,
    convert_jobs: RwLock<Vec<ConvertJobSnapshot>>,
    convert_sem: Arc<Semaphore>,
    lan_auth: Arc<LanAuthState>,
    lan_stop_tx: parking_lot::Mutex<Option<watch::Sender<bool>>>,
    refresh_capture: parking_lot::Mutex<Option<RefreshCaptureTarget>>,
    scheduler_force_running: AtomicBool,
    throughput_timeline: parking_lot::Mutex<VecDeque<ThroughputSample>>,
    linkgrabber_inbox: parking_lot::Mutex<Vec<String>>,
}

#[derive(Deserialize)]
struct DeleteQuery {
    delete_file: Option<bool>,
}


#[derive(Deserialize)]
struct RefreshUrlRequest {
    url: String,
    headers: Option<HashMap<String, String>>,
    force_mismatch: Option<bool>,
}

#[derive(Deserialize)]
struct LiveLanesRequest {
    max_connections: usize,
}

#[derive(Deserialize)]
struct VerifyChecksumRequest {
    expected_checksum: String,
}

#[derive(Deserialize)]
struct UpdateTagsRequest {
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct SaveRoutingRuleRequest {
    id: Option<String>,
    name: String,
    match_field: String,
    pattern: String,
    save_dir: Option<String>,
    add_tags: Option<Vec<String>>,
    max_connections: Option<usize>,
}

#[derive(Deserialize)]
struct SpeedLimitRequest {
    speed_limit_mbps: f64,
}

#[derive(Deserialize)]
struct ResumeQuery {
    force: Option<bool>,
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

#[derive(Deserialize)]
struct ProbeRequest {
    url: String,
    headers: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct SaveLoginRequest {
    domain: String,
    username: String,
    password: String,
}

#[derive(Serialize)]
struct SystemStatus {
    version: &'static str,
    ffmpeg_available: bool,
    ytdlp_available: bool,
    js_runtime_available: bool,
    schedule_active_now: bool,
    nvenc_hevc_available: bool,
    archive_tool: &'static str,
    aria2c_available: bool,
    lan_remote_enabled: bool,
    alt_speed_active_now: bool,
    active_speed_cap_mbps: f64,
    free_disk_bytes: u64,
}

#[derive(Deserialize)]
struct RssPreviewRequest {
    url: String,
    include_pattern: Option<String>,
    exclude_pattern: Option<String>,
}


#[derive(Deserialize)]
struct SchedulerConfigRequest {
    schedule_enabled: bool,
    schedule_start: String,
    schedule_stop: String,
    schedule_days: String,
    max_concurrent_downloads: usize,
    on_queue_complete: String,
}

#[derive(Deserialize)]
struct SchedulerReorderRequest {
    ordered_ids: Vec<String>,
}

#[derive(Deserialize)]
struct SchedulerAddItemRequest {
    url: String,
    filename: Option<String>,
    priority: Option<u8>,
    max_connections: Option<usize>,
    queue_id: Option<String>,
}

#[derive(Deserialize)]
struct SchedulerToggleItemRequest {
    scheduled: bool,
}

#[derive(Deserialize)]
struct LogsQuery {
    level: Option<String>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct SetPriorityRequest {
    priority: u8,
}

#[derive(Deserialize)]
struct ImportCurlRequest {
    command: String,
    max_connections: Option<usize>,
    incognito: Option<bool>,
    sequential: Option<bool>,
    priority: Option<u8>,
}


#[derive(Deserialize)]
struct ImportCookiesRequest {
    cookies_txt: String,
}

#[derive(Deserialize)]
struct ImportEf2Request {
    content: String,
    max_connections: Option<usize>,
    priority: Option<u8>,
}

#[derive(Deserialize)]
struct RenameDownloadRequest {
    filename: String,
}

#[derive(Deserialize)]
struct StorageDeleteFileRequest {
    path: String,
}


#[derive(Deserialize)]
struct BenchmarkRequest {
    url: Option<String>,
    lanes: Option<usize>,
}

#[derive(Deserialize)]
struct VerifyManifestRequest {
    manifest: String,
}


#[derive(Deserialize)]
struct AssignQueueRequest {
    queue_id: String,
}

#[derive(Deserialize)]
struct MoveDownloadRequest {
    dest_dir: String,
}

#[derive(Deserialize)]
struct BulkUpdateRequest {
    ids: Vec<String>,
    queue_id: Option<String>,
    priority: Option<u8>,
    add_tags: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct JoinSplitRequest {
    first_part_path: String,
    #[serde(default)]
    delete_parts: bool,
}


#[derive(Deserialize)]
struct LinkGrabberInboxRequest {
    urls: Vec<String>,
}

#[derive(Deserialize)]
struct WebDavListRequest {
    url: String,
    username: Option<String>,
    password: Option<String>,
}

#[derive(Deserialize)]
struct DiagnoseRequest {
    url: String,
}

#[derive(Deserialize)]
struct LanAuthRequest {
    pin: String,
}

#[derive(Deserialize)]
struct TorrentInspectRequest {
    magnet_url: Option<String>,
    torrent_base64: Option<String>,
}

#[derive(Deserialize)]
struct SaveArchivePasswordRequest {
    label: String,
    password: String,
}

#[derive(Deserialize)]
struct RemoteZipInspectRequest {
    url: String,
    headers: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct RemoteZipExtractRequest {
    url: String,
    archive_name: String,
    archive_size: u64,
    headers: Option<HashMap<String, String>>,
    entries: Vec<RemoteZipEntry>,
}


#[derive(Deserialize)]
struct MetalinkParseRequest {
    url: Option<String>,
    xml: Option<String>,
}

#[derive(Deserialize)]
struct UpdateMirrorsRequest {
    mirrors: Vec<String>,
}

#[derive(Deserialize)]
struct PlaylistProbeRequest {
    url: String,
}

#[derive(Deserialize)]
struct ExpandWildcardsRequest {
    raw_text: String,
}

#[derive(Deserialize)]
struct ConvertScanQuery {
    dir: Option<String>,
}

#[derive(Serialize)]
struct ConvertScanResponse {
    nvenc: NvencCaps,
    dir: String,
    files: Vec<LocalMediaFile>,
}

#[derive(Deserialize)]
struct StartConvertRequest {
    paths: Vec<String>,
    preset: String,
    target_format: Option<String>,
    video_codec: Option<String>,
    crf: Option<u8>,
    scale: Option<String>,
    delete_source: Option<bool>,
    keep_smaller_original: Option<bool>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let addr = SocketAddr::from(([127, 0, 0, 1], BIND_PORT));
    let listener = tokio::net::TcpListener::bind(addr).await?;

    let data_dir = ProjectDirs::from("io", "HyperPull", "HyperPull")
        .map(|d| d.data_local_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&data_dir)?;

    let token = generate_session_token()?;
    let tmp_tok = data_dir.join("session.token.tmp");
    let final_tok = data_dir.join("session.token");
    std::fs::write(&tmp_tok, &token)?;
    let _ = std::fs::remove_file(&final_tok);
    std::fs::rename(&tmp_tok, &final_tok)?;

    let default_dl_dir = UserDirs::new()
        .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("Downloads"))
        .join("HyperPull");

    let db = Arc::new(Database::open(&data_dir.join("hyperpull.db"))?);
    let settings = db.load_settings(default_dl_dir.to_string_lossy().to_string());
    let proxy_opt = if settings.proxy_url.is_empty() {
        None
    } else {
        Some(settings.proxy_url.as_str())
    };
    let client_h1 = build_high_speed_client(proxy_opt)?;
    let client_h2 = build_http2_client(proxy_opt)?;

    let mut initial_jobs = HashMap::new();
    if let Ok(rows) = db.load_all_jobs() {
        for p in rows {
            let id = p.id.clone();
            initial_jobs.insert(id, DownloadJob::from_persisted(p));
        }
    }

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

    let state = Arc::new(AppState {
        token: token.clone(),
        db: db.clone(),
        settings: RwLock::new(settings),
        client_h1: RwLock::new(client_h1),
        client_h2: RwLock::new(client_h2),
        proxy_clients: RwLock::new(HashMap::new()),
        jobs: RwLock::new(initial_jobs),
        shutdown_tx,
        ui_notify: Arc::new(Notify::new()),
        allowed_ext_origins: RwLock::new(load_registered_ext_origins()),
        had_active_for_power_action: AtomicBool::new(false),
        convert_jobs: RwLock::new(Vec::new()),
        convert_sem: Arc::new(Semaphore::new(1)),
        lan_auth: Arc::new(LanAuthState::new()),
        lan_stop_tx: parking_lot::Mutex::new(None),
        refresh_capture: parking_lot::Mutex::new(None),
        scheduler_force_running: AtomicBool::new(false),
        throughput_timeline: parking_lot::Mutex::new(VecDeque::with_capacity(300)),
        linkgrabber_inbox: parking_lot::Mutex::new(Vec::new()),
    });

    sync_lan_remote_server(&state);
    sync_live_speed_cap(&state);
    sync_main_queue_from_settings(&state);
    sync_native_messaging_on_startup(&state);
    prune_completed_history(&state);
    activity_log().record("OK", "SYSTEM", "HyperPull v12.1.1 engine started on 127.0.0.1:49217");

    let sched_state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            scheduler_tick(&sched_state);
        }
    });

    let tl_state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let (speed_bps, active_jobs, active_sockets) = {
                let guard = tl_state.jobs.read();
                let mut spd = 0u64;
                let mut act = 0usize;
                let mut sck = 0usize;
                for j in guard.values() {
                    if j.running.load(Ordering::Relaxed) {
                        act += 1;
                        spd = spd.saturating_add(j.speed_bps.load(Ordering::Relaxed));
                        sck = sck.saturating_add(j.active_sockets.load(Ordering::Relaxed));
                    }
                }
                (spd, act, sck)
            };
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let mut tl = tl_state.throughput_timeline.lock();
            if tl.len() >= 300 {
                tl.pop_front();
            }
            tl.push_back(ThroughputSample {
                timestamp_unix: ts,
                speed_bps,
                active_jobs,
                active_sockets,
            });
        }
    });

    let watch_state = state.clone();
    tokio::spawn(async move {
        let torrents_dir = ProjectDirs::from("io", "HyperPull", "HyperPull")
            .map(|d| d.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
            .join("torrents");
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let watch_dir = watch_state.settings.read().watch_dir.trim().to_string();
            if watch_dir.is_empty() {
                continue;
            }
            let w_path = PathBuf::from(&watch_dir);
            let t_dir = torrents_dir.clone();
            if let Ok(items) = tokio::task::spawn_blocking(move || scan_watch_folder(&w_path, &t_dir)).await {
                for item in items {
                    let dl_req = DownloadRequest {
                        url: item.url,
                        filename: item.filename,
                        page_title: None,
                        category: item.category,
                        headers: None,
                        max_connections: None,
                        incognito: Some(false),
                        quality: Some("best".into()),
                        format_id: None,
                        output_format: None,
                        audio_url: None,
                        known_size: item.known_size,
                        known_mime: None,
                        sequential: Some(false),
                        expected_checksum: item.expected_checksum,
                        tags: Some(item.tags),
                        custom_save_dir: None,
                        mirrors: item.mirrors,
                        torrent_select_files: None,
                        force_duplicate: Some(false),
                        priority: Some(1),
                        queue_id: None,
                    };
                    if create_download(State(watch_state.clone()), Json(dl_req)).await.is_ok() {
                        activity_log().record("INFO", "WATCH", "Auto-imported download from Watch Folder");
                    }
                }
            }
        }
    });

    let rss_state = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let feeds = rss_state.db.list_rss_feeds().unwrap_or_default();
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            for feed in feeds {
                if !feed.enabled {
                    continue;
                }
                let interval_secs = (feed.poll_interval_mins.clamp(5, 1440) * 60) as i64;
                if now_secs.saturating_sub(feed.last_checked_at) >= interval_secs {
                    let _ = poll_single_rss_feed(&rss_state, &feed).await;
                }
            }
        }
    });

    let api_routes = Router::new()
        .route("/api/v1/probe", post(probe_formats))
        .route("/api/v1/probe/playlist", post(probe_playlist))
        .route("/api/v1/downloads", get(list_downloads).post(create_download))
        .route("/api/v1/downloads/pause-all", post(pause_all))
        .route("/api/v1/downloads/resume-all", post(resume_all))
        .route("/api/v1/downloads/clear-finished", post(clear_finished))
        .route("/api/v1/downloads/retry-failed", post(retry_all_failed))
        .route("/api/v1/downloads/export.ef2", get(export_downloads_ef2))
        .route("/api/v1/downloads/{id}/pause", post(pause_download))
        .route("/api/v1/downloads/{id}/resume", post(resume_download))
        .route("/api/v1/downloads/{id}/open-folder", post(open_download_folder))
        .route("/api/v1/downloads/{id}/speed-limit", post(set_download_speed_limit))
        .route("/api/v1/downloads/{id}/refresh-url", post(refresh_download_url))
        .route("/api/v1/downloads/{id}/lanes", post(set_download_lanes))
        .route("/api/v1/downloads/{id}/preview", post(preview_download))
        .route("/api/v1/downloads/{id}/verify-checksum", post(verify_download_checksum))
        .route("/api/v1/downloads/{id}/tags", post(update_download_tags))
        .route("/api/v1/downloads/{id}/extract", post(manual_extract_download))
        .route("/api/v1/downloads/{id}/stop-dvr", post(stop_dvr_download))
        .route("/api/v1/downloads/{id}/mirrors", post(update_download_mirrors))
        .route("/api/v1/downloads/{id}/priority", post(set_download_priority))
        .route("/api/v1/downloads/{id}/rename", post(rename_download))
        .route("/api/v1/downloads/{id}/move", post(move_download_file))
        .route("/api/v1/downloads/{id}/queue", post(set_download_queue))
        .route("/api/v1/downloads/bulk-update", post(bulk_update_downloads))
        .route("/api/v1/downloads/{id}", delete(delete_download))
        .route("/api/v1/settings", get(get_settings).post(update_settings))
        .route("/api/v1/logins", get(list_logins).post(save_login))
        .route("/api/v1/logins/{domain}", delete(delete_login))
        .route("/api/v1/host-rules", get(list_host_rules).post(save_host_rule))
        .route("/api/v1/host-rules/{domain}", delete(delete_host_rule))
        .route("/api/v1/host-states", get(list_host_states))
        .route("/api/v1/system/clear-host-states", post(clear_host_states))
        .route("/api/v1/system/diagnose", post(diagnose_connection))
        .route("/api/v1/system/benchmark", post(run_system_benchmark))
        .route("/api/v1/checksums/verify-manifest", post(verify_checksum_manifest))
        .route("/api/v1/system/backup", get(export_config_backup))
        .route("/api/v1/system/restore", post(restore_config_backup))
        .route("/api/v1/routing-rules", get(list_routing_rules).post(save_routing_rule))
        .route("/api/v1/routing-rules/{id}", delete(delete_routing_rule))
        .route("/api/v1/archive-passwords", get(list_archive_passwords).post(save_archive_password))
        .route("/api/v1/archive-passwords/{id}", delete(delete_archive_password))
        .route("/api/v1/remote-zip/inspect", post(remote_zip_inspect))
        .route("/api/v1/remote-zip/extract", post(remote_zip_extract))
        .route("/api/v1/linkgrabber/expand", post(linkgrabber_expand))
        .route("/api/v1/linkgrabber/check", post(linkgrabber_check))
        .route("/api/v1/linkgrabber/inbox", get(take_linkgrabber_inbox).post(push_linkgrabber_inbox))
        .route("/api/v1/webdav/list", post(webdav_list_dir))
        .route("/api/v1/metalink/parse", post(metalink_parse))
        .route("/api/v1/import/curl", post(import_curl_download))
        .route("/api/v1/import/ef2", post(import_ef2_batch))
        .route("/api/v1/cookies", get(list_cookies))
        .route("/api/v1/cookies/import", post(import_cookies_txt))
        .route("/api/v1/cookies/{domain}", delete(delete_cookie_domain))
        .route("/api/v1/storage/overview", get(get_storage_overview))
        .route("/api/v1/storage/clean-orphans", post(clean_storage_orphans))
        .route("/api/v1/storage/delete-file", post(delete_storage_duplicate_file))
        .route("/api/v1/storage/split-groups", get(list_storage_split_groups))
        .route("/api/v1/storage/join-split", post(join_storage_split_group))
        .route("/api/v1/torrent/inspect", post(torrent_inspect))
        .route("/api/v1/remote/info", get(get_lan_remote_info))
        .route("/api/v1/remote/rotate-pin", post(rotate_lan_pin))
        .route("/api/v1/refresh-capture", get(get_refresh_capture).delete(clear_refresh_capture))
        .route("/api/v1/refresh-capture/arm", post(arm_refresh_capture))
        .route("/api/v1/analytics", get(get_analytics))
        .route("/api/v1/analytics/export.csv", get(export_analytics_csv))
        .route("/api/v1/analytics/timeline", get(get_throughput_timeline))
        .route("/api/v1/rss-feeds", get(list_rss_feeds).post(save_rss_feed))
        .route("/api/v1/rss-feeds/preview", post(preview_rss_feed))
        .route("/api/v1/rss-feeds/{id}", delete(delete_rss_feed))
        .route("/api/v1/rss-feeds/{id}/poll", post(poll_rss_feed_now))
        .route("/api/v1/logs", get(get_activity_logs).delete(clear_activity_logs))
        .route("/api/v1/logs/export.txt", get(export_activity_logs))
        .route("/api/v1/scheduler", get(get_scheduler_state))
        .route("/api/v1/scheduler/config", post(update_scheduler_config))
        .route("/api/v1/scheduler/start-now", post(scheduler_start_now))
        .route("/api/v1/scheduler/stop-now", post(scheduler_stop_now))
        .route("/api/v1/scheduler/reorder", post(scheduler_reorder_queue))
        .route("/api/v1/scheduler/items/add", post(scheduler_add_item))
        .route("/api/v1/scheduler/items/{id}/toggle", post(scheduler_toggle_item))
        .route("/api/v1/queues", get(list_named_queues).post(save_named_queue))
        .route("/api/v1/queues/{id}", delete(delete_named_queue))
        .route("/api/v1/queues/{id}/start", post(start_named_queue))
        .route("/api/v1/queues/{id}/stop", post(stop_named_queue))
        .route("/api/v1/hooks/test", post(test_webhook))
        .route("/api/v1/grabber/crawl", post(grabber_crawl))
        .route("/api/v1/convert/scan", get(convert_scan))
        .route("/api/v1/convert/jobs", get(list_convert_jobs))
        .route("/api/v1/convert/start", post(start_convert_jobs))
        .route("/api/v1/convert/clear", post(clear_convert_jobs))
        .route("/api/v1/system/status", get(get_system_status))
        .route("/api/v1/system/update-ytdlp", post(run_update_ytdlp))
        .route("/api/v1/system/check-update", get(check_app_update))
        .route("/api/v1/system/shutdown", post(trigger_shutdown))
        .layer(middleware::from_fn_with_state(state.clone(), auth_and_origin_guard));

    let app = Router::new()
        .route("/", get(serve_dashboard))
        .route("/design-system", get(serve_design_system))
        .route("/favicon.ico", get(serve_favicon))
        .route("/icon-192.png", get(serve_icon_192))
        .route("/icon-512.png", get(serve_icon_512))
        .route("/manifest.webmanifest", get(serve_manifest))
        .route("/api/v1/events", get(sse_events))
        .route("/jsonrpc", post(handle_jsonrpc))
        .merge(api_routes)
        .with_state(state.clone());

    println!("HyperPull v12.1.1 Engine Active -> http://{addr}/?token={token}");

    let shutdown_state = state.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async {
                    while !*shutdown_rx.borrow() {
                        if shutdown_rx.changed().await.is_err() {
                            break;
                        }
                    }
                } => {}
            }
            graceful_pause_and_flush(&shutdown_state).await;
        })
        .await?;

    let _ = std::fs::remove_file(&final_tok);
    Ok(())
}

fn sync_live_speed_cap(state: &Arc<AppState>) {
    let s = state.settings.read().clone();
    let (bps, _, _) = compute_active_speed_cap(&s);
    set_live_global_speed_cap_bps(bps);
}

fn clients_for_host(state: &Arc<AppState>, host: &str) -> (Client, Client, Option<String>) {
    let global_proxy = state.settings.read().proxy_url.clone();
    let host_proxy = state
        .db
        .find_matching_host_rule(host)
        .map(|r| r.proxy_url)
        .unwrap_or_default();
    let eff_proxy = resolve_effective_proxy(&global_proxy, &host_proxy);
    let global_eff = resolve_effective_proxy(&global_proxy, "");
    if eff_proxy == global_eff {
        return (
            state.client_h1.read().clone(),
            state.client_h2.read().clone(),
            eff_proxy,
        );
    }
    let cache_key = eff_proxy.clone().unwrap_or_else(|| "__direct__".into());
    if let Some((c1, c2)) = state.proxy_clients.read().get(&cache_key).cloned() {
        return (c1, c2, eff_proxy);
    }
    let built = (|| -> anyhow::Result<(Client, Client)> {
        let c1 = build_high_speed_client(eff_proxy.as_deref())?;
        let c2 = build_http2_client(eff_proxy.as_deref())?;
        Ok((c1, c2))
    })();
    if let Ok((c1, c2)) = built {
        let mut w = state.proxy_clients.write();
        if w.len() >= 32 {
            w.clear();
        }
        w.insert(cache_key, (c1.clone(), c2.clone()));
        return (c1, c2, eff_proxy);
    }
    (
        state.client_h1.read().clone(),
        state.client_h2.read().clone(),
        global_eff,
    )
}

fn sync_main_queue_from_settings(state: &Arc<AppState>) {
    let s = state.settings.read().clone();
    let existing_paused = state
        .db
        .list_queues()
        .ok()
        .and_then(|qs| qs.into_iter().find(|q| q.id == "main"))
        .map(|q| q.paused)
        .unwrap_or(false);
    let main_q = DownloadQueue {
        id: "main".into(),
        name: "Main Queue".into(),
        max_concurrent: s.max_concurrent_downloads.clamp(1, 16),
        speed_limit_mbps: 0.0,
        schedule_enabled: s.schedule_enabled,
        schedule_start: s.schedule_start,
        schedule_stop: s.schedule_stop,
        schedule_days: normalize_schedule_days(&s.schedule_days),
        on_complete: s.on_queue_complete,
        paused: existing_paused,
    };
    let _ = state.db.upsert_queue(&main_q);
}

fn is_queue_active_now(q: &DownloadQueue, main_force_run: bool) -> bool {
    if q.paused {
        return false;
    }
    if q.id == "main" && main_force_run {
        return true;
    }
    if !q.schedule_enabled {
        return true;
    }
    is_within_schedule_days_and_window(&q.schedule_days, &q.schedule_start, &q.schedule_stop)
}

fn scheduler_tick(state: &Arc<AppState>) {
    sync_live_speed_cap(state);

    let now_ms = now_ms_u64();
    let mut woke_retries = false;
    for job in state.jobs.read().values() {
        let due_ms = job.next_retry_at_ms.load(Ordering::Relaxed);
        if due_ms > 0 && now_ms >= due_ms && !job.running.load(Ordering::Acquire) {
            let mut st = job.status.lock();
            if *st == "Retry Scheduled" {
                *st = "Queued".into();
                job.next_retry_at_ms.store(0, Ordering::Relaxed);
                let rc = job.retry_count.load(Ordering::Relaxed);
                *job.detail.lock() = format!("Auto-retry #{rc} starting...");
                woke_retries = true;
            }
        }
    }
    if woke_retries {
        state.ui_notify.notify_waiters();
    }

    let queues = state.db.list_queues().unwrap_or_default();
    let force_run = state.scheduler_force_running.load(Ordering::Acquire);
    let q_map: HashMap<String, DownloadQueue> = queues.into_iter().map(|q| (q.id.clone(), q)).collect();
    let mut changed = false;

    for job in state.jobs.read().values() {
        let qid = job.queue_id.lock().clone();
        let active_now = q_map
            .get(&qid)
            .or_else(|| q_map.get("main"))
            .map(|q| is_queue_active_now(q, force_run))
            .unwrap_or(true);

        if active_now {
            let mut st = job.status.lock();
            if *st == "Scheduled" {
                *st = "Queued".into();
                *job.detail.lock() = format!("Queue '{qid}' window active — queued for start");
                changed = true;
            }
        } else if job.running.load(Ordering::Acquire) {
            job.pause_flag.store(true, Ordering::Release);
            let q_label = q_map
                .get(&qid)
                .map(|q| format!("{} ({}–{})", q.name, q.schedule_start, q.schedule_stop))
                .unwrap_or(qid);
            *job.detail.lock() = format!("Paused outside schedule window: {q_label}");
            changed = true;
        }
    }

    if changed {
        state.ui_notify.notify_waiters();
    }
    dispatch_queue(state);
}

fn dispatch_queue(state: &Arc<AppState>) {
    let settings = state.settings.read().clone();
    let queues = state.db.list_queues().unwrap_or_default();
    let force_run = state.scheduler_force_running.load(Ordering::Acquire);
    let q_map: HashMap<String, DownloadQueue> = queues.into_iter().map(|q| (q.id.clone(), q)).collect();

    let (total_running, mut running_by_queue, mut running_hosts, mut queued_jobs): (
        usize,
        HashMap<String, usize>,
        HashMap<String, usize>,
        Vec<Arc<DownloadJob>>,
    ) = {
        let guard = state.jobs.read();
        let mut running = 0usize;
        let mut rq: HashMap<String, usize> = HashMap::new();
        let mut rhosts: HashMap<String, usize> = HashMap::new();
        let mut queued = Vec::new();
        for job in guard.values() {
            let qid = job.queue_id.lock().clone();
            if job.running.load(Ordering::Acquire) {
                running += 1;
                *rq.entry(qid).or_insert(0) += 1;
                *rhosts.entry(job.host.to_ascii_lowercase()).or_insert(0) += 1;
            } else if *job.status.lock() == "Queued" {
                queued.push(job.clone());
            }
        }
        (running, rq, rhosts, queued)
    };

    queued_jobs.sort_by(|a, b| {
        let ao = a.queue_order.load(Ordering::Relaxed);
        let bo = b.queue_order.load(Ordering::Relaxed);
        let a_key = if ao > 0 { ao } else { i64::MAX };
        let b_key = if bo > 0 { bo } else { i64::MAX };
        a_key
            .cmp(&b_key)
            .then_with(|| b.priority.load(Ordering::Relaxed).cmp(&a.priority.load(Ordering::Relaxed)))
            .then_with(|| a.created_at.cmp(&b.created_at))
    });

    let mut started_now = 0usize;
    for job in queued_jobs {
        let qid = job.queue_id.lock().clone();
        let q_cfg = q_map.get(&qid).or_else(|| q_map.get("main"));
        if let Some(q) = q_cfg {
            if !is_queue_active_now(q, force_run) {
                continue;
            }
            let q_running = *running_by_queue.get(&q.id).unwrap_or(&0);
            if q_running >= q.max_concurrent.clamp(1, 16) {
                continue;
            }
        } else if total_running + started_now >= settings.max_concurrent_downloads.clamp(1, 16) {
            break;
        }

        let h_key = job.host.to_ascii_lowercase();
        let active_on_host = *running_hosts.get(&h_key).unwrap_or(&0);
        if active_on_host >= 1 && host_governor().is_host_constrained(&h_key) {
            *job.detail.lock() = format!(
                "Waiting for active download on {} to finish (anti-429 fairness)",
                job.host
            );
            continue;
        }

        if let Some(q) = q_cfg {
            if q.speed_limit_mbps > 0.0 && job.speed_limit_bps.load(Ordering::Relaxed) == 0 {
                let q_bps = (q.speed_limit_mbps * 1_048_576.0) as u64;
                job.speed_limit_bps.store(q_bps, Ordering::Relaxed);
            }
            *running_by_queue.entry(q.id.clone()).or_insert(0) += 1;
        }
        *running_hosts.entry(h_key).or_insert(0) += 1;
        let is_resume = !job.dest_path.lock().is_empty();
        spawn_job_immediate(state, job, is_resume);
        started_now += 1;
    }

    if total_running + started_now > 0 {
        state
            .had_active_for_power_action
            .store(true, Ordering::Release);
        return;
    }

    if settings.on_queue_complete != "none"
        && state
            .had_active_for_power_action
            .swap(false, Ordering::AcqRel)
    {
        let action = settings.on_queue_complete.clone();
        let mut updated = settings;
        updated.on_queue_complete = "none".into();
        let _ = state.db.save_settings(&updated);
        *state.settings.write() = updated;
        sync_main_queue_from_settings(state);
        state.ui_notify.notify_waiters();

        execute_power_action(&action);
    }
}

#[cfg(target_os = "windows")]
fn execute_power_action(action: &str) {
    match action {
        "sleep" => {
            let _ = std::process::Command::new("rundll32.exe")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .spawn();
        }
        "shutdown" => {
            let _ = std::process::Command::new("shutdown.exe")
                .args(["/s", "/t", "30", "/c", "HyperPull: All queued downloads completed."])
                .spawn();
        }
        _ => {}
    }
}

#[cfg(not(target_os = "windows"))]
fn execute_power_action(_action: &str) {}

async fn graceful_pause_and_flush(state: &Arc<AppState>) {
    let active_jobs: Vec<Arc<DownloadJob>> = state
        .jobs
        .read()
        .values()
        .filter(|j| j.running.load(Ordering::Acquire))
        .cloned()
        .collect();

    for j in &active_jobs {
        j.pause_flag.store(true, Ordering::Release);
    }

    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(2500);
    while tokio::time::Instant::now() < deadline {
        if active_jobs.iter().all(|j| !j.running.load(Ordering::Acquire)) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    for j in state.jobs.read().values() {
        if !j.incognito {
            let _ = state.db.upsert_job(&j.to_persisted());
        }
    }
    state.db.checkpoint();
}

fn load_registered_ext_origins() -> HashSet<String> {
    let mut set = HashSet::new();
    let mut candidate_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidate_dirs.push(dir.to_path_buf());
        }
    }
    if let Ok(ld) = std::env::var("HYPERPULL_LAUNCHER_DIR") {
        let p = PathBuf::from(ld.trim());
        if !ld.trim().is_empty() {
            candidate_dirs.push(p);
        }
    }
    if let Ok(la) = std::env::var("LOCALAPPDATA") {
        candidate_dirs.push(PathBuf::from(&la).join(r"HyperPull\App"));
    }

    for dir in candidate_dirs {
        let manifest = dir.join("io.hyperpull.bridge.json");
        if let Ok(raw) = std::fs::read_to_string(&manifest) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(arr) = val.get("allowed_origins").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Some(s) = item.as_str() {
                            let norm = s.trim().trim_end_matches('/').to_ascii_lowercase();
                            if norm.starts_with("chrome-extension://") && !norm.contains("aaaaaaaa") {
                                set.insert(norm);
                            }
                        }
                    }
                }
            }
        }
    }
    set
}

/// Keeps browser Native Messaging manifests & HKCU registry keys pinned to the active version's hyperpull-host.exe.
fn sync_native_messaging_on_startup(state: &Arc<AppState>) {
    let mut origins: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Persisted extension_ids from SQLite settings
    let saved_ids = state.settings.read().extension_ids.clone();
    for raw_id in saved_ids.split(|c: char| c == ',' || c.is_whitespace()) {
        let clean = raw_id.trim().to_ascii_lowercase();
        if !clean.is_empty() && validate_extension_id(&clean).is_ok() {
            let origin = format!("chrome-extension://{clean}/");
            if seen.insert(origin.clone()) {
                origins.push(origin);
            }
        }
    }

    // 2. Preserve any previously registered real extension IDs from prior manifests
    for existing in load_registered_ext_origins() {
        let with_slash = if existing.ends_with('/') { existing } else { format!("{existing}/") };
        if seen.insert(with_slash.clone()) {
            origins.push(with_slash);
        }
    }

    if !origins.is_empty() {
        if register_native_messaging_origins(&origins).is_ok() {
            let mut w = state.allowed_ext_origins.write();
            w.clear();
            for o in &origins {
                w.insert(o.trim_end_matches('/').to_ascii_lowercase());
            }
        }
    } else {
        // Always ensure Firefox manifest points to the active Runtime hyperpull-host.exe
        let _ = register_native_messaging_origins(&[
            "chrome-extension://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa/".to_string(),
        ]);
    }
}

async fn auth_and_origin_guard(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let expected_host = format!("127.0.0.1:{BIND_PORT}");
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| h == expected_host)
        .unwrap_or(false);
    if !host_ok {
        return Err(StatusCode::FORBIDDEN);
    }

    let local_origin = format!("http://{expected_host}");
    let mut allowed_cors_origin: Option<String> = None;

    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let norm = origin.trim().trim_end_matches('/').to_ascii_lowercase();
        if norm == local_origin
            || state.allowed_ext_origins.read().contains(&norm)
            || norm.starts_with("moz-extension://")
        {
            allowed_cors_origin = Some(origin.to_string());
        } else {
            return Err(StatusCode::FORBIDDEN);
        }
    }

    if req.method() == Method::OPTIONS {
        if let Some(orig) = allowed_cors_origin {
            let mut resp = Response::new(axum::body::Body::empty());
            *resp.status_mut() = StatusCode::NO_CONTENT;
            if let Ok(hv) = HeaderValue::from_str(&orig) {
                resp.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
            }
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_METHODS,
                HeaderValue::from_static("GET, POST, DELETE, OPTIONS"),
            );
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_ALLOW_HEADERS,
                HeaderValue::from_static("Authorization, Content-Type"),
            );
            resp.headers_mut().insert(
                header::ACCESS_CONTROL_MAX_AGE,
                HeaderValue::from_static("600"),
            );
            return Ok(resp);
        }
        return Err(StatusCode::FORBIDDEN);
    }

    let provided = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");

    if !verify_token(provided, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let mut resp = next.run(req).await;
    if let Some(orig) = allowed_cors_origin {
        if let Ok(hv) = HeaderValue::from_str(&orig) {
            resp.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
        }
    }
    apply_security_headers(resp.headers_mut());
    Ok(resp)
}

fn apply_security_headers(headers: &mut axum::http::HeaderMap) {
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data: https:; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'self'; frame-ancestors 'none'",
        ),
    );
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
}

async fn serve_dashboard() -> Response {
    let mut resp = Html(include_str!("../../../ui/index.html")).into_response();
    apply_security_headers(resp.headers_mut());
    resp
}

async fn serve_design_system() -> Response {
    let mut resp = Html(include_str!("../../../ui/design-system.html")).into_response();
    apply_security_headers(resp.headers_mut());
    resp
}

async fn serve_favicon() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/x-icon"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        FAVICON_ICO,
    )
}

async fn serve_icon_192() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        ICON_192_PNG,
    )
}

async fn serve_icon_512() -> impl IntoResponse {
    (
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        ICON_512_PNG,
    )
}

async fn serve_manifest() -> impl IntoResponse {
    let manifest = r##"{
  "name": "HyperPull Turbo Download Studio",
  "short_name": "HyperPull",
  "start_url": "/",
  "display": "standalone",
  "background_color": "#070b14",
  "theme_color": "#0f172a",
  "icons": [
    { "src": "/icon-192.png", "sizes": "192x192", "type": "image/png" },
    { "src": "/icon-512.png", "sizes": "512x512", "type": "image/png" }
  ]
}"##;
    (
        [(header::CONTENT_TYPE, "application/manifest+json")],
        manifest,
    )
}

async fn get_system_status(State(state): State<Arc<AppState>>) -> Json<SystemStatus> {
    let s = state.settings.read().clone();
    let sched_active = !s.schedule_enabled || state.scheduler_force_running.load(Ordering::Relaxed) || is_within_schedule_days_and_window(&s.schedule_days, &s.schedule_start, &s.schedule_stop);
    let (_, alt_active, active_mbps) = compute_active_speed_cap(&s);
    Json(SystemStatus {
        version: "12.1.1",
        ffmpeg_available: media_convert::find_ffmpeg().is_some(),
        ytdlp_available: media_convert::find_ytdlp().is_some(),
        js_runtime_available: media_convert::find_js_runtime().is_some(),
        schedule_active_now: sched_active,
        nvenc_hevc_available: detect_nvenc_caps().hevc_nvenc,
        archive_tool: archive_tool_label(),
        aria2c_available: find_aria2c().is_some(),
        lan_remote_enabled: s.lan_remote_enabled,
        alt_speed_active_now: alt_active,
        active_speed_cap_mbps: active_mbps,
        free_disk_bytes: get_free_disk_bytes(&PathBuf::from(&s.download_dir)).unwrap_or(0),
    })
}

async fn probe_formats(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ProbeRequest>,
) -> Result<Json<ProbeResponse>, (StatusCode, String)> {
    let mut settings = state.settings.read().clone();
    let mut hdrs = req.headers.unwrap_or_default();
    let host_for_proxy = Url::parse(req.url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    if !host_for_proxy.is_empty() {
        inject_host_custom_headers(&state.db, &host_for_proxy, &mut hdrs);
        inject_dpapi_basic_auth(&state.db, &host_for_proxy, &mut hdrs);
        inject_dpapi_site_cookies(&state.db, &host_for_proxy, &mut hdrs);
    }
    let (client, _c2, eff_proxy) = clients_for_host(&state, &host_for_proxy);
    settings.proxy_url = eff_proxy.unwrap_or_default();

    probe_url_universal(&client, &req.url, &hdrs, &settings)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

async fn sse_events(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Query(q): Query<TokenQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let expected_host = format!("127.0.0.1:{BIND_PORT}");
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| h == expected_host)
        .unwrap_or(false);
    if !host_ok {
        return Err(StatusCode::FORBIDDEN);
    }
    let provided = q.token.as_deref().unwrap_or("");
    if !verify_token(provided, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let st = state.clone();
    let s = stream::unfold((st, String::new()), |(state, mut prev_payload)| async move {
        loop {
            let (payload, has_running) = {
                let guard = state.jobs.read();
                let mut list: Vec<JobSnapshot> = guard.values().map(|j| j.snapshot()).collect();
                list.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
                let active = guard.values().any(|j| j.running.load(Ordering::Relaxed));
                (serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()), active)
            };

            if payload != prev_payload {
                prev_payload = payload.clone();
                return Some((Ok(Event::default().data(payload)), (state, prev_payload)));
            }

            let wait_ms = if has_running { 250 } else { 4000 };
            tokio::select! {
                _ = state.ui_notify.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(wait_ms)) => {}
            }
        }
    });

    Ok(Sse::new(s).keep_alive(KeepAlive::default()))
}

async fn list_downloads(State(state): State<Arc<AppState>>) -> Json<Vec<JobSnapshot>> {
    let guard = state.jobs.read();
    let mut items: Vec<JobSnapshot> = guard.values().map(|j| j.snapshot()).collect();
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    Json(items)
}

fn inject_dpapi_basic_auth(db: &Database, host: &str, headers: &mut HashMap<String, String>) {
    let already_has_auth = headers.keys().any(|k| k.eq_ignore_ascii_case("authorization"));
    if already_has_auth {
        return;
    }
    if let Some(secret) = db.find_matching_login(host) {
        if let Ok(cipher) = hex::decode(secret.password_dpapi_hex.trim()) {
            if let Ok(plain_bytes) = dpapi_unprotect(&cipher) {
                if let Ok(pass) = String::from_utf8(plain_bytes) {
                    let b64 = base64_encode(format!("{}:{pass}", secret.username).as_bytes());
                    headers.insert("authorization".into(), format!("Basic {b64}"));
                }
            }
        }
    }
}



fn inject_dpapi_site_cookies(db: &Database, host: &str, headers: &mut HashMap<String, String>) {
    let already_has_cookie = headers.keys().any(|k| k.eq_ignore_ascii_case("cookie"));
    if already_has_cookie || host.trim().is_empty() {
        return;
    }
    if let Some(secret) = db.find_matching_cookie(host) {
        if let Ok(cipher) = hex::decode(secret.cookie_dpapi_hex.trim()) {
            if let Ok(plain_bytes) = dpapi_unprotect(&cipher) {
                if let Ok(cookie_val) = String::from_utf8(plain_bytes) {
                    if !cookie_val.trim().is_empty() {
                        headers.insert("cookie".into(), cookie_val);
                    }
                }
            }
        }
    }
}

fn inject_host_custom_headers(db: &Database, host: &str, headers: &mut HashMap<String, String>) {
    if host.trim().is_empty() {
        return;
    }
    if let Some(rule) = db.find_matching_host_rule(host) {
        if !rule.custom_headers.is_empty() {
            for (k, v) in sanitize_headers(&rule.custom_headers) {
                let already = headers.keys().any(|ek| ek.eq_ignore_ascii_case(&k));
                if !already {
                    headers.insert(k, v);
                }
            }
        }
    }
}

async fn create_download(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DownloadRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let normalized_url = normalize_webdav_url(req.url.trim());
    let raw_trimmed = normalized_url.as_str();
    let is_magnet = raw_trimmed.starts_with("magnet:?");
    let is_local_torrent = raw_trimmed.to_ascii_lowercase().ends_with(".torrent") && PathBuf::from(raw_trimmed).is_file();
    let host = if is_magnet || is_local_torrent {
        "BitTorrent".to_string()
    } else {
        let parsed = Url::parse(raw_trimmed).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        parsed.host_str().unwrap_or("unknown").to_string()
    };
    let settings = state.settings.read().clone();

    if settings.skip_duplicate_urls && !req.force_duplicate.unwrap_or(false) {
        let dup_found = state
            .jobs
            .read()
            .values()
            .find(|j| {
                let st = j.status.lock();
                *st != "Cancelled" && !st.starts_with("Error") && j.url.lock().eq_ignore_ascii_case(raw_trimmed)
            })
            .map(|j| (j.filename.lock().clone(), j.status.lock().clone()));
        if let Some((dup_name, dup_st)) = dup_found {
            return Err((
                StatusCode::CONFLICT,
                format!("Duplicate URL already in HyperPull ({dup_st}): {dup_name}"),
            ));
        }
    }

    let inferred_cat = if is_magnet || is_local_torrent {
        "Archives"
    } else {
        let by_name = req
            .filename
            .as_deref()
            .map(infer_category_from_url_or_name)
            .unwrap_or("General");
        if by_name != "General" {
            by_name
        } else {
            infer_category_from_url_or_name(raw_trimmed)
        }
    };
    let category = match req.category.as_deref() {
        Some(c) if !c.trim().is_empty() && c != "General" => c.to_string(),
        _ => inferred_cat.to_string(),
    };
    let quality = req.quality.clone().unwrap_or_else(|| "best".into());

    let incognito = req.incognito.unwrap_or(false);
    let mut headers = req.headers.unwrap_or_default();
    inject_host_custom_headers(&state.db, &host, &mut headers);
    inject_dpapi_basic_auth(&state.db, &host, &mut headers);
    inject_dpapi_site_cookies(&state.db, &host, &mut headers);

    let title_host = headers
        .get("referer")
        .and_then(|r| Url::parse(r).ok())
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_else(|| host.clone());
    let cleaned_page_title = req
        .page_title
        .as_deref()
        .map(|t| clean_page_title_with_host(t, &title_host, None))
        .filter(|s| !s.is_empty());

    let initial_name = req
        .filename
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| cleaned_page_title.clone())
        .unwrap_or_else(|| format!("Resolving {host}..."));

    let (route_dir, route_tags, route_lanes) =
        state.db.evaluate_routing_rules(&initial_name, req.url.trim(), &host);
    let host_rule = state.db.find_matching_host_rule(&host);
    let lanes = route_lanes
        .or_else(|| host_rule.as_ref().map(|r| r.max_connections))
        .unwrap_or_else(|| req.max_connections.unwrap_or(settings.default_connections))
        .clamp(1, 64);

    let mut merged_tags = req.tags.clone().unwrap_or_default();
    merged_tags.extend(route_tags);
    let clean_tags = normalize_tags(&merged_tags);

    let custom_save_dir = req
        .custom_save_dir
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or(route_dir);

    let expected_checksum = req
        .expected_checksum
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    if let Some(ref exp) = expected_checksum {
        parse_expected_checksum(exp).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    }

    let target_queue_id = req
        .queue_id
        .as_deref()
        .map(sanitize_queue_id)
        .unwrap_or_else(|| "main".into());
    let matched_queue = state
        .db
        .list_queues()
        .ok()
        .and_then(|qs| qs.into_iter().find(|q| q.id == target_queue_id));
    let outside_schedule = match matched_queue {
        Some(ref q) => !is_queue_active_now(q, state.scheduler_force_running.load(Ordering::Acquire)),
        None => {
            settings.schedule_enabled
                && !state.scheduler_force_running.load(Ordering::Acquire)
                && !is_within_schedule_days_and_window(&settings.schedule_days, &settings.schedule_start, &settings.schedule_stop)
        }
    };
    let init_status = if outside_schedule { "Scheduled" } else { "Queued" };
    let init_detail = if outside_schedule {
        format!(
            "Scheduled — waiting for window ({}–{})",
            settings.schedule_start, settings.schedule_stop
        )
    } else {
        format!(
            "Queued (max {} simultaneous)",
            settings.max_concurrent_downloads.clamp(1, 16)
        )
    };

    let id = Uuid::new_v4().to_string();
    let created_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let job = Arc::new(DownloadJob {
        id: id.clone(),
        created_at,
        url: parking_lot::Mutex::new(normalized_url),
        filename: parking_lot::Mutex::new(initial_name),
        page_title: cleaned_page_title,
        dest_path: parking_lot::Mutex::new(String::new()),
        host,
        category: category.clone(),
        quality,
        format_id: req.format_id,
        output_format: req.output_format,
        audio_url: req.audio_url,
        known_size: req.known_size,
        known_mime: req.known_mime,
        dispatch_ms: 0.into(),
        media_type: parking_lot::Mutex::new("DIRECT".into()),
        incognito,
        headers: parking_lot::Mutex::new(headers),
        max_connections: lanes.into(),
        sequential: req.sequential.unwrap_or(false).into(),
        expected_checksum: parking_lot::Mutex::new(expected_checksum),
        checksum_status: parking_lot::Mutex::new(String::new()),
        tags: parking_lot::Mutex::new(clean_tags),
        custom_save_dir: parking_lot::Mutex::new(custom_save_dir),
        mirrors: parking_lot::Mutex::new(
            req.mirrors
                .unwrap_or_default()
                .into_iter()
                .map(|m| m.trim().to_string())
                .filter(|m| m.starts_with("http://") || m.starts_with("https://"))
                .collect(),
        ),
        torrent_select_files: req.torrent_select_files,
        is_live_dvr: false.into(),
        stop_dvr_flag: false.into(),
        protocol_used: parking_lot::Mutex::new("HTTP/1.1".into()),
        h2_fallback_active: false.into(),
        priority: std::sync::atomic::AtomicU8::new(req.priority.unwrap_or(1).min(2)),
        queue_order: std::sync::atomic::AtomicI64::new(0),
        queue_id: parking_lot::Mutex::new(target_queue_id),
        retry_count: std::sync::atomic::AtomicU32::new(0),
        next_retry_at_ms: std::sync::atomic::AtomicU64::new(0),
        lanes_notify: Arc::new(Notify::new()),
        total_bytes: 0.into(),
        downloaded_bytes: 0.into(),
        bytes_transferred_meter: 0.into(),
        speed_bps: 0.into(),
        peak_bps: 0.into(),
        speed_limit_bps: 0.into(),
        active_sockets: 0.into(),
        status: parking_lot::Mutex::new(init_status.into()),
        detail: parking_lot::Mutex::new(init_detail),
        etag: parking_lot::Mutex::new(None),
        last_modified: parking_lot::Mutex::new(None),
        sha256: parking_lot::Mutex::new(None),
        pause_flag: false.into(),
        cancel_flag: false.into(),
        running: false.into(),
        segments: parking_lot::Mutex::new(Vec::new()),
    });

    state.jobs.write().insert(id, job.clone());
    if !outside_schedule {
        dispatch_queue(&state);
    }
    state.ui_notify.notify_waiters();

    Ok(Json(job.snapshot()))
}

fn spawn_job_immediate(state: &Arc<AppState>, job: Arc<DownloadJob>, is_resume: bool) {
    let rule = state.db.find_matching_host_rule(&job.host);
    let host_protocol = rule
        .as_ref()
        .map(|r| validate_protocol_mode(&r.protocol))
        .unwrap_or_else(|| "auto".into());
    let connect_delay_ms = rule
        .as_ref()
        .map(|r| r.connect_delay_ms.min(10_000))
        .unwrap_or(0);
    let (client_h1, client_h2, eff_proxy) = clients_for_host(state, &job.host);
    let db = state.db.clone();
    let mut settings = state.settings.read().clone();
    settings.proxy_url = eff_proxy.unwrap_or_default();
    let dir = job
        .custom_save_dir
        .lock()
        .clone()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| resolve_category_dir(&settings, &job.category));
    let st_after = state.clone();

    tokio::spawn(async move {
        let _ = run_download_job(
            client_h1,
            client_h2,
            db,
            settings,
            dir,
            job,
            is_resume,
            host_protocol,
            connect_delay_ms,
        )
        .await;
        dispatch_queue(&st_after);
        st_after.ui_notify.notify_waiters();
    });
}

async fn pause_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    if let Some(job) = state.jobs.read().get(&id) {
        if job.running.load(Ordering::Acquire) {
            job.pause_flag.store(true, Ordering::Release);
        } else {
            *job.status.lock() = "Paused".into();
            *job.detail.lock() = "Paused by user".into();
        }
        state.ui_notify.notify_waiters();
        return StatusCode::ACCEPTED;
    }
    StatusCode::NOT_FOUND
}

async fn resume_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<ResumeQuery>,
) -> StatusCode {
    let job_opt = state.jobs.read().get(&id).cloned();
    if let Some(job) = job_opt {
        if !job.running.load(Ordering::Acquire) {
            job.pause_flag.store(false, Ordering::Release);
            job.cancel_flag.store(false, Ordering::Release);
            job.retry_count.store(0, Ordering::Relaxed);
            job.next_retry_at_ms.store(0, Ordering::Relaxed);
            let is_resume = !job.dest_path.lock().is_empty();
            if q.force.unwrap_or(false) {
                *job.status.lock() = "Queued".into();
                *job.detail.lock() = "Force-started by user".into();
                spawn_job_immediate(&state, job, is_resume);
            } else {
                *job.status.lock() = "Queued".into();
                *job.detail.lock() = "Queued — waiting for available slot".into();
                dispatch_queue(&state);
            }
            state.ui_notify.notify_waiters();
        }
        return StatusCode::ACCEPTED;
    }
    StatusCode::NOT_FOUND
}

async fn open_download_folder(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let dest = match state.jobs.read().get(&id) {
        Some(j) => j.dest_path.lock().clone(),
        None => return StatusCode::NOT_FOUND,
    };
    if dest.is_empty() {
        return StatusCode::BAD_REQUEST;
    }
    let path = strip_verbatim_prefix(&PathBuf::from(&dest));
    if !path.exists() {
        return StatusCode::NOT_FOUND;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("explorer.exe")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    StatusCode::NO_CONTENT
}

async fn pause_all(State(state): State<Arc<AppState>>) -> StatusCode {
    for job in state.jobs.read().values() {
        if job.running.load(Ordering::Acquire) {
            job.pause_flag.store(true, Ordering::Release);
        } else {
            let mut st = job.status.lock();
            if *st == "Queued" || *st == "Scheduled" {
                *st = "Paused".into();
            }
        }
    }
    state.ui_notify.notify_waiters();
    StatusCode::ACCEPTED
}

async fn resume_all(State(state): State<Arc<AppState>>) -> StatusCode {
    for job in state.jobs.read().values() {
        if !job.running.load(Ordering::Acquire) {
            let mut st = job.status.lock();
            if *st == "Paused" || *st == "Scheduled" {
                job.pause_flag.store(false, Ordering::Release);
                job.cancel_flag.store(false, Ordering::Release);
                *st = "Queued".into();
            }
        }
    }
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    StatusCode::ACCEPTED
}

async fn clear_finished(State(state): State<Arc<AppState>>) -> StatusCode {
    let to_remove: Vec<String> = state
        .jobs
        .read()
        .iter()
        .filter(|(_, j)| {
            let st = j.status.lock();
            *st == "Completed" || *st == "Cancelled" || st.starts_with("Error")
        })
        .map(|(id, _)| id.clone())
        .collect();

    if !to_remove.is_empty() {
        let mut guard = state.jobs.write();
        for id in &to_remove {
            guard.remove(id);
            let _ = state.db.delete_job(id);
        }
        state.ui_notify.notify_waiters();
    }
    StatusCode::NO_CONTENT
}

async fn delete_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DeleteQuery>,
) -> StatusCode {
    let removed = state.jobs.write().remove(&id);
    if let Some(job) = removed {
        job.cancel_flag.store(true, Ordering::Release);
        let _ = state.db.delete_job(&id);
        if q.delete_file.unwrap_or(false) {
            let dest_str = job.dest_path.lock().clone();
            if !dest_str.is_empty() {
                let target = strip_verbatim_prefix(&PathBuf::from(&dest_str));
                tokio::spawn(async move {
                    let hls_parts = target.with_extension("hls_parts");
                    let dash_parts = target.with_extension("dash_parts");
                    let v_tmp = target.with_extension("v_part.tmp");
                    let a_tmp = target.with_extension("a_part.tmp");
                    for _ in 0..10 {
                        let _ = std::fs::remove_dir_all(&hls_parts);
                        let _ = std::fs::remove_dir_all(&dash_parts);
                        let _ = std::fs::remove_file(&v_tmp);
                        let _ = std::fs::remove_file(&a_tmp);
                        if !target.exists() || std::fs::remove_file(&target).is_ok() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                    }
                });
            }
        }
        dispatch_queue(&state);
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

async fn get_settings(State(state): State<Arc<AppState>>) -> Json<AppSettings> {
    Json(state.settings.read().clone())
}

async fn update_settings(
    State(state): State<Arc<AppState>>,
    Json(mut new_s): Json<AppSettings>,
) -> Result<Json<AppSettings>, (StatusCode, String)> {
    new_s.default_connections = new_s.default_connections.clamp(1, 64);
    new_s.max_concurrent_downloads = new_s.max_concurrent_downloads.clamp(1, 16);
    if new_s.speed_limit_mbps < 0.0 || !new_s.speed_limit_mbps.is_finite() {
        new_s.speed_limit_mbps = 0.0;
    }
    if new_s.alt_speed_limit_mbps < 0.0 || !new_s.alt_speed_limit_mbps.is_finite() {
        new_s.alt_speed_limit_mbps = 0.0;
    }
    new_s.proxy_url = validate_proxy_url(&new_s.proxy_url)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if new_s.proxy_url == "direct" {
        new_s.proxy_url.clear();
    }
    new_s.ytdlp_cookies_browser = validate_cookies_browser(&new_s.ytdlp_cookies_browser);
    new_s.smart_mode_preset = match new_s.smart_mode_preset.trim().to_ascii_lowercase().as_str() {
        "best_mp4" => "best_mp4",
        "1080p_mp4" => "1080p_mp4",
        "720p_mp4" => "720p_mp4",
        "best_mkv" => "best_mkv",
        "audio_mp3" => "audio_mp3",
        "audio_flac" => "audio_flac",
        _ => "1080p_mp4",
    }
    .to_string();
    new_s.on_queue_complete = match new_s.on_queue_complete.trim().to_ascii_lowercase().as_str() {
        "sleep" => "sleep".into(),
        "shutdown" => "shutdown".into(),
        _ => "none".into(),
    };

    if !new_s.extension_ids.trim().is_empty() {
        let mut valid_origins = Vec::new();
        for raw_id in new_s.extension_ids.split(|c: char| c == ',' || c.is_whitespace()) {
            let t = raw_id.trim();
            if t.is_empty() {
                continue;
            }
            let valid = validate_extension_id(t).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
            valid_origins.push(format!("chrome-extension://{valid}/"));
        }
        if !valid_origins.is_empty() {
            register_native_messaging_origins(&valid_origins)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
            let mut w = state.allowed_ext_origins.write();
            for o in &valid_origins {
                w.insert(o.trim_end_matches('/').to_ascii_lowercase());
            }
        }
    }

    let proxy_opt = if new_s.proxy_url.trim().is_empty() {
        None
    } else {
        Some(new_s.proxy_url.trim())
    };
    let rebuilt_h1 =
        build_high_speed_client(proxy_opt).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let rebuilt_h2 =
        build_http2_client(proxy_opt).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

    state
        .db
        .save_settings(&new_s)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    *state.client_h1.write() = rebuilt_h1;
    *state.client_h2.write() = rebuilt_h2;
    state.proxy_clients.write().clear();
    *state.settings.write() = new_s.clone();

    new_s.lan_remote_port = new_s.lan_remote_port.clamp(1024, 65535);
    if new_s.lan_remote_pin.trim().len() < 4 {
        new_s.lan_remote_pin = generate_six_digit_pin();
    }
    if new_s.torrent_seed_ratio < 0.0 || !new_s.torrent_seed_ratio.is_finite() {
        new_s.torrent_seed_ratio = 0.0;
    }
    new_s.auto_retry_max = new_s.auto_retry_max.min(10);
    new_s.auto_retry_delay_secs = new_s.auto_retry_delay_secs.clamp(5, 300);
    new_s.watch_dir = new_s.watch_dir.trim().to_string();
    new_s.schedule_days = normalize_schedule_days(&new_s.schedule_days);
    new_s.file_conflict_policy = validate_conflict_policy(&new_s.file_conflict_policy);
    new_s.category_dirs.retain(|k, v| !k.trim().is_empty() && !v.trim().is_empty());
    new_s.auto_prune_completed_days = new_s.auto_prune_completed_days.min(3650);
    new_s.ytdlp_sponsorblock = validate_sponsorblock_mode(&new_s.ytdlp_sponsorblock);
    let _ = state.db.save_settings(&new_s);
    *state.settings.write() = new_s.clone();
    sync_lan_remote_server(&state);
    sync_main_queue_from_settings(&state);
    prune_completed_history(&state);
    scheduler_tick(&state);
    Ok(Json(new_s))
}

async fn list_logins(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SiteLoginSummary>>, (StatusCode, String)> {
    state
        .db
        .list_site_logins()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SaveLoginRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let domain = validate_domain_pattern(&req.domain)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let user = req.username.trim();
    if user.is_empty() || req.password.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Username and password are required".into()));
    }
    let encrypted = dpapi_protect(req.password.as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let hex_blob = hex::encode(encrypted);
    state
        .db
        .upsert_site_login(&domain, user, &hex_blob)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

async fn delete_login(
    State(state): State<Arc<AppState>>,
    AxumPath(domain): AxumPath<String>,
) -> StatusCode {
    let clean = domain.trim().to_ascii_lowercase();
    let _ = state.db.delete_site_login(&clean);
    StatusCode::NO_CONTENT
}

async fn list_host_rules(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<HostRule>>, (StatusCode, String)> {
    state
        .db
        .list_host_rules()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_host_rule(
    State(state): State<Arc<AppState>>,
    Json(mut rule): Json<HostRule>,
) -> Result<StatusCode, (StatusCode, String)> {
    rule.domain = validate_domain_pattern(&rule.domain)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    rule.max_connections = rule.max_connections.clamp(1, 64);
    rule.protocol = validate_protocol_mode(&rule.protocol);
    rule.connect_delay_ms = rule.connect_delay_ms.min(10_000);
    rule.proxy_url = validate_proxy_url(&rule.proxy_url)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    rule.custom_headers = sanitize_headers(&rule.custom_headers);
    state.proxy_clients.write().clear();
    state
        .db
        .upsert_host_rule(&rule)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}


async fn list_host_states() -> Json<Vec<HostGovernorSnapshot>> {
    Json(host_governor().snapshots())
}

async fn clear_host_states() -> StatusCode {
    host_governor().clear_all();
    StatusCode::NO_CONTENT
}


async fn diagnose_connection(
    State(state): State<Arc<AppState>>,
    Json(req): Json<DiagnoseRequest>,
) -> Result<Json<ConnectionDiagnosticReport>, (StatusCode, String)> {
    let raw = req.url.trim();
    if raw.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Enter a URL to run diagnostics".into()));
    }
    let host = Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let matched_rule = if !host.is_empty() {
        state.db.find_matching_host_rule(&host)
    } else {
        None
    };
    let (c1, c2, eff_proxy) = clients_for_host(&state, &host);
    let mut hdrs = HashMap::new();
    if !host.is_empty() {
        inject_host_custom_headers(&state.db, &host, &mut hdrs);
        inject_dpapi_basic_auth(&state.db, &host, &mut hdrs);
        inject_dpapi_site_cookies(&state.db, &host, &mut hdrs);
    }
    let allow_lan = state.settings.read().allow_lan;
    let report = diagnose_url_connection(
        &c1,
        &c2,
        raw,
        &hdrs,
        allow_lan,
        matched_rule.as_ref(),
        eff_proxy.as_deref(),
    )
    .await;
    Ok(Json(report))
}

async fn delete_host_rule(
    State(state): State<Arc<AppState>>,
    AxumPath(domain): AxumPath<String>,
) -> StatusCode {
    let clean = domain.trim().to_ascii_lowercase();
    let _ = state.db.delete_host_rule(&clean);
    state.proxy_clients.write().clear();
    StatusCode::NO_CONTENT
}

fn register_native_messaging_origins(origins: &[String]) -> anyhow::Result<()> {
    let exe_dir = std::env::current_exe()?
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Cannot resolve exe directory"))?
        .to_path_buf();
    let host_exe = strip_verbatim_prefix(&exe_dir.join("hyperpull-host.exe"));
    let manifest_path = strip_verbatim_prefix(&exe_dir.join("io.hyperpull.bridge.json"));

    let manifest = json!({
        "name": "io.hyperpull.bridge",
        "description": "HyperPull Secure Native Messaging Host",
        "path": host_exe.to_string_lossy(),
        "type": "stdio",
        "allowed_origins": origins
    });
    std::fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;

    let ff_manifest_path = strip_verbatim_prefix(&exe_dir.join("io.hyperpull.bridge.firefox.json"));
    let ff_manifest = json!({
        "name": "io.hyperpull.bridge",
        "description": "HyperPull Secure Native Messaging Host (Firefox)",
        "path": host_exe.to_string_lossy(),
        "type": "stdio",
        "allowed_extensions": ["hyperpull@hyperpull.local"]
    });
    let _ = std::fs::write(&ff_manifest_path, serde_json::to_string_pretty(&ff_manifest)?);

    #[cfg(target_os = "windows")]
    {
        for key in [
            r"HKCU\Software\Google\Chrome\NativeMessagingHosts\io.hyperpull.bridge",
            r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\io.hyperpull.bridge",
            r"HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\io.hyperpull.bridge",
        ] {
            let mut cmd = std::process::Command::new("reg.exe");
            cmd.args(["add", key, "/ve", "/t", "REG_SZ", "/d"])
                .arg(manifest_path.to_string_lossy().as_ref())
                .arg("/f");
            let _ = cmd.output();
        }
        let mut ff_cmd = std::process::Command::new("reg.exe");
        ff_cmd
            .args([
                "add",
                r"HKCU\Software\Mozilla\NativeMessagingHosts\io.hyperpull.bridge",
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
            ])
            .arg(ff_manifest_path.to_string_lossy().as_ref())
            .arg("/f");
        let _ = ff_cmd.output();
    }
    Ok(())
}

async fn trigger_shutdown(State(state): State<Arc<AppState>>) -> StatusCode {
    let _ = state.shutdown_tx.send(true);
    StatusCode::ACCEPTED
}

fn resolve_category_dir(settings: &AppSettings, category: &str) -> PathBuf {
    if let Some(custom) = settings.category_dirs.get(category) {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let base = PathBuf::from(&settings.download_dir);
    match category {
        "Video" => base.join("Video"),
        "Audio" => base.join("Audio"),
        "Images" => base.join("Images"),
        "3D Models" => base.join("3D_Models"),
        "Archives" => base.join("Archives"),
        "Software" => base.join("Software"),
        "Documents" => base.join("Documents"),
        _ => base,
    }
}


// ================= P3: SITE GRABBER BULK CRAWLER =================
async fn grabber_crawl(
    State(state): State<Arc<AppState>>,
    Json(req): Json<GrabberRequest>,
) -> Result<Json<GrabberResponse>, (StatusCode, String)> {
    let client = state.client_h1.read().clone();
    let settings = state.settings.read().clone();
    let mut hdrs = HashMap::new();
    if let Ok(u) = Url::parse(req.url.trim()) {
        if let Some(host) = u.host_str() {
            inject_dpapi_basic_auth(&state.db, host, &mut hdrs);
        }
    }
    crawl_site(&client, &req, &hdrs, settings.allow_lan)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

// ================= P3: LOCAL H.265 / NVENC MEDIA CONVERTER =================
async fn convert_scan(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ConvertScanQuery>,
) -> Json<ConvertScanResponse> {
    let dir_str = q
        .dir
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state.settings.read().download_dir.clone());
    let scan_path = PathBuf::from(dir_str.trim());
    let dir_display = strip_verbatim_prefix(&scan_path).to_string_lossy().to_string();
    let files = tokio::task::spawn_blocking(move || scan_local_media_files(&scan_path))
        .await
        .unwrap_or_default();
    let nvenc = tokio::task::spawn_blocking(detect_nvenc_caps)
        .await
        .unwrap_or(NvencCaps {
            hevc_nvenc: false,
            h264_nvenc: false,
        });
    Json(ConvertScanResponse {
        nvenc,
        dir: dir_display,
        files,
    })
}

async fn list_convert_jobs(State(state): State<Arc<AppState>>) -> Json<Vec<ConvertJobSnapshot>> {
    Json(state.convert_jobs.read().clone())
}

async fn clear_convert_jobs(State(state): State<Arc<AppState>>) -> StatusCode {
    state
        .convert_jobs
        .write()
        .retain(|j| j.status == "Queued" || j.status == "Converting");
    StatusCode::NO_CONTENT
}

async fn start_convert_jobs(
    State(state): State<Arc<AppState>>,
    Json(req): Json<StartConvertRequest>,
) -> Result<Json<Vec<ConvertJobSnapshot>>, (StatusCode, String)> {
    let preset = match req.preset.trim().to_ascii_lowercase().as_str() {
        "hevc_ultra" => "hevc_ultra",
        "h264_compat" => "h264_compat",
        "remux_mp4" => "remux_mp4",
        "audio_mp3" => "audio_mp3",
        "audio_flac" => "audio_flac",
        _ => "hevc_compact",
    }
    .to_string();
    let delete_source = req.delete_source.unwrap_or(false);
    let keep_smaller_original = req.keep_smaller_original.unwrap_or(true);
    let target_format = req.target_format.clone();
    let video_codec = req.video_codec.clone();
    let crf = req.crf;
    let scale = req.scale.clone();

    let mut targets: Vec<PathBuf> = Vec::new();
    for raw in &req.paths {
        let trimmed = raw.trim().trim_matches('"');
        if trimmed.is_empty() {
            continue;
        }
        let p = PathBuf::from(trimmed);
        if p.is_file() {
            let ext_ok = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "mp4" | "mkv" | "webm" | "mov" | "ts" | "avi" | "flv" | "wmv" | "m4v"
                            | "mp3" | "m4a" | "wav" | "flac" | "ogg" | "opus" | "aac"
                    )
                })
                .unwrap_or(false);
            if ext_ok {
                targets.push(p);
            }
        } else if p.is_dir() {
            for f in scan_local_media_files(&p) {
                targets.push(PathBuf::from(f.path));
            }
        }
    }

    if targets.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "No valid local media files found in the selected path(s).".into(),
        ));
    }

    let mut created = Vec::new();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    for path in targets {
        let id = Uuid::new_v4().to_string();
        let in_bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let in_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("media")
            .to_string();
        let resolved_fmt = normalize_target_format(&preset, target_format.as_deref())
            .unwrap_or_else(|_| "mp4".into())
            .to_uppercase();
        let snap = ConvertJobSnapshot {
            id: id.clone(),
            input_path: strip_verbatim_prefix(&path).to_string_lossy().to_string(),
            output_path: String::new(),
            input_name: in_name,
            preset: preset.clone(),
            target_format: resolved_fmt,
            encoder: String::new(),
            status: "Queued".into(),
            detail: "Waiting for GPU/FFmpeg slot...".into(),
            input_bytes: in_bytes,
            output_bytes: 0,
            saved_pct: 0.0,
            progress_pct: 0.0,
            speed_x: String::new(),
            eta_secs: 0,
            duration_secs: 0.0,
            elapsed_secs: 0.0,
            created_at: now_ms,
        };
        state.convert_jobs.write().insert(0, snap.clone());
        created.push(snap);

        let st = state.clone();
        let pr = preset.clone();
        let conv_opts = ConvertOptions {
            preset: pr.clone(),
            target_format: target_format.clone(),
            video_codec: video_codec.clone(),
            crf,
            scale: scale.clone(),
            delete_source,
            keep_smaller_original,
        };
        tokio::spawn(async move {
            let Ok(_permit) = st.convert_sem.clone().acquire_owned().await else {
                return;
            };
            {
                let mut list = st.convert_jobs.write();
                if let Some(j) = list.iter_mut().find(|x| x.id == id) {
                    j.status = "Converting".into();
                    j.detail = format!("Encoding with FFmpeg ({pr})...");
                }
            }

            let st_prog = st.clone();
            let id_prog = id.clone();
            match convert_local_media(&path, &conv_opts, move |p| {
                let mut list = st_prog.convert_jobs.write();
                if let Some(j) = list.iter_mut().find(|x| x.id == id_prog) {
                    j.encoder = p.encoder_label;
                    j.progress_pct = p.progress_pct;
                    j.speed_x = p.speed_x.clone();
                    j.eta_secs = p.eta_secs;
                    j.duration_secs = p.duration_secs;
                    let spd_part = if p.speed_x.is_empty() {
                        String::new()
                    } else {
                        format!(" · {}", p.speed_x)
                    };
                    let eta_part = if p.eta_secs > 0 {
                        format!(" · ETA {:02}:{:02}", p.eta_secs / 60, p.eta_secs % 60)
                    } else {
                        String::new()
                    };
                    j.detail = if p.duration_secs > 0.0 {
                        format!("{} · {:.1}%{}{}", j.encoder, p.progress_pct, spd_part, eta_part)
                    } else {
                        format!("{} · {:.0}s encoded{}", j.encoder, p.out_time_secs, spd_part)
                    };
                }
            })
            .await
            {
                Ok(res) => {
                    let out_bytes = std::fs::metadata(&res.output_path).map(|m| m.len()).unwrap_or(0);
                    let saved = if in_bytes > 0 {
                        (1.0 - (out_bytes as f64 / in_bytes as f64)) * 100.0
                    } else {
                        0.0
                    };
                    let mut list = st.convert_jobs.write();
                    if let Some(j) = list.iter_mut().find(|x| x.id == id) {
                        j.output_path = res.output_path.to_string_lossy().to_string();
                        j.encoder = res.encoder_used;
                        j.output_bytes = out_bytes;
                        j.saved_pct = saved;
                        j.progress_pct = 100.0;
                        j.eta_secs = 0;
                        j.elapsed_secs = res.elapsed_secs;
                        if res.kept_smaller_original {
                            j.status = "Kept Original".into();
                            j.detail = format!(
                                "Discarded larger {:.2} MB encode — kept smaller {:.2} MB original ({:.1}s)",
                                res.discarded_output_bytes as f64 / 1_048_576.0,
                                in_bytes as f64 / 1_048_576.0,
                                res.elapsed_secs
                            );
                        } else {
                            j.status = "Completed".into();
                            j.detail = format!(
                                "Saved to {} ({:.1}s)",
                                res.output_path.file_name().and_then(|n| n.to_str()).unwrap_or("output"),
                                res.elapsed_secs
                            );
                        }
                    }
                }
                Err(e) => {
                    let mut list = st.convert_jobs.write();
                    if let Some(j) = list.iter_mut().find(|x| x.id == id) {
                        j.status = "Error".into();
                        j.detail = e.to_string();
                    }
                }
            }
        });
    }

    Ok(Json(created))
}


async fn set_download_speed_limit(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SpeedLimitRequest>,
) -> StatusCode {
    let bps = if req.speed_limit_mbps.is_finite() && req.speed_limit_mbps > 0.0 {
        (req.speed_limit_mbps * 1_048_576.0) as u64
    } else {
        0
    };
    if let Some(job) = state.jobs.read().get(&id) {
        job.speed_limit_bps.store(bps, Ordering::Relaxed);
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

async fn run_update_ytdlp() -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    match update_ytdlp().await {
        Ok(msg) => Ok(Json(json!({ "ok": true, "message": msg }))),
        Err(e) => Err((StatusCode::BAD_REQUEST, e.to_string())),
    }
}


async fn refresh_download_url(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RefreshUrlRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Download job not found".into()))?;

    let raw_input = req.url.trim();
    let (new_url, curl_headers) = if raw_input.to_ascii_lowercase().starts_with("curl ")
        || raw_input.to_ascii_lowercase().starts_with("curl.exe ")
    {
        let parsed_curl = parse_curl_command(raw_input)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid cURL command: {e}")))?;
        (parsed_curl.url, parsed_curl.headers)
    } else {
        (raw_input.to_string(), HashMap::new())
    };

    let parsed = Url::parse(&new_url).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    let new_host = parsed.host_str().unwrap_or("").to_string();

    if job.running.load(Ordering::Acquire) {
        job.pause_flag.store(true, Ordering::Release);
        *job.detail.lock() = "Pausing old socket to apply refreshed download address...".into();
        for _ in 0..50u32 {
            if !job.running.load(Ordering::Acquire) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    let settings = state.settings.read().clone();
    let (client, _c2, _px) = clients_for_host(&state, &new_host);

    let mut merged_hdrs = job.headers.lock().clone();
    for (k, v) in sanitize_headers(&curl_headers) {
        merged_hdrs.insert(k, v);
    }
    if let Some(new_h) = req.headers {
        for (k, v) in sanitize_headers(&new_h) {
            merged_hdrs.insert(k, v);
        }
    }
    if !new_host.is_empty() {
        inject_host_custom_headers(&state.db, &new_host, &mut merged_hdrs);
        inject_dpapi_basic_auth(&state.db, &new_host, &mut merged_hdrs);
        inject_dpapi_site_cookies(&state.db, &new_host, &mut merged_hdrs);
    }

    let old_host = job.host.clone();
    host_governor().clear_cooldown(&old_host);
    if !new_host.is_empty() {
        host_governor().clear_cooldown(&new_host);
    }

    let existing_total = job.total_bytes.load(Ordering::Relaxed);
    let existing_dl = job.downloaded_bytes.load(Ordering::Relaxed);
    if existing_total > 0 && existing_dl > 0 && !req.force_mismatch.unwrap_or(false) {
        let (remote_size, _ranges) =
            probe_remote_size(&client, &new_url, &merged_hdrs, settings.allow_lan)
                .await
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("Refresh probe failed: {e}")))?;
        if remote_size > 0 && remote_size != existing_total {
            return Err((
                StatusCode::CONFLICT,
                format!(
                    "Size mismatch! Existing file is {existing_total} bytes, new URL is {remote_size} bytes. Check 'Force resume' to override."
                ),
            ));
        }
    }

    {
        *job.url.lock() = new_url.clone();
        *job.headers.lock() = merged_hdrs;
        *job.etag.lock() = None;
        *job.status.lock() = "Queued".into();
        *job.detail.lock() = if existing_dl > 0 {
            format!("Download address refreshed ({new_host}) — resuming partial file...")
        } else {
            format!("Download address refreshed ({new_host}) — restarting transfer...")
        };
    }
    job.retry_count.store(0, Ordering::Relaxed);
    job.next_retry_at_ms.store(0, Ordering::Relaxed);
    job.pause_flag.store(false, Ordering::Release);
    job.cancel_flag.store(false, Ordering::Release);
    if !job.incognito {
        let _ = state.db.upsert_job(&job.to_persisted());
    }

    {
        let mut rc = state.refresh_capture.lock();
        if rc.as_ref().map(|t| t.job_id == id).unwrap_or(false) {
            *rc = None;
        }
    }
    activity_log().record(
        "OK",
        "REFRESH",
        format!("Refreshed download address for '{}' -> {new_host}", job.filename.lock()),
    );
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    Ok(Json(job.snapshot()))
}

async fn set_download_lanes(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<LiveLanesRequest>,
) -> StatusCode {
    let clamped = req.max_connections.clamp(1, 64);
    if let Some(job) = state.jobs.read().get(&id) {
        job.max_connections.store(clamped, Ordering::Relaxed);
        job.lanes_notify.notify_waiters();
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

#[cfg(target_os = "windows")]
fn open_with_windows_shell(path: &PathBuf) -> bool {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: *mut c_void,
            lp_operation: *const u16,
            lp_file: *const u16,
            lp_parameters: *const u16,
            lp_directory: *const u16,
            n_show_cmd: i32,
        ) -> isize;
    }
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let mut file_w: Vec<u16> = path.as_os_str().encode_wide().collect();
    file_w.push(0);
    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file_w.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    ret > 32
}

async fn preview_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Job not found".into()))?;
    let dest = job.dest_path.lock().clone();
    if dest.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Download file not yet created on disk".into()));
    }
    let base_path = strip_verbatim_prefix(&PathBuf::from(&dest));

    let candidates = [
        base_path.clone(),
        base_path.with_extension("v_part.tmp"),
        base_path.with_extension("raw_audio.tmp"),
        PathBuf::from(format!("{}.part", base_path.display())),
    ];
    let path = candidates
        .into_iter()
        .find(|p| p.is_file() && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
        .ok_or_else(|| {
            (
                StatusCode::NOT_FOUND,
                "Media file is not on disk yet - wait a second for initial bytes to flush.".into(),
            )
        })?;

    let downloaded = job.downloaded_bytes.load(Ordering::Relaxed);
    let is_completed = *job.status.lock() == "Completed";
    if !is_completed && downloaded < 128 * 1024 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Wait a moment for initial bytes to buffer before previewing".into(),
        ));
    }

    #[cfg(target_os = "windows")]
    {
        let ext_low = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let fname_low = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let safe_preview = matches!(
            ext_low.as_str(),
            "mp4" | "mkv" | "webm" | "mov" | "ts" | "m4v" | "avi"
                | "mp3" | "m4a" | "flac" | "wav" | "ogg" | "opus" | "aac"
                | "pdf" | "txt" | "md" | "csv" | "jpg" | "jpeg" | "png" | "gif" | "webp" | "part"
        ) || fname_low.ends_with(".v_part.tmp")
            || fname_low.ends_with(".raw_audio.tmp");
        if !safe_preview {
            return Err((
                StatusCode::FORBIDDEN,
                format!("Security guard: preview blocked for non-media/executable file (.{ext_low}). Use Open Folder instead."),
            ));
        }
        let is_doc = job.category == "Documents" || is_document_ext(&ext_low);

        if !is_doc {
            let sibling_ffplay = media_convert::find_ffmpeg()
                .and_then(|p| p.parent().map(|d| d.join("ffplay.exe")))
                .filter(|p| p.is_file());
            let player_candidates: [(&str, Option<PathBuf>); 5] = [
                ("VLC", Some(PathBuf::from(r"C:\Program Files\VideoLAN\VLC\vlc.exe"))),
                ("VLC", Some(PathBuf::from(r"C:\Program Files (x86)\VideoLAN\VLC\vlc.exe"))),
                ("PotPlayer", Some(PathBuf::from(r"C:\Program Files\DAUM\PotPlayer\PotPlayerMini64.exe"))),
                ("mpv", media_convert::find_tool("mpv.exe")),
                ("ffplay", sibling_ffplay.or_else(|| media_convert::find_tool("ffplay.exe"))),
            ];

            for (label, maybe_exe) in player_candidates {
                if let Some(exe) = maybe_exe.filter(|p| p.is_file()) {
                    let mut cmd = std::process::Command::new(&exe);
                    if label == "ffplay" {
                        cmd.args(["-autoexit", "-window_title", "HyperPull Live Preview"]);
                    }
                    if cmd.arg(&path).spawn().is_ok() {
                        return Ok(Json(json!({ "ok": true, "player": label, "path": path.to_string_lossy() })));
                    }
                }
            }
        }

        if open_with_windows_shell(&path) {
            return Ok(Json(json!({ "ok": true, "player": "Default Player", "path": path.to_string_lossy() })));
        }
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Windows could not launch a media player for this file. Install VLC or FFmpeg (ffplay) for live partial previews.".into(),
        ));
    }

    #[cfg(not(target_os = "windows"))]
    Ok(Json(json!({ "ok": true, "player": "OS", "path": path.to_string_lossy() })))
}

async fn verify_download_checksum(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<VerifyChecksumRequest>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Job not found".into()))?;

    let clean_exp = req.expected_checksum.trim().to_string();
    let (algo, _) =
        parse_expected_checksum(&clean_exp).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    {
        *job.expected_checksum.lock() = Some(clean_exp.clone());
    }

    let is_done = *job.status.lock() == "Completed";
    let dest = job.dest_path.lock().clone();

    if is_done && !dest.is_empty() {
        let p = strip_verbatim_prefix(&PathBuf::from(&dest));
        let exp_clone = clean_exp.clone();
        let (matched, algo_lbl, computed) =
            tokio::task::spawn_blocking(move || verify_file_checksum(&p, &exp_clone))
                .await
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
                .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;

        *job.checksum_status.lock() = if matched { "Verified".into() } else { "Mismatch".into() };
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        state.ui_notify.notify_waiters();
        return Ok(Json(json!({
            "verified": matched,
            "algo": algo_lbl,
            "computed": computed,
            "pending": false
        })));
    }

    *job.checksum_status.lock() = "Pending".into();
    if !job.incognito {
        let _ = state.db.upsert_job(&job.to_persisted());
    }
    state.ui_notify.notify_waiters();
    Ok(Json(json!({
        "verified": false,
        "algo": algo.as_str(),
        "pending": true
    })))
}

async fn update_download_tags(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateTagsRequest>,
) -> StatusCode {
    if let Some(job) = state.jobs.read().get(&id) {
        let clean = normalize_tags(&req.tags);
        *job.tags.lock() = clean;
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

async fn list_routing_rules(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<RoutingRule>>, (StatusCode, String)> {
    state
        .db
        .list_routing_rules()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_routing_rule(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SaveRoutingRuleRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let name = req.name.trim().to_string();
    let pattern = req.pattern.trim().to_string();
    if name.is_empty() || pattern.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Rule name and pattern are required".into()));
    }
    let match_field = match req.match_field.trim().to_ascii_lowercase().as_str() {
        "url" => "url",
        "host" => "host",
        _ => "filename",
    }
    .to_string();

    let rule = RoutingRule {
        id: req
            .id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| Uuid::new_v4().to_string()),
        name,
        match_field,
        pattern,
        save_dir: req.save_dir.unwrap_or_default().trim().to_string(),
        add_tags: normalize_tags(&req.add_tags.unwrap_or_default()),
        max_connections: req.max_connections.filter(|&v| v > 0).map(|v| v.clamp(1, 64)),
    };
    state
        .db
        .upsert_routing_rule(&rule)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

async fn delete_routing_rule(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let _ = state.db.delete_routing_rule(id.trim());
    StatusCode::NO_CONTENT
}


// ================= PHASE B: DPAPI ARCHIVE PASSWORDS, MANUAL EXTRACT, REMOTE ZIP & LINKGRABBER =================
fn load_decrypted_archive_passwords(db: &Database) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(secrets) = db.list_archive_password_secrets() {
        for s in secrets {
            if let Ok(cipher) = hex::decode(s.password_dpapi_hex.trim()) {
                if let Ok(plain) = dpapi_unprotect(&cipher) {
                    if let Ok(pw) = String::from_utf8(plain) {
                        out.push(pw);
                    }
                }
            }
        }
    }
    out
}

async fn list_archive_passwords(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<ArchivePasswordSummary>>, (StatusCode, String)> {
    state
        .db
        .list_archive_passwords()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_archive_password(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SaveArchivePasswordRequest>,
) -> Result<StatusCode, (StatusCode, String)> {
    let label = req.label.trim();
    if label.is_empty() || req.password.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Label and password are required".into()));
    }
    let enc = dpapi_protect(req.password.as_bytes())
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .upsert_archive_password(&id, label, &hex::encode(enc))
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(StatusCode::CREATED)
}

async fn delete_archive_password(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let _ = state.db.delete_archive_password(id.trim());
    StatusCode::NO_CONTENT
}

async fn manual_extract_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<ExtractOutcome>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Download job not found".into()))?;
    let dest = job.dest_path.lock().clone();
    if dest.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "File path not available".into()));
    }
    let path = strip_verbatim_prefix(&PathBuf::from(&dest));
    let pws = load_decrypted_archive_passwords(&state.db);
    let outcome = extract_archive_safe(&path, &pws, false)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    {
        *job.detail.lock() = format!(
            "Extracted to {} ({}{})",
            outcome.dest_dir,
            outcome.tool_used,
            if outcome.used_password { " + DPAPI PW" } else { "" }
        );
    }
    state.ui_notify.notify_waiters();
    Ok(Json(outcome))
}

async fn remote_zip_inspect(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RemoteZipInspectRequest>,
) -> Result<Json<RemoteZipManifest>, (StatusCode, String)> {
    let client = state.client_h1.read().clone();
    let settings = state.settings.read().clone();
    let mut hdrs = req.headers.unwrap_or_default();
    if let Ok(u) = Url::parse(req.url.trim()) {
        if let Some(host) = u.host_str() {
            inject_dpapi_basic_auth(&state.db, host, &mut hdrs);
        }
    }
    inspect_remote_zip(&client, &req.url, &hdrs, settings.allow_lan)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

async fn remote_zip_extract(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RemoteZipExtractRequest>,
) -> Result<Json<Vec<RemoteZipExtractResult>>, (StatusCode, String)> {
    if req.entries.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Select at least one entry inside the ZIP".into()));
    }
    let client = state.client_h1.read().clone();
    let settings = state.settings.read().clone();
    let mut hdrs = req.headers.unwrap_or_default();
    if let Ok(u) = Url::parse(req.url.trim()) {
        if let Some(host) = u.host_str() {
            inject_dpapi_basic_auth(&state.db, host, &mut hdrs);
        }
    }
    let archives_dir = PathBuf::from(&settings.download_dir).join("Archives");
    extract_remote_zip_entries(
        &client,
        &req.url,
        &hdrs,
        &req.archive_name,
        req.archive_size,
        &archives_dir,
        &req.entries,
        settings.allow_lan,
    )
    .await
    .map(Json)
    .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

async fn linkgrabber_expand(
    Json(req): Json<ExpandWildcardsRequest>,
) -> Json<serde_json::Value> {
    let (urls, truncated) = expand_wildcard_text(&req.raw_text, 500);
    Json(json!({
        "count": urls.len(),
        "truncated": truncated,
        "preview": urls.into_iter().take(20).collect::<Vec<_>>()
    }))
}

async fn linkgrabber_check(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LinkGrabberCheckRequest>,
) -> Result<Json<LinkGrabberCheckResponse>, (StatusCode, String)> {
    let client = state.client_h1.read().clone();
    let settings = state.settings.read().clone();
    preflight_check_urls(&client, &state.db, &req, settings.allow_lan)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}


// ================= PHASE C: METALINK, MULTI-MIRROR, LIVE HLS DVR STOP & PLAYLIST PROBE =================
async fn metalink_parse(
    State(state): State<Arc<AppState>>,
    Json(req): Json<MetalinkParseRequest>,
) -> Result<Json<MetalinkManifest>, (StatusCode, String)> {
    if let Some(xml) = req.xml.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return parse_metalink_xml(xml, req.url.as_deref().unwrap_or("local"))
            .map(Json)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()));
    }
    let raw_url = req
        .url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (StatusCode::BAD_REQUEST, "Provide a Metalink URL or XML content".into()))?;
    let client = state.client_h1.read().clone();
    let settings = state.settings.read().clone();
    let mut hdrs = HashMap::new();
    if let Ok(u) = Url::parse(raw_url) {
        if let Some(host) = u.host_str() {
            inject_dpapi_basic_auth(&state.db, host, &mut hdrs);
        }
    }
    fetch_and_parse_metalink(&client, raw_url, &hdrs, settings.allow_lan)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}

async fn update_download_mirrors(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<UpdateMirrorsRequest>,
) -> StatusCode {
    if let Some(job) = state.jobs.read().get(&id) {
        let clean: Vec<String> = req
            .mirrors
            .into_iter()
            .map(|m| m.trim().to_string())
            .filter(|m| m.starts_with("http://") || m.starts_with("https://"))
            .collect();
        *job.mirrors.lock() = clean;
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}


async fn set_download_priority(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SetPriorityRequest>,
) -> StatusCode {
    let clamped = req.priority.min(2);
    if let Some(job) = state.jobs.read().get(&id) {
        job.priority.store(clamped, Ordering::Relaxed);
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        dispatch_queue(&state);
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

async fn retry_all_failed(State(state): State<Arc<AppState>>) -> Json<Value> {
    let mut retried = 0usize;
    for job in state.jobs.read().values() {
        if !job.running.load(Ordering::Acquire) {
            let mut st = job.status.lock();
            if st.starts_with("Error") || *st == "Retry Scheduled" {
                job.pause_flag.store(false, Ordering::Release);
                job.cancel_flag.store(false, Ordering::Release);
                job.retry_count.store(0, Ordering::Relaxed);
                job.next_retry_at_ms.store(0, Ordering::Relaxed);
                *st = "Queued".into();
                *job.detail.lock() = "Re-queued by Retry Failed...".into();
                retried += 1;
            }
        }
    }
    if retried > 0 {
        dispatch_queue(&state);
        state.ui_notify.notify_waiters();
    }
    Json(json!({ "ok": true, "retried": retried }))
}

async fn stop_dvr_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    if let Some(job) = state.jobs.read().get(&id) {
        job.stop_dvr_flag.store(true, Ordering::Release);
        *job.detail.lock() = "Stopping LIVE DVR & saving MP4...".into();
        state.ui_notify.notify_waiters();
        return StatusCode::ACCEPTED;
    }
    StatusCode::NOT_FOUND
}

async fn probe_playlist(
    State(state): State<Arc<AppState>>,
    Json(req): Json<PlaylistProbeRequest>,
) -> Result<Json<PlaylistProbeResponse>, (StatusCode, String)> {
    let url = req.url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err((StatusCode::BAD_REQUEST, "Enter a valid http(s) playlist or channel URL".into()));
    }
    let settings = state.settings.read().clone();
    probe_playlist_via_extractor(url, &settings.proxy_url, &settings.ytdlp_cookies_browser)
        .await
        .map(Json)
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))
}


fn sync_lan_remote_server(state: &Arc<AppState>) {
    if let Some(prev_tx) = state.lan_stop_tx.lock().take() {
        let _ = prev_tx.send(true);
    }
    let s = state.settings.read().clone();
    if !s.lan_remote_enabled {
        state.lan_auth.revoke_all();
        return;
    }

    let port = s.lan_remote_port.clamp(1024, 65535);
    let (stop_tx, mut stop_rx) = watch::channel(false);
    *state.lan_stop_tx.lock() = Some(stop_tx);
    let st = state.clone();

    tokio::spawn(async move {
        let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
        let Ok(listener) = tokio::net::TcpListener::bind(bind_addr).await else {
            return;
        };

        let remote_api = Router::new()
            .route("/api/v1/downloads", get(list_downloads).post(create_download))
            .route("/api/v1/downloads/pause-all", post(pause_all))
            .route("/api/v1/downloads/resume-all", post(resume_all))
            .route("/api/v1/downloads/clear-finished", post(clear_finished))
            .route("/api/v1/downloads/{id}/pause", post(pause_download))
            .route("/api/v1/downloads/{id}/resume", post(resume_download))
            .route("/api/v1/downloads/{id}/refresh-url", post(refresh_download_url))
            .route("/api/v1/downloads/{id}/stop-dvr", post(stop_dvr_download))
            .route("/api/v1/downloads/{id}", delete(delete_download))
            .route("/api/v1/probe", post(probe_formats))
            .route("/api/v1/system/status", get(get_system_status))
            .layer(middleware::from_fn_with_state(st.clone(), lan_remote_auth_guard));

        let lan_app = Router::new()
            .route("/", get(serve_dashboard))
            .route("/favicon.ico", get(serve_favicon))
            .route("/icon-192.png", get(serve_icon_192))
            .route("/icon-512.png", get(serve_icon_512))
            .route("/manifest.webmanifest", get(serve_manifest))
            .route("/api/v1/remote/auth", post(lan_remote_login))
            .route("/api/v1/events", get(lan_sse_events))
            .merge(remote_api)
            .with_state(st.clone());

        let _ = axum::serve(listener, lan_app)
            .with_graceful_shutdown(async move {
                while !*stop_rx.borrow() {
                    if stop_rx.changed().await.is_err() {
                        break;
                    }
                }
            })
            .await;
    });
}

async fn lan_remote_auth_guard(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let provided = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let host_hdr = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
        let expected_http = format!("http://{host_hdr}");
        let expected_https = format!("https://{host_hdr}");
        let norm_orig = origin.trim().trim_end_matches('/').to_ascii_lowercase();
        if !host_hdr.is_empty() && norm_orig != expected_http.to_ascii_lowercase() && norm_orig != expected_https.to_ascii_lowercase() {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    if !state.lan_auth.verify_remote_token(provided) && !verify_token(provided, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let mut resp = next.run(req).await;
    apply_security_headers(resp.headers_mut());
    Ok(resp)
}

async fn lan_remote_login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LanAuthRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let expected_pin = state.settings.read().lan_remote_pin.clone();
    match state.lan_auth.authenticate_pin(&req.pin, &expected_pin) {
        Ok(tok) => Ok(Json(json!({ "ok": true, "token": tok }))),
        Err(msg) => Err((StatusCode::UNAUTHORIZED, msg.to_string())),
    }
}

async fn lan_sse_events(
    State(state): State<Arc<AppState>>,
    Query(q): Query<TokenQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    let provided = q.token.as_deref().unwrap_or("");
    if !state.lan_auth.verify_remote_token(provided) && !verify_token(provided, &state.token) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    let st = state.clone();
    let s = stream::unfold((st, String::new()), |(state, mut prev_payload)| async move {
        loop {
            let (payload, has_running) = {
                let guard = state.jobs.read();
                let mut list: Vec<JobSnapshot> = guard.values().map(|j| j.snapshot()).collect();
                list.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
                let active = guard.values().any(|j| j.running.load(Ordering::Relaxed));
                (serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()), active)
            };
            if payload != prev_payload {
                prev_payload = payload.clone();
                return Some((Ok(Event::default().data(payload)), (state, prev_payload)));
            }
            let wait_ms = if has_running { 350 } else { 4000 };
            tokio::select! {
                _ = state.ui_notify.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(wait_ms)) => {}
            }
        }
    });
    Ok(Sse::new(s).keep_alive(KeepAlive::default()))
}

async fn get_lan_remote_info(State(state): State<Arc<AppState>>) -> Json<Value> {
    let s = state.settings.read().clone();
    let ip = detect_lan_ipv4().unwrap_or_else(|| "127.0.0.1".into());
    let lan_url = format!("http://{ip}:{}/", s.lan_remote_port);
    let qr_svg = render_qr_svg(&lan_url);
    Json(json!({
        "enabled": s.lan_remote_enabled,
        "port": s.lan_remote_port,
        "pin": s.lan_remote_pin,
        "lan_ip": ip,
        "lan_url": lan_url,
        "qr_svg": qr_svg,
        "rpc_url": format!("http://127.0.0.1:{BIND_PORT}/jsonrpc")
    }))
}

async fn rotate_lan_pin(State(state): State<Arc<AppState>>) -> Json<Value> {
    let new_pin = generate_six_digit_pin();
    let mut s = state.settings.read().clone();
    s.lan_remote_pin = new_pin.clone();
    let _ = state.db.save_settings(&s);
    *state.settings.write() = s;
    state.lan_auth.revoke_all();
    Json(json!({ "ok": true, "pin": new_pin }))
}

async fn handle_jsonrpc(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    Json(payload): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    let expected_host = format!("127.0.0.1:{BIND_PORT}");
    let host_ok = headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(|h| h == expected_host)
        .unwrap_or(false);
    if !host_ok {
        return Err(StatusCode::FORBIDDEN);
    }
    if let Some(orig) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let norm = orig.trim().trim_end_matches('/').to_ascii_lowercase();
        let local_orig = format!("http://{expected_host}");
        if norm != local_orig && !state.allowed_ext_origins.read().contains(&norm) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let hdr_tok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));

    if let Some(batch) = payload.as_array() {
        let mut results = Vec::with_capacity(batch.len());
        for item in batch {
            results.push(dispatch_single_rpc(&state, hdr_tok, item).await);
        }
        return Ok(Json(Value::Array(results)));
    }
    Ok(Json(dispatch_single_rpc(&state, hdr_tok, &payload).await))
}

async fn dispatch_single_rpc(state: &Arc<AppState>, hdr_tok: Option<&str>, req: &Value) -> Value {
    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let raw_params = req
        .get("params")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let (param_tok, params) = rpc::extract_rpc_auth(&raw_params);
    if !rpc::check_rpc_token(hdr_tok, param_tok, &state.token) {
        return rpc::rpc_err(id, -32001, "Unauthorized: pass Bearer header or token:<session_token>");
    }

    match method {
        "aria2.getVersion" => rpc::rpc_ok(
            id,
            json!({
                "version": "9.0.0-hyperpull",
                "enabledFeatures": ["Async DNS", "BitTorrent", "HTTPS", "Metalink", "Turbo-TCP"]
            }),
        ),
        "system.listMethods" => rpc::rpc_ok(id, rpc::supported_rpc_methods()),
        "aria2.addUri" => {
            let uris: Vec<String> = params
                .first()
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let Some(primary) = uris.first().cloned() else {
                return rpc::rpc_err(id, -32602, "aria2.addUri requires a non-empty URI array");
            };
            let opts = params.get(1);
            let out_name = opts
                .and_then(|o| o.get("out"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let dir_opt = opts
                .and_then(|o| o.get("dir"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let checksum_opt = opts
                .and_then(|o| o.get("checksum"))
                .and_then(|v| v.as_str())
                .map(|s| s.replace('=', ":"));
            let split_opt = opts
                .and_then(|o| o.get("split"))
                .and_then(|v| v.as_str().and_then(|s| s.parse::<usize>().ok()).or_else(|| v.as_u64().map(|n| n as usize)));
            let extra_mirrors = if uris.len() > 1 { Some(uris[1..].to_vec()) } else { None };

            let dl_req = DownloadRequest {
                url: primary,
                filename: out_name,
                page_title: None,
                category: None,
                headers: None,
                max_connections: split_opt,
                incognito: Some(false),
                quality: Some("best".into()),
                format_id: None,
                output_format: None,
                audio_url: None,
                known_size: None,
                known_mime: None,
                sequential: Some(false),
                expected_checksum: checksum_opt,
                tags: Some(vec!["rpc".into()]),
                custom_save_dir: dir_opt,
                mirrors: extra_mirrors,
                torrent_select_files: None,
                force_duplicate: Some(true),
                priority: Some(1),
                queue_id: None,
            };
            match create_download(State(state.clone()), Json(dl_req)).await {
                Ok(Json(snap)) => rpc::rpc_ok(id, json!(snap.id)),
                Err((_, msg)) => rpc::rpc_err(id, -32000, &msg),
            }
        }
        "aria2.pause" => {
            let gid = params.first().and_then(|v| v.as_str()).unwrap_or("");
            let _ = pause_download(State(state.clone()), AxumPath(gid.to_string())).await;
            rpc::rpc_ok(id, json!(gid))
        }
        "aria2.pauseAll" => {
            let _ = pause_all(State(state.clone())).await;
            rpc::rpc_ok(id, json!("OK"))
        }
        "aria2.unpause" => {
            let gid = params.first().and_then(|v| v.as_str()).unwrap_or("");
            let _ = resume_download(State(state.clone()), AxumPath(gid.to_string()), Query(ResumeQuery { force: None })).await;
            rpc::rpc_ok(id, json!(gid))
        }
        "aria2.unpauseAll" => {
            let _ = resume_all(State(state.clone())).await;
            rpc::rpc_ok(id, json!("OK"))
        }
        "aria2.remove" => {
            let gid = params.first().and_then(|v| v.as_str()).unwrap_or("");
            let _ = delete_download(State(state.clone()), AxumPath(gid.to_string()), Query(DeleteQuery { delete_file: Some(false) })).await;
            rpc::rpc_ok(id, json!(gid))
        }
        "aria2.tellActive" => {
            let list: Vec<Value> = state
                .jobs
                .read()
                .values()
                .filter(|j| j.running.load(Ordering::Relaxed))
                .map(|j| rpc::job_to_aria2_status(j))
                .collect();
            rpc::rpc_ok(id, Value::Array(list))
        }
        "aria2.tellWaiting" => {
            let list: Vec<Value> = state
                .jobs
                .read()
                .values()
                .filter(|j| {
                    let st = j.status.lock();
                    *st == "Queued" || *st == "Scheduled" || *st == "Paused"
                })
                .map(|j| rpc::job_to_aria2_status(j))
                .collect();
            rpc::rpc_ok(id, Value::Array(list))
        }
        "aria2.tellStopped" => {
            let list: Vec<Value> = state
                .jobs
                .read()
                .values()
                .filter(|j| {
                    let st = j.status.lock();
                    *st == "Completed" || *st == "Cancelled" || st.starts_with("Error")
                })
                .map(|j| rpc::job_to_aria2_status(j))
                .collect();
            rpc::rpc_ok(id, Value::Array(list))
        }
        "aria2.getGlobalStat" => {
            let guard = state.jobs.read();
            let mut spd = 0u64;
            let mut act = 0usize;
            let mut wait = 0usize;
            let mut stop = 0usize;
            for j in guard.values() {
                spd += j.speed_bps.load(Ordering::Relaxed);
                let st = j.status.lock();
                if j.running.load(Ordering::Relaxed) {
                    act += 1;
                } else if *st == "Queued" || *st == "Scheduled" || *st == "Paused" {
                    wait += 1;
                } else {
                    stop += 1;
                }
            }
            rpc::rpc_ok(
                id,
                json!({
                    "downloadSpeed": spd.to_string(),
                    "uploadSpeed": "0",
                    "numActive": act.to_string(),
                    "numWaiting": wait.to_string(),
                    "numStopped": stop.to_string()
                }),
            )
        }
        _ => rpc::rpc_err(id, -32601, "Method not found"),
    }
}

async fn torrent_inspect(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TorrentInspectRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if let Some(b64) = req.torrent_base64.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let raw = base64_decode(b64).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let parsed: TorrentInspectResult =
            parse_torrent_bytes(&raw).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let data_dir = ProjectDirs::from("io", "HyperPull", "HyperPull")
            .map(|d| d.data_local_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
            .join("torrents");
        let _ = std::fs::create_dir_all(&data_dir);
        let saved_torrent = data_dir.join(format!("{}.torrent", parsed.info_hash));
        let _ = std::fs::write(&saved_torrent, &raw);
        let mut val = serde_json::to_value(&parsed).unwrap();
        val["saved_torrent_path"] = json!(saved_torrent.to_string_lossy().to_string());
        val["default_seed_ratio"] = json!(state.settings.read().torrent_seed_ratio);
        return Ok(Json(val));
    }

    if let Some(mag) = req.magnet_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = parse_magnet_uri(mag).map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let mut val = serde_json::to_value(&parsed).unwrap();
        val["default_seed_ratio"] = json!(state.settings.read().torrent_seed_ratio);
        return Ok(Json(val));
    }

    Err((
        StatusCode::BAD_REQUEST,
        "Provide a magnet:? URI or upload a .torrent file".into(),
    ))
}


fn now_ms_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn get_refresh_capture(State(state): State<Arc<AppState>>) -> Json<Value> {
    let now = now_ms_u64();
    let mut guard = state.refresh_capture.lock();
    if let Some(ref target) = *guard {
        if target.expires_at_ms > now {
            return Json(json!({
                "armed": true,
                "job_id": target.job_id,
                "host": target.host,
                "filename": target.filename,
                "expires_in_secs": (target.expires_at_ms - now) / 1000
            }));
        }
        *guard = None;
    }
    Json(json!({ "armed": false }))
}

async fn arm_refresh_capture(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ArmRefreshCaptureRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&req.job_id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Download job not found".into()))?;
    // Active/retrying jobs are allowed: extension refresh auto-pauses & resumes seamlessly.
    let target = RefreshCaptureTarget {
        job_id: job.id.clone(),
        host: job.host.clone(),
        filename: job.filename.lock().clone(),
        expires_at_ms: now_ms_u64() + 180_000,
    };
    *state.refresh_capture.lock() = Some(target.clone());
    Ok(Json(json!({
        "armed": true,
        "job_id": target.job_id,
        "host": target.host,
        "filename": target.filename,
        "expires_in_secs": 180
    })))
}

async fn clear_refresh_capture(State(state): State<Arc<AppState>>) -> StatusCode {
    *state.refresh_capture.lock() = None;
    StatusCode::NO_CONTENT
}

async fn get_analytics(
    State(state): State<Arc<AppState>>,
) -> Result<Json<TransferAnalytics>, (StatusCode, String)> {
    state
        .db
        .get_transfer_analytics()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn test_webhook(
    State(state): State<Arc<AppState>>,
    Json(req): Json<TestWebhookRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let url = req.webhook_url.trim();
    if url.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Enter a webhook URL first".into()));
    }
    let client = state.client_h1.read().clone();
    let allow_lan = state.settings.read().allow_lan;
    let ctx = HookContext {
        job_id: "test-webhook".into(),
        filename: "HyperPull_Test_Notification.mp4".into(),
        dest_path: r"Downloads\HyperPull\Video\HyperPull_Test_Notification.mp4".into(),
        dir: r"Downloads\HyperPull\Video".into(),
        category: "Video".into(),
        url: "https://hyperpull.local/test".into(),
        total_bytes: 104_857_600,
        peak_bps: 45_000_000,
        sha256: "e3b0c44298fc1c149afbf4c8996fb924".into(),
    };
    send_webhook_notification(&client, url, allow_lan, "webhook.test", &ctx)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Webhook test failed: {e}")))?;
    Ok(Json(json!({ "ok": true })))
}


// ================= PHASE I: SETTINGS BACKUP / RESTORE (.JSON) & ANALYTICS CSV EXPORT =================
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConfigBackupPayload {
    #[serde(default)]
    version: String,
    #[serde(default)]
    exported_at_unix: u64,
    settings: AppSettings,
    #[serde(default)]
    host_rules: Vec<HostRule>,
    #[serde(default)]
    routing_rules: Vec<RoutingRule>,
    #[serde(default)]
    rss_feeds: Vec<RssFeedRule>,
    #[serde(default)]
    queues: Vec<DownloadQueue>,
}

async fn export_config_backup(
    State(state): State<Arc<AppState>>,
) -> Result<Json<ConfigBackupPayload>, (StatusCode, String)> {
    let mut safe_settings = state.settings.read().clone();
    // Never export machine-bound PIN or DPAPI secrets into portable JSON backups
    safe_settings.lan_remote_pin.clear();
    let host_rules = state
        .db
        .list_host_rules()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let routing_rules = state
        .db
        .list_routing_rules()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let rss_feeds = state
        .db
        .list_rss_feeds()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let queues = state
        .db
        .list_queues()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let exported_at_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    Ok(Json(ConfigBackupPayload {
        version: "10.0.0".into(),
        exported_at_unix,
        settings: safe_settings,
        host_rules,
        routing_rules,
        rss_feeds,
        queues,
    }))
}

async fn restore_config_backup(
    State(state): State<Arc<AppState>>,
    Json(mut payload): Json<ConfigBackupPayload>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let existing_pin = state.settings.read().lan_remote_pin.clone();
    if payload.settings.lan_remote_pin.trim().len() < 4 {
        payload.settings.lan_remote_pin = if existing_pin.trim().len() >= 4 {
            existing_pin
        } else {
            generate_six_digit_pin()
        };
    }

    // Apply settings through the exact same hardened validator & client rebuilder
    let _ = update_settings(State(state.clone()), Json(payload.settings)).await?;

    let mut host_restored = 0usize;
    for mut hr in payload.host_rules {
        if let Ok(domain) = validate_domain_pattern(&hr.domain) {
            hr.domain = domain;
            hr.max_connections = hr.max_connections.clamp(1, 64);
            hr.protocol = validate_protocol_mode(&hr.protocol);
            hr.connect_delay_ms = hr.connect_delay_ms.min(10_000);
            hr.proxy_url = validate_proxy_url(&hr.proxy_url).unwrap_or_default();
            hr.custom_headers = sanitize_headers(&hr.custom_headers);
            if state.db.upsert_host_rule(&hr).is_ok() {
                host_restored += 1;
            }
        }
    }

    let mut routing_restored = 0usize;
    for mut rr in payload.routing_rules {
        rr.name = rr.name.trim().to_string();
        rr.pattern = rr.pattern.trim().to_string();
        if rr.name.is_empty() || rr.pattern.is_empty() {
            continue;
        }
        if rr.id.trim().is_empty() {
            rr.id = Uuid::new_v4().to_string();
        }
        rr.match_field = match rr.match_field.trim().to_ascii_lowercase().as_str() {
            "url" => "url",
            "host" => "host",
            _ => "filename",
        }
        .to_string();
        rr.save_dir = rr.save_dir.trim().to_string();
        rr.add_tags = normalize_tags(&rr.add_tags);
        rr.max_connections = rr.max_connections.filter(|&v| v > 0).map(|v| v.clamp(1, 64));
        if state.db.upsert_routing_rule(&rr).is_ok() {
            routing_restored += 1;
        }
    }

    let mut rss_restored = 0usize;
    for mut rf in payload.rss_feeds {
        rf.name = rf.name.trim().to_string();
        rf.url = rf.url.trim().to_string();
        if rf.name.is_empty() || !(rf.url.starts_with("http://") || rf.url.starts_with("https://")) {
            continue;
        }
        if rf.id.trim().is_empty() {
            rf.id = Uuid::new_v4().to_string();
        }
        rf.auto_tags = normalize_tags(&rf.auto_tags);
        rf.poll_interval_mins = rf.poll_interval_mins.clamp(5, 1440);
        if state.db.upsert_rss_feed(&rf).is_ok() {
            rss_restored += 1;
        }
    }

    for mut q in payload.queues {
        q.id = sanitize_queue_id(&q.id);
        q.name = q.name.trim().to_string();
        if q.name.is_empty() { q.name = q.id.clone(); }
        q.max_concurrent = q.max_concurrent.clamp(1, 16);
        q.schedule_days = normalize_schedule_days(&q.schedule_days);
        let _ = state.db.upsert_queue(&q);
    }
    state.proxy_clients.write().clear();
    activity_log().record(
        "OK",
        "SYSTEM",
        format!("Restored JSON backup ({host_restored} host rules, {routing_restored} routing rules, {rss_restored} RSS feeds)"),
    );
    Ok(Json(json!({
        "ok": true,
        "host_rules_restored": host_restored,
        "routing_rules_restored": routing_restored,
        "rss_feeds_restored": rss_restored
    })))
}

async fn export_analytics_csv(
    State(state): State<Arc<AppState>>,
) -> Result<Response, (StatusCode, String)> {
    let rows = state
        .db
        .list_transfer_history(5000)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut csv = String::from("id,completed_at_unix,host,category,bytes,megabytes,peak_mbps,duration_secs\r\n");
    for r in rows {
        let mb = r.bytes as f64 / 1_048_576.0;
        let peak_mbps = r.peak_bps as f64 / 1_048_576.0;
        csv.push_str(&format!(
            "{},{},{},{},{},{:.2},{:.2},{:.2}\r\n",
            escape_csv_field(&r.id),
            r.completed_at,
            escape_csv_field(&r.host),
            escape_csv_field(&r.category),
            r.bytes,
            mb,
            peak_mbps,
            r.duration_secs
        ));
    }

    let mut resp = Response::new(axum::body::Body::from(csv));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"hyperpull_transfer_analytics.csv\""),
    );
    Ok(resp)
}


// ================= PHASE K: RSS / ATOM AUTO-DOWNLOADER & LIVE ACTIVITY LOG =================
async fn poll_single_rss_feed(state: &Arc<AppState>, feed: &RssFeedRule) -> Result<(usize, usize), String> {
    let host = Url::parse(feed.url.trim())
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let (client, _c2, _px) = clients_for_host(state, &host);
    let mut hdrs = HashMap::new();
    if !host.is_empty() {
        inject_host_custom_headers(&state.db, &host, &mut hdrs);
        inject_dpapi_basic_auth(&state.db, &host, &mut hdrs);
        inject_dpapi_site_cookies(&state.db, &host, &mut hdrs);
    }
    let allow_lan = state.settings.read().allow_lan;

    let parsed = match fetch_and_parse_feed(&client, &feed.url, &hdrs, allow_lan).await {
        Ok(p) => p,
        Err(e) => {
            let msg = e.to_string();
            let _ = state.db.update_rss_feed_status(&feed.id, &msg, 0);
            activity_log().record("ERR", "RSS", format!("Feed '{}' failed: {msg}", feed.name));
            return Err(msg);
        }
    };

    let matched = filter_feed_items(parsed.items, &feed.include_pattern, &feed.exclude_pattern);
    let matched_count = matched.len();
    let mut queued_now = 0usize;

    for item in matched {
        if state.db.is_rss_item_seen(&feed.id, &item.guid) {
            continue;
        }
        let mut tags = feed.auto_tags.clone();
        if !tags.iter().any(|t| t == "rss") {
            tags.push("rss".into());
        }
        let dl_req = DownloadRequest {
            url: item.download_url.clone(),
            filename: None,
            page_title: Some(item.title.clone()),
            category: None,
            headers: None,
            max_connections: None,
            incognito: Some(false),
            quality: Some("best".into()),
            format_id: None,
            output_format: None,
            audio_url: None,
            known_size: if item.size_bytes > 0 { Some(item.size_bytes) } else { None },
            known_mime: None,
            sequential: Some(false),
            expected_checksum: None,
            tags: Some(tags),
            custom_save_dir: if feed.save_dir.trim().is_empty() { None } else { Some(feed.save_dir.clone()) },
            mirrors: None,
            torrent_select_files: None,
            force_duplicate: Some(false),
            priority: Some(1),
            queue_id: None,
        };
        let _ = state.db.mark_rss_item_seen(&feed.id, &item.guid);
        if create_download(State(state.clone()), Json(dl_req)).await.is_ok() {
            queued_now += 1;
        }
    }

    let _ = state.db.update_rss_feed_status(&feed.id, "", queued_now as u64);
    if queued_now > 0 {
        activity_log().record(
            "OK",
            "RSS",
            format!("Feed '{}' queued {queued_now} new item(s) ({matched_count} matched)", feed.name),
        );
    } else {
        activity_log().record(
            "INFO",
            "RSS",
            format!("Polled '{}' — 0 new items ({matched_count} matched)", feed.name),
        );
    }
    Ok((matched_count, queued_now))
}

async fn list_rss_feeds(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<RssFeedRule>>, (StatusCode, String)> {
    state
        .db
        .list_rss_feeds()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_rss_feed(
    State(state): State<Arc<AppState>>,
    Json(mut feed): Json<RssFeedRule>,
) -> Result<Json<RssFeedRule>, (StatusCode, String)> {
    feed.name = feed.name.trim().to_string();
    feed.url = feed.url.trim().to_string();
    if feed.name.is_empty() || !(feed.url.starts_with("http://") || feed.url.starts_with("https://")) {
        return Err((StatusCode::BAD_REQUEST, "Feed name and valid http(s) URL are required".into()));
    }
    if feed.id.trim().is_empty() {
        feed.id = Uuid::new_v4().to_string();
    }
    feed.include_pattern = feed.include_pattern.trim().to_string();
    feed.exclude_pattern = feed.exclude_pattern.trim().to_string();
    feed.save_dir = feed.save_dir.trim().to_string();
    feed.auto_tags = normalize_tags(&feed.auto_tags);
    feed.poll_interval_mins = feed.poll_interval_mins.clamp(5, 1440);
    state
        .db
        .upsert_rss_feed(&feed)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    activity_log().record("INFO", "RSS", format!("Saved RSS/Atom feed '{}'", feed.name));
    Ok(Json(feed))
}

async fn delete_rss_feed(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> StatusCode {
    let _ = state.db.delete_rss_feed(id.trim());
    StatusCode::NO_CONTENT
}

async fn poll_rss_feed_now(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let feeds = state
        .db
        .list_rss_feeds()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let feed = feeds
        .into_iter()
        .find(|f| f.id == id.trim())
        .ok_or_else(|| (StatusCode::NOT_FOUND, "RSS feed not found".into()))?;
    let (matched, queued) = poll_single_rss_feed(&state, &feed)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "ok": true, "matched": matched, "queued": queued })))
}

async fn preview_rss_feed(
    State(state): State<Arc<AppState>>,
    Json(req): Json<RssPreviewRequest>,
) -> Result<Json<ParsedFeed>, (StatusCode, String)> {
    let raw = req.url.trim();
    if !(raw.starts_with("http://") || raw.starts_with("https://")) {
        return Err((StatusCode::BAD_REQUEST, "Enter a valid http(s) RSS or Atom URL".into()));
    }
    let host = Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let (client, _c2, _px) = clients_for_host(&state, &host);
    let mut hdrs = HashMap::new();
    if !host.is_empty() {
        inject_host_custom_headers(&state.db, &host, &mut hdrs);
        inject_dpapi_basic_auth(&state.db, &host, &mut hdrs);
        inject_dpapi_site_cookies(&state.db, &host, &mut hdrs);
    }
    let allow_lan = state.settings.read().allow_lan;
    let mut parsed = fetch_and_parse_feed(&client, raw, &hdrs, allow_lan)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    parsed.items = filter_feed_items(
        parsed.items,
        req.include_pattern.as_deref().unwrap_or(""),
        req.exclude_pattern.as_deref().unwrap_or(""),
    );
    Ok(Json(parsed))
}

async fn get_activity_logs(Query(q): Query<LogsQuery>) -> Json<Vec<ActivityEvent>> {
    Json(activity_log().list(q.level.as_deref(), q.limit.unwrap_or(200)))
}

async fn clear_activity_logs() -> StatusCode {
    activity_log().clear();
    StatusCode::NO_CONTENT
}

async fn export_activity_logs() -> Response {
    let txt = activity_log().export_text();
    let mut resp = Response::new(axum::body::Body::from(txt));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"hyperpull_activity_log.txt\""),
    );
    resp
}


// ================= PHASE L: FULL-PAGE QUEUE SCHEDULER STUDIO API =================
fn sorted_scheduler_snapshots(state: &Arc<AppState>) -> Vec<JobSnapshot> {
    let mut items: Vec<JobSnapshot> = state
        .jobs
        .read()
        .values()
        .filter(|j| {
            let st = j.status.lock();
            *st != "Completed" && *st != "Cancelled"
        })
        .map(|j| j.snapshot())
        .collect();
    items.sort_by(|a, b| {
        let rank = |s: &str| -> u8 {
            match s {
                "Downloading" | "Probing" | "Extracting" | "Muxing" | "Compressing MP4" | "Verifying" | "Recording LIVE" => 0,
                "Scheduled" | "Queued" | "Retry Scheduled" => 1,
                _ => 2,
            }
        };
        let ao = if a.queue_order > 0 { a.queue_order } else { i64::MAX };
        let bo = if b.queue_order > 0 { b.queue_order } else { i64::MAX };
        rank(&a.status)
            .cmp(&rank(&b.status))
            .then_with(|| ao.cmp(&bo))
            .then_with(|| b.priority.cmp(&a.priority))
            .then_with(|| a.created_at.cmp(&b.created_at))
    });
    items
}

async fn get_scheduler_state(State(state): State<Arc<AppState>>) -> Json<Value> {
    let s = state.settings.read().clone();
    let in_window = is_within_schedule_days_and_window(
        &s.schedule_days,
        &s.schedule_start,
        &s.schedule_stop,
    );
    let force_running = state.scheduler_force_running.load(Ordering::Relaxed);
    let queue_items = sorted_scheduler_snapshots(&state);
    let queues = state.db.list_queues().unwrap_or_default();
    Json(json!({
        "queues": queues,
        "schedule_enabled": s.schedule_enabled,
        "schedule_start": s.schedule_start,
        "schedule_stop": s.schedule_stop,
        "schedule_days": normalize_schedule_days(&s.schedule_days),
        "max_concurrent_downloads": s.max_concurrent_downloads,
        "on_queue_complete": s.on_queue_complete,
        "in_window_now": in_window,
        "force_running": force_running,
        "queue_items": queue_items
    }))
}

async fn update_scheduler_config(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SchedulerConfigRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let mut s = state.settings.read().clone();
    s.schedule_enabled = req.schedule_enabled;
    s.schedule_start = req.schedule_start.trim().to_string();
    s.schedule_stop = req.schedule_stop.trim().to_string();
    s.schedule_days = normalize_schedule_days(&req.schedule_days);
    s.max_concurrent_downloads = req.max_concurrent_downloads.clamp(1, 16);
    s.on_queue_complete = match req.on_queue_complete.trim().to_ascii_lowercase().as_str() {
        "sleep" => "sleep".into(),
        "shutdown" => "shutdown".into(),
        _ => "none".into(),
    };
    state
        .db
        .save_settings(&s)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    *state.settings.write() = s.clone();
    if !s.schedule_enabled {
        state.scheduler_force_running.store(false, Ordering::Release);
    }
    sync_main_queue_from_settings(&state);
    activity_log().record(
        "INFO",
        "SCHEDULER",
        format!(
            "Updated schedule: enabled={} ({}–{} on {}, max {} concurrent)",
            s.schedule_enabled, s.schedule_start, s.schedule_stop, s.schedule_days, s.max_concurrent_downloads
        ),
    );
    scheduler_tick(&state);
    state.ui_notify.notify_waiters();
    Ok(Json(json!({ "ok": true })))
}

async fn scheduler_start_now(State(state): State<Arc<AppState>>) -> Json<Value> {
    state.scheduler_force_running.store(true, Ordering::Release);
    let mut promoted = 0usize;
    for job in state.jobs.read().values() {
        if !job.running.load(Ordering::Acquire) {
            let mut st = job.status.lock();
            if *st == "Scheduled" || *st == "Paused" || *st == "Retry Scheduled" {
                job.pause_flag.store(false, Ordering::Release);
                job.cancel_flag.store(false, Ordering::Release);
                *st = "Queued".into();
                *job.detail.lock() = "Started from Queue Scheduler".into();
                promoted += 1;
            }
        }
    }
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    activity_log().record("OK", "SCHEDULER", format!("Manual Queue Start triggered ({promoted} job(s) queued)"));
    Json(json!({ "ok": true, "promoted": promoted }))
}

async fn scheduler_stop_now(State(state): State<Arc<AppState>>) -> Json<Value> {
    state.scheduler_force_running.store(false, Ordering::Release);
    let mut stopped = 0usize;
    for job in state.jobs.read().values() {
        if job.running.load(Ordering::Acquire) {
            job.pause_flag.store(true, Ordering::Release);
            *job.detail.lock() = "Stopped by Queue Scheduler".into();
            stopped += 1;
        } else {
            let mut st = job.status.lock();
            if *st == "Queued" || *st == "Retry Scheduled" {
                *st = "Scheduled".into();
                *job.detail.lock() = "Held in Queue Scheduler".into();
                stopped += 1;
            }
        }
    }
    state.ui_notify.notify_waiters();
    activity_log().record("INFO", "SCHEDULER", format!("Queue stopped manually ({stopped} job(s) held/paused)"));
    Json(json!({ "ok": true, "stopped": stopped }))
}

async fn scheduler_reorder_queue(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SchedulerReorderRequest>,
) -> StatusCode {
    let guard = state.jobs.read();
    for (idx, id) in req.ordered_ids.iter().enumerate() {
        if let Some(job) = guard.get(id) {
            job.queue_order.store((idx as i64) + 1, Ordering::Relaxed);
            if !job.incognito {
                let _ = state.db.upsert_job(&job.to_persisted());
            }
        }
    }
    drop(guard);
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    StatusCode::NO_CONTENT
}

async fn scheduler_add_item(
    State(state): State<Arc<AppState>>,
    Json(req): Json<SchedulerAddItemRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let max_order = state
        .jobs
        .read()
        .values()
        .map(|j| j.queue_order.load(Ordering::Relaxed))
        .max()
        .unwrap_or(0);
    let dl_req = DownloadRequest {
        url: req.url,
        filename: req.filename,
        page_title: None,
        category: None,
        headers: None,
        max_connections: req.max_connections,
        incognito: Some(false),
        quality: Some("best".into()),
        format_id: None,
        output_format: None,
        audio_url: None,
        known_size: None,
        known_mime: None,
        sequential: Some(false),
        expected_checksum: None,
        tags: Some(vec!["scheduled".into()]),
        custom_save_dir: None,
        mirrors: None,
        torrent_select_files: None,
        force_duplicate: Some(false),
        priority: req.priority.or(Some(1)),
        queue_id: req.queue_id.clone(),
    };
    let Json(snap) = create_download(State(state.clone()), Json(dl_req)).await?;
    if let Some(job) = state.jobs.read().get(&snap.id) {
        job.queue_order.store(max_order + 1, Ordering::Relaxed);
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        return Ok(Json(job.snapshot()));
    }
    Ok(Json(snap))
}

async fn scheduler_toggle_item(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SchedulerToggleItemRequest>,
) -> StatusCode {
    let job_opt = state.jobs.read().get(&id).cloned();
    let Some(job) = job_opt else {
        return StatusCode::NOT_FOUND;
    };
    if req.scheduled {
        if job.running.load(Ordering::Acquire) {
            job.pause_flag.store(true, Ordering::Release);
        }
        *job.status.lock() = "Scheduled".into();
        *job.detail.lock() = "Scheduled in Queue Manager".into();
    } else if !job.running.load(Ordering::Acquire) {
        job.pause_flag.store(false, Ordering::Release);
        *job.status.lock() = "Paused".into();
        *job.detail.lock() = "Removed from active schedule window (Paused)".into();
    }
    if !job.incognito {
        let _ = state.db.upsert_job(&job.to_persisted());
    }
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    StatusCode::NO_CONTENT
}


async fn import_curl_download(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ImportCurlRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let parsed = parse_curl_command(&req.command)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid cURL command: {e}")))?;
    let dl_req = DownloadRequest {
        url: parsed.url,
        filename: parsed.output_filename,
        page_title: None,
        category: None,
        headers: if parsed.headers.is_empty() { None } else { Some(parsed.headers) },
        max_connections: req.max_connections,
        incognito: req.incognito,
        quality: Some("best".into()),
        format_id: None,
        output_format: None,
        audio_url: None,
        known_size: None,
        known_mime: None,
        sequential: req.sequential,
        expected_checksum: None,
        tags: Some(vec!["curl".into()]),
        custom_save_dir: None,
        mirrors: None,
        torrent_select_files: None,
        force_duplicate: Some(false),
        priority: req.priority.or(Some(1)),
        queue_id: None,
    };
    activity_log().record("INFO", "CURL", "Imported download request from cURL command");
    create_download(State(state), Json(dl_req)).await
}


// ================= PHASE N: COOKIE VAULT, IDM .EF2 IMPORTER, RENAME & STORAGE STUDIO =================
async fn list_cookies(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SiteCookieSummary>>, (StatusCode, String)> {
    state
        .db
        .list_site_cookies()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn import_cookies_txt(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ImportCookiesRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let parsed = parse_netscape_cookies_txt(&req.cookies_txt, now_unix);
    if parsed.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "No valid non-expired Netscape cookies.txt entries found".into(),
        ));
    }

    let mut domains_saved = 0usize;
    let mut cookies_saved = 0usize;
    for (dom, (cnt, cookie_str)) in parsed {
        let Ok(valid_dom) = validate_domain_pattern(&dom) else {
            continue;
        };
        let cipher = dpapi_protect(cookie_str.as_bytes())
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("DPAPI encrypt failed: {e}")))?;
        let hex_str = hex::encode(cipher);
        state
            .db
            .upsert_site_cookie(&valid_dom, cnt, &hex_str)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        domains_saved += 1;
        cookies_saved += cnt;
    }

    activity_log().record(
        "OK",
        "VAULT",
        format!("Imported {cookies_saved} cookie(s) across {domains_saved} domain(s) into DPAPI Cookie Vault"),
    );
    Ok(Json(json!({
        "ok": true,
        "domains_saved": domains_saved,
        "cookies_saved": cookies_saved
    })))
}

async fn delete_cookie_domain(
    State(state): State<Arc<AppState>>,
    AxumPath(domain): AxumPath<String>,
) -> StatusCode {
    let _ = state.db.delete_site_cookie(&domain.trim().to_ascii_lowercase());
    StatusCode::NO_CONTENT
}

async fn import_ef2_batch(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ImportEf2Request>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let entries = parse_idm_ef2(&req.content);
    if entries.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "No valid IDM .ef2 download blocks (< ... >) found".into(),
        ));
    }

    let mut queued = 0usize;
    for entry in entries {
        let dl_req = DownloadRequest {
            url: entry.url,
            filename: None,
            page_title: entry.description,
            category: None,
            headers: if entry.headers.is_empty() { None } else { Some(entry.headers) },
            max_connections: req.max_connections,
            incognito: Some(false),
            quality: Some("best".into()),
            format_id: None,
            output_format: None,
            audio_url: None,
            known_size: None,
            known_mime: None,
            sequential: Some(false),
            expected_checksum: None,
            tags: Some(vec!["idm-ef2".into()]),
            custom_save_dir: None,
            mirrors: None,
            torrent_select_files: None,
            force_duplicate: Some(false),
            priority: req.priority.or(Some(1)),
            queue_id: None,
        };
        if create_download(State(state.clone()), Json(dl_req)).await.is_ok() {
            queued += 1;
        }
    }

    activity_log().record("OK", "IMPORT", format!("Imported {queued} download(s) from IDM .ef2 batch"));
    Ok(Json(json!({ "ok": true, "queued": queued })))
}

async fn rename_download(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<RenameDownloadRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Download job not found".into()))?;
    if job.running.load(Ordering::Acquire) {
        return Err((
            StatusCode::CONFLICT,
            "Pause the download first before renaming the file".into(),
        ));
    }

    let desired = req.filename.trim();
    if desired.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Enter a valid new filename".into()));
    }

    let old_dest_str = job.dest_path.lock().clone();
    if !old_dest_str.is_empty() {
        let old_path = strip_verbatim_prefix(&PathBuf::from(&old_dest_str));
        if let Some(parent) = old_path.parent() {
            let safe_target = safe_destination_path(parent, desired, true)
                .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid filename: {e}")))?;
            let clean_target = strip_verbatim_prefix(&safe_target);
            if old_path.exists() && old_path != clean_target {
                std::fs::rename(&old_path, &clean_target)
                    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Disk rename failed: {e}")))?;
            }
            let new_leaf = clean_target
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(desired)
                .to_string();
            *job.dest_path.lock() = clean_target.to_string_lossy().to_string();
            *job.filename.lock() = new_leaf.clone();
            activity_log().record("INFO", "STORAGE", format!("Renamed download to '{new_leaf}'"));
        }
    } else {
        let cleaned = desired
            .chars()
            .map(|c| match c {
                '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' | '\0'..='\x1f' => '_',
                _ => c,
            })
            .collect::<String>();
        *job.filename.lock() = cleaned;
    }

    if !job.incognito {
        let _ = state.db.upsert_job(&job.to_persisted());
    }
    state.ui_notify.notify_waiters();
    Ok(Json(job.snapshot()))
}

fn collect_active_dest_paths(state: &Arc<AppState>) -> Vec<String> {
    state
        .jobs
        .read()
        .values()
        .filter(|j| {
            let st = j.status.lock();
            *st != "Completed" && *st != "Cancelled"
        })
        .map(|j| j.dest_path.lock().clone())
        .filter(|s| !s.trim().is_empty())
        .collect()
}

async fn get_storage_overview(
    State(state): State<Arc<AppState>>,
) -> Result<Json<StorageOverviewReport>, (StatusCode, String)> {
    let dl_dir = PathBuf::from(&state.settings.read().download_dir);
    let active_paths = collect_active_dest_paths(&state);
    let report = tokio::task::spawn_blocking(move || scan_storage_overview(&dl_dir, &active_paths))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(report))
}

async fn clean_storage_orphans(
    State(state): State<Arc<AppState>>,
) -> Result<Json<CleanOrphansResult>, (StatusCode, String)> {
    let dl_dir = PathBuf::from(&state.settings.read().download_dir);
    let active_paths = collect_active_dest_paths(&state);
    let res = tokio::task::spawn_blocking(move || clean_orphan_artifacts(&dl_dir, &active_paths))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    activity_log().record(
        "OK",
        "STORAGE",
        format!(
            "Cleaned {} orphan temp artifact(s), reclaimed {:.2} MB",
            res.removed_count,
            res.reclaimed_bytes as f64 / 1_048_576.0
        ),
    );
    Ok(Json(res))
}

async fn delete_storage_duplicate_file(
    State(state): State<Arc<AppState>>,
    Json(req): Json<StorageDeleteFileRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let dl_dir = PathBuf::from(&state.settings.read().download_dir);
    let target = PathBuf::from(req.path.trim());
    let reclaimed = tokio::task::spawn_blocking(move || delete_file_inside_download_dir(&dl_dir, &target))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    activity_log().record(
        "INFO",
        "STORAGE",
        format!("Removed duplicate file (reclaimed {:.2} MB)", reclaimed as f64 / 1_048_576.0),
    );
    Ok(Json(json!({ "ok": true, "reclaimed_bytes": reclaimed })))
}


// ================= PHASE O: BANDWIDTH BENCHMARK, BATCH CHECKSUM MANIFEST, EF2 EXPORT & RETENTION =================
fn prune_completed_history(state: &Arc<AppState>) {
    let days = state.settings.read().auto_prune_completed_days;
    if days == 0 {
        return;
    }
    if let Ok(pruned_ids) = state.db.prune_old_completed_jobs(days) {
        if !pruned_ids.is_empty() {
            let mut jobs = state.jobs.write();
            for id in &pruned_ids {
                jobs.remove(id);
            }
            drop(jobs);
            activity_log().record(
                "INFO",
                "RETENTION",
                format!("Auto-pruned {} completed history row(s) older than {days} day(s)", pruned_ids.len()),
            );
            state.ui_notify.notify_waiters();
        }
    }
}

async fn run_system_benchmark(
    State(state): State<Arc<AppState>>,
    Json(req): Json<BenchmarkRequest>,
) -> Result<Json<BenchmarkReport>, (StatusCode, String)> {
    let raw_url = req.url.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let host = raw_url
        .and_then(|u| Url::parse(u).ok())
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "speed.cloudflare.com".into());
    let (client_h1, _c2, _px) = clients_for_host(&state, &host);
    let mut hdrs = HashMap::new();
    inject_host_custom_headers(&state.db, &host, &mut hdrs);
    inject_dpapi_basic_auth(&state.db, &host, &mut hdrs);
    inject_dpapi_site_cookies(&state.db, &host, &mut hdrs);
    let allow_lan = state.settings.read().allow_lan;
    let lanes = req
        .lanes
        .unwrap_or_else(|| state.settings.read().default_connections.clamp(8, 32));

    let report = run_bandwidth_benchmark(&client_h1, raw_url, &hdrs, lanes, allow_lan)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Benchmark failed: {e}")))?;

    activity_log().record(
        "OK",
        "BENCHMARK",
        format!(
            "Speed benchmark: 1-lane {:.2} MB/s -> {}-lane {:.2} MB/s ({:.1}x, recommended {} lanes)",
            report.single_lane_mbps, report.lanes_tested, report.multi_lane_mbps, report.speedup_factor, report.recommended_lanes
        ),
    );
    Ok(Json(report))
}

async fn export_downloads_ef2(State(state): State<Arc<AppState>>) -> Response {
    let rows: Vec<(String, HashMap<String, String>, Option<String>)> = {
        let guard = state.jobs.read();
        let mut jobs: Vec<Arc<DownloadJob>> = guard.values().cloned().collect();
        jobs.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        jobs.into_iter()
            .filter(|j| !j.incognito)
            .map(|j| {
                let u = j.url.lock().clone();
                let h = j.headers.lock().clone();
                let nm = j.filename.lock().clone();
                (u, h, if nm.is_empty() { None } else { Some(nm) })
            })
            .collect()
    };
    let ef2 = format_idm_ef2(&rows);
    let mut resp = Response::new(axum::body::Body::from(ef2));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    resp.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"hyperpull_queue.ef2\""),
    );
    resp
}

async fn verify_checksum_manifest(
    State(state): State<Arc<AppState>>,
    Json(req): Json<VerifyManifestRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let entries = parse_checksum_manifest(&req.manifest);
    if entries.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "No valid MD5/SHA-1/SHA-256/SHA-512 manifest lines found (expected '<hash>  <filename>')".into(),
        ));
    }

    let dl_root = strip_verbatim_prefix(&PathBuf::from(&state.settings.read().download_dir));
    let jobs_snapshot: Vec<Arc<DownloadJob>> = state.jobs.read().values().cloned().collect();

    let mut verified_count = 0usize;
    let mut mismatch_count = 0usize;
    let mut not_found_count = 0usize;
    let mut results = Vec::new();

    for entry in entries {
        let target_low = entry.filename.to_ascii_lowercase();
        let matched_job = jobs_snapshot.iter().find(|j| {
            let fn_low = j.filename.lock().to_ascii_lowercase();
            let dp = j.dest_path.lock().clone();
            let leaf_low = PathBuf::from(&dp)
                .file_name()
                .and_then(|n| n.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            fn_low == target_low || leaf_low == target_low
        });

        let file_path_opt: Option<PathBuf> = matched_job
            .map(|j| strip_verbatim_prefix(&PathBuf::from(j.dest_path.lock().clone())))
            .filter(|p| p.is_file())
            .or_else(|| {
                for sub in ["", "Video", "Audio", "Documents", "Archives", "Software", "Images", "3D_Models"] {
                    let cand = if sub.is_empty() {
                        dl_root.join(&entry.filename)
                    } else {
                        dl_root.join(sub).join(&entry.filename)
                    };
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
                None
            });

        let Some(file_path) = file_path_opt else {
            not_found_count += 1;
            results.push(json!({
                "filename": entry.filename,
                "status": "Not Found",
                "expected": entry.checksum
            }));
            continue;
        };

        let p_clone = file_path.clone();
        let exp_clone = entry.checksum.clone();
        let verify_res = tokio::task::spawn_blocking(move || verify_file_checksum(&p_clone, &exp_clone))
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        match verify_res {
            Ok((matched, algo, actual_hex)) => {
                if matched {
                    verified_count += 1;
                } else {
                    mismatch_count += 1;
                }
                if let Some(job) = matched_job {
                    *job.expected_checksum.lock() = Some(entry.checksum.clone());
                    *job.checksum_status.lock() = if matched { "Verified".into() } else { "Mismatch".into() };
                    if algo == "SHA-256" {
                        *job.sha256.lock() = Some(actual_hex.clone());
                    }
                    if !job.incognito {
                        let _ = state.db.upsert_job(&job.to_persisted());
                    }
                }
                results.push(json!({
                    "filename": entry.filename,
                    "path": file_path.to_string_lossy(),
                    "algo": algo,
                    "status": if matched { "Verified" } else { "Mismatch" },
                    "actual": actual_hex
                }));
            }
            Err(e) => {
                mismatch_count += 1;
                results.push(json!({
                    "filename": entry.filename,
                    "status": format!("Error: {e}")
                }));
            }
        }
    }

    state.ui_notify.notify_waiters();
    activity_log().record(
        if mismatch_count > 0 { "WARN" } else { "OK" },
        "CHECKSUM",
        format!("Batch manifest check: {verified_count} verified, {mismatch_count} mismatch, {not_found_count} missing"),
    );

    Ok(Json(json!({
        "ok": true,
        "verified": verified_count,
        "mismatch": mismatch_count,
        "not_found": not_found_count,
        "results": results
    })))
}


// ================= PHASE P: MULTIPLE NAMED QUEUES, MOVE FILE, BULK OPS & SPLIT-FILE JOINER =================
async fn list_named_queues(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<DownloadQueue>>, (StatusCode, String)> {
    state
        .db
        .list_queues()
        .map(Json)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
}

async fn save_named_queue(
    State(state): State<Arc<AppState>>,
    Json(mut q): Json<DownloadQueue>,
) -> Result<Json<DownloadQueue>, (StatusCode, String)> {
    q.name = q.name.trim().to_string();
    if q.name.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Queue name is required".into()));
    }
    q.id = if q.id.trim().is_empty() {
        sanitize_queue_id(&q.name)
    } else {
        sanitize_queue_id(&q.id)
    };
    q.max_concurrent = q.max_concurrent.clamp(1, 16);
    if !q.speed_limit_mbps.is_finite() || q.speed_limit_mbps < 0.0 {
        q.speed_limit_mbps = 0.0;
    }
    q.schedule_days = normalize_schedule_days(&q.schedule_days);
    q.on_complete = match q.on_complete.trim().to_ascii_lowercase().as_str() {
        "sleep" => "sleep".into(),
        "shutdown" => "shutdown".into(),
        _ => "none".into(),
    };
    state
        .db
        .upsert_queue(&q)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if q.id == "main" {
        let mut s = state.settings.read().clone();
        s.max_concurrent_downloads = q.max_concurrent;
        s.schedule_enabled = q.schedule_enabled;
        s.schedule_start = q.schedule_start.clone();
        s.schedule_stop = q.schedule_stop.clone();
        s.schedule_days = q.schedule_days.clone();
        s.on_queue_complete = q.on_complete.clone();
        let _ = state.db.save_settings(&s);
        *state.settings.write() = s;
    }

    activity_log().record(
        "INFO",
        "SCHEDULER",
        format!("Saved queue '{}' (max {} concurrent, {:.1} MB/s cap)", q.name, q.max_concurrent, q.speed_limit_mbps),
    );
    scheduler_tick(&state);
    state.ui_notify.notify_waiters();
    Ok(Json(q))
}

async fn delete_named_queue(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<StatusCode, (StatusCode, String)> {
    let clean = sanitize_queue_id(&id);
    if clean == "main" {
        return Err((StatusCode::BAD_REQUEST, "Cannot delete the built-in Main Queue".into()));
    }
    state
        .db
        .delete_queue(&clean)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    for job in state.jobs.read().values() {
        let mut qid = job.queue_id.lock();
        if *qid == clean {
            *qid = "main".into();
        }
    }
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    Ok(StatusCode::NO_CONTENT)
}

async fn start_named_queue(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let clean = sanitize_queue_id(&id);
    let mut queues = state
        .db
        .list_queues()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let Some(q) = queues.iter_mut().find(|x| x.id == clean) else {
        return Err((StatusCode::NOT_FOUND, "Queue not found".into()));
    };
    q.paused = false;
    let _ = state.db.upsert_queue(q);
    if clean == "main" {
        state.scheduler_force_running.store(true, Ordering::Release);
    }

    let mut promoted = 0usize;
    for job in state.jobs.read().values() {
        if *job.queue_id.lock() == clean && !job.running.load(Ordering::Acquire) {
            let mut st = job.status.lock();
            if *st == "Scheduled" || *st == "Paused" || *st == "Retry Scheduled" {
                job.pause_flag.store(false, Ordering::Release);
                job.cancel_flag.store(false, Ordering::Release);
                *st = "Queued".into();
                *job.detail.lock() = format!("Started queue '{clean}'");
                promoted += 1;
            }
        }
    }
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    activity_log().record("OK", "SCHEDULER", format!("Started queue '{clean}' ({promoted} job(s))"));
    Ok(Json(json!({ "ok": true, "queue_id": clean, "promoted": promoted })))
}

async fn stop_named_queue(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Value>, (StatusCode, String)> {
    let clean = sanitize_queue_id(&id);
    let mut queues = state
        .db
        .list_queues()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let Some(q) = queues.iter_mut().find(|x| x.id == clean) else {
        return Err((StatusCode::NOT_FOUND, "Queue not found".into()));
    };
    q.paused = true;
    let _ = state.db.upsert_queue(q);
    if clean == "main" {
        state.scheduler_force_running.store(false, Ordering::Release);
    }

    let mut stopped = 0usize;
    for job in state.jobs.read().values() {
        if *job.queue_id.lock() == clean {
            if job.running.load(Ordering::Acquire) {
                job.pause_flag.store(true, Ordering::Release);
                *job.detail.lock() = format!("Queue '{clean}' stopped");
                stopped += 1;
            } else {
                let mut st = job.status.lock();
                if *st == "Queued" || *st == "Retry Scheduled" {
                    *st = "Scheduled".into();
                    stopped += 1;
                }
            }
        }
    }
    state.ui_notify.notify_waiters();
    activity_log().record("INFO", "SCHEDULER", format!("Stopped queue '{clean}' ({stopped} job(s))"));
    Ok(Json(json!({ "ok": true, "queue_id": clean, "stopped": stopped })))
}

async fn set_download_queue(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<AssignQueueRequest>,
) -> StatusCode {
    let clean_q = sanitize_queue_id(&req.queue_id);
    if let Some(job) = state.jobs.read().get(&id) {
        *job.queue_id.lock() = clean_q;
        if !job.incognito {
            let _ = state.db.upsert_job(&job.to_persisted());
        }
        dispatch_queue(&state);
        state.ui_notify.notify_waiters();
        return StatusCode::NO_CONTENT;
    }
    StatusCode::NOT_FOUND
}

async fn bulk_update_downloads(
    State(state): State<Arc<AppState>>,
    Json(req): Json<BulkUpdateRequest>,
) -> Json<Value> {
    let clean_q = req.queue_id.as_deref().map(sanitize_queue_id);
    let extra_tags = req.add_tags.as_deref().map(normalize_tags).unwrap_or_default();
    let mut updated = 0usize;

    let guard = state.jobs.read();
    for id in &req.ids {
        if let Some(job) = guard.get(id) {
            if let Some(ref qid) = clean_q {
                *job.queue_id.lock() = qid.clone();
            }
            if let Some(prio) = req.priority {
                job.priority.store(prio.min(2), Ordering::Relaxed);
            }
            if !extra_tags.is_empty() {
                let mut cur = job.tags.lock().clone();
                cur.extend(extra_tags.clone());
                *job.tags.lock() = normalize_tags(&cur);
            }
            if !job.incognito {
                let _ = state.db.upsert_job(&job.to_persisted());
            }
            updated += 1;
        }
    }
    drop(guard);
    dispatch_queue(&state);
    state.ui_notify.notify_waiters();
    Json(json!({ "ok": true, "updated": updated }))
}

async fn move_download_file(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<MoveDownloadRequest>,
) -> Result<Json<JobSnapshot>, (StatusCode, String)> {
    let job = state
        .jobs
        .read()
        .get(&id)
        .cloned()
        .ok_or_else(|| (StatusCode::NOT_FOUND, "Download job not found".into()))?;
    if job.running.load(Ordering::Acquire) {
        return Err((
            StatusCode::CONFLICT,
            "Pause the download first before moving the file".into(),
        ));
    }

    let dest_dir_str = req.dest_dir.trim();
    if dest_dir_str.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Enter a destination folder path".into()));
    }
    let dest_dir = PathBuf::from(dest_dir_str);
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("Cannot access destination folder: {e}")))?;

    let old_dest_str = job.dest_path.lock().clone();
    let leaf_name = job.filename.lock().clone();
    if !old_dest_str.is_empty() {
        let old_path = strip_verbatim_prefix(&PathBuf::from(&old_dest_str));
        let leaf = old_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&leaf_name);
        let safe_target = safe_destination_path(&dest_dir, leaf, true)
            .map_err(|e| (StatusCode::BAD_REQUEST, format!("Invalid target path: {e}")))?;
        let clean_target = strip_verbatim_prefix(&safe_target);

        if old_path.exists() && old_path != clean_target {
            let src_c = old_path.clone();
            let dst_c = clean_target.clone();
            tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
                if std::fs::rename(&src_c, &dst_c).is_err() {
                    let expected_len = std::fs::metadata(&src_c)?.len();
                    let copied = std::fs::copy(&src_c, &dst_c)?;
                    if copied != expected_len {
                        let _ = std::fs::remove_file(&dst_c);
                        anyhow::bail!("Cross-drive copy verification failed ({copied} != {expected_len} bytes)");
                    }
                    std::fs::remove_file(&src_c)?;
                }
                Ok(())
            })
            .await
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, format!("Move failed: {e}")))?;
        }
        *job.dest_path.lock() = clean_target.to_string_lossy().to_string();
    }

    *job.custom_save_dir.lock() = Some(strip_verbatim_prefix(&dest_dir).to_string_lossy().to_string());
    if !job.incognito {
        let _ = state.db.upsert_job(&job.to_persisted());
    }
    activity_log().record(
        "OK",
        "STORAGE",
        format!("Moved '{}' -> {}", job.filename.lock(), dest_dir.display()),
    );
    state.ui_notify.notify_waiters();
    Ok(Json(job.snapshot()))
}

async fn list_storage_split_groups(
    State(state): State<Arc<AppState>>,
) -> Result<Json<Vec<SplitFileGroup>>, (StatusCode, String)> {
    let dl_dir = PathBuf::from(&state.settings.read().download_dir);
    let groups = tokio::task::spawn_blocking(move || scan_split_file_groups(&dl_dir))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(groups))
}

async fn join_storage_split_group(
    State(state): State<Arc<AppState>>,
    Json(req): Json<JoinSplitRequest>,
) -> Result<Json<JoinSplitResult>, (StatusCode, String)> {
    let dl_dir = PathBuf::from(&state.settings.read().download_dir);
    let first_part = PathBuf::from(req.first_part_path.trim());
    let del = req.delete_parts;
    let res = tokio::task::spawn_blocking(move || join_split_files(&dl_dir, &first_part, del))
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    activity_log().record(
        "OK",
        "STORAGE",
        format!("Joined {} split parts -> {} ({:.2} MB)", res.parts_joined, res.output_path, res.total_bytes as f64 / 1_048_576.0),
    );
    Ok(Json(res))
}


// ================= PHASES Q, R & S: LINKGRABBER INBOX, WEBDAV, TIMELINE & UPDATE CHECKER =================
async fn get_throughput_timeline(State(state): State<Arc<AppState>>) -> Json<Vec<ThroughputSample>> {
    let tl = state.throughput_timeline.lock();
    Json(tl.iter().cloned().collect())
}

async fn push_linkgrabber_inbox(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LinkGrabberInboxRequest>,
) -> Json<Value> {
    let mut inbox = state.linkgrabber_inbox.lock();
    let mut added = 0usize;
    for raw in req.urls {
        let u = normalize_webdav_url(raw.trim());
        let low = u.to_ascii_lowercase();
        if (low.starts_with("http://") || low.starts_with("https://") || low.starts_with("ftp://") || low.starts_with("magnet:?"))
            && !inbox.iter().any(|x| x == &u)
            && inbox.len() < 500
        {
            inbox.push(u);
            added += 1;
        }
    }
    let total = inbox.len();
    drop(inbox);
    if added > 0 {
        activity_log().record("INFO", "LINKGRABBER", format!("Staged {added} page link(s) from browser extension"));
    }
    Json(json!({ "ok": true, "added": added, "total_staged": total }))
}

async fn take_linkgrabber_inbox(State(state): State<Arc<AppState>>) -> Json<Vec<String>> {
    let mut inbox = state.linkgrabber_inbox.lock();
    let drained = std::mem::take(&mut *inbox);
    Json(drained)
}

async fn webdav_list_dir(
    State(state): State<Arc<AppState>>,
    Json(req): Json<WebDavListRequest>,
) -> Result<Json<WebDavListResponse>, (StatusCode, String)> {
    let norm = normalize_webdav_url(req.url.trim());
    let host = Url::parse(&norm)
        .ok()
        .and_then(|u| u.host_str().map(|s| s.to_string()))
        .unwrap_or_default();
    let (client, _c2, _px) = clients_for_host(&state, &host);
    let mut hdrs = HashMap::new();
    if let (Some(u), Some(p)) = (
        req.username.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        req.password.as_deref(),
    ) {
        let b64 = base64_encode(format!("{u}:{p}").as_bytes());
        hdrs.insert("authorization".into(), format!("Basic {b64}"));
    }
    if !host.is_empty() {
        inject_host_custom_headers(&state.db, &host, &mut hdrs);
        inject_dpapi_basic_auth(&state.db, &host, &mut hdrs);
        inject_dpapi_site_cookies(&state.db, &host, &mut hdrs);
    }
    let allow_lan = state.settings.read().allow_lan;
    let res = list_webdav_directory(&client, &norm, &hdrs, allow_lan)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("WebDAV browse failed: {e}")))?;
    Ok(Json(res))
}

async fn check_app_update(State(state): State<Arc<AppState>>) -> Json<Value> {
    const CURRENT: &str = "12.1.1";
    let client = state.client_h1.read().clone();
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(6),
        client
            .get("https://api.github.com/repos/hyperpull-app/hyperpull/releases/latest")
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "HyperPull/12.1.1")
            .send(),
    )
    .await;

    match res {
        Ok(Ok(resp)) if resp.status().is_success() => {
            if let Ok(val) = resp.json::<Value>().await {
                let tag = val
                    .get("tag_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(CURRENT)
                    .to_string();
                let html_url = val
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let newer = is_newer_semver(CURRENT, &tag);
                return Json(json!({
                    "ok": true,
                    "current_version": CURRENT,
                    "latest_version": tag,
                    "update_available": newer,
                    "release_url": html_url,
                    "message": if newer {
                        format!("Update available: {tag} (current v{CURRENT})")
                    } else {
                        format!("HyperPull v{CURRENT} Gold Master is up to date ✓")
                    }
                }));
            }
            Json(json!({
                "ok": true,
                "current_version": CURRENT,
                "latest_version": CURRENT,
                "update_available": false,
                "release_url": "",
                "message": format!("HyperPull v{CURRENT} Gold Master is up to date ✓")
            }))
        }
        _ => Json(json!({
            "ok": true,
            "current_version": CURRENT,
            "latest_version": CURRENT,
            "update_available": false,
            "release_url": "",
            "message": format!("HyperPull v{CURRENT} Gold Master (local/offline build — no newer public release found)")
        })),
    }
}
