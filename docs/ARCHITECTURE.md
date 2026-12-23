# HyperPull System Architecture

## 1. High-Level Topology

```text
+---------------------------+     Native Messaging (stdio)     +--------------------------+
| Chrome / Edge / Firefox   | <------------------------------> | hyperpull-host.exe       |
| MV3 Companion Extension   |                                  | (<0.5ms raw TCP bridge)  |
+---------------------------+                                  +------------+-------------+
                                                                            |
                                                                 Bearer Token (127.0.0.1:49217)
                                                                            v
+---------------------------+     Spawns + Job Object Guard    +--------------------------+
| HyperPull.exe (C# 5.0)    | -------------------------------> | hyperpull-core.exe       |
| - Embedded single-EXE     |                                  | - Axum REST + SSE + RPC  |
| - System Tray + Shortcuts |     Opens Chromium --app UI      | - Tokio Multi-Lane TCP   |
| - 320px Wada Mini-Widget  | -------------------------------> | - SQLite WAL + DPAPI     |
+---------------------------+     http://127.0.0.1:49217/      +--------------------------+
                                                                            |
                                                     Optional external CLIs (auto-discovered)
                                                                            v
                                                       [ ffmpeg | yt-dlp | aria2c | 7-Zip ]
```

## 2. Workspace Crates

### `crates/hyperpull-core`
| Module | Responsibility |
|---|---|
| `main.rs` | Axum HTTP/SSE/JSON-RPC server (`127.0.0.1:49217`), optional LAN PIN server, auth/origin/CSP middleware, embedded `ui/index.html` and `ui/design-system.html` |
| `engine.rs` | Dynamic 1–64 lane HTTP/1.1 & HTTP/2 range scheduler, work-stealing, 512 KB coalescing `DiskWriter`, speed caps, automatic H2 fallback, live segment telemetry |
| `db.rs` | Bundled SQLite (WAL mode) persistence for downloads, settings, named queues, host rules, routing rules, RSS feeds, analytics, and DPAPI-encrypted vaults |
| `security.rs` | CSPRNG session token generation, constant-time `subtle` verification, SSRF private-IP/DNS guards, safe path sanitization, Windows DPAPI (`CryptProtectData`), Defender CLI scan, disk space checks |
| `extractor.rs` | Universal format probing & `yt-dlp` integration for 1,000+ video/audio sites |
| `stream_hls.rs` / `stream_dash.rs` | Native HLS (`.m3u8` + live DVR) and MPEG-DASH (`.mpd`) segment engines |
| `media_convert.rs` | Local H.265/NVENC, H.264, remux, and MP3/FLAC transcoder + helper binary discovery (`HYPERPULL_LAUNCHER_DIR`, `PATH`, WinGet, Scoop) |
| `ftp_client.rs` / `webdav.rs` | Native FTP (`EPSV`/`PASV` + CRLF protection) and WebDAV directory browser |
| `remote_zip.rs` / `archive_extract.rs` | HTTP Range remote ZIP central-directory picker and Zip-Slip/symlink-safe archive extractor |
| `torrent.rs` / `metalink.rs` | Pure-Rust Bencode `.torrent` parser, magnet inspection, `aria2c` runner, and Metalink v4 multi-mirror pooling |
| `linkgrabber.rs` / `grabber.rs` | Wildcard sequence expander, concurrent pre-flight checker, IDM `.ef2` parser, and site crawler |
| `storage.rs` / `benchmark.rs` | Category disk footprint, orphan `.part`/`.tmp` cleaner, SHA-256 duplicate finder, `.001` split-file joiner, and zero-disk-write RAM benchmark |
| `rss_feeds.rs` / `watch_folder.rs` / `hooks.rs` | RSS/Atom poller, hot-folder ingestion, webhooks, and shell-sanitized post-download hooks |
| `remote.rs` / `rpc.rs` / `activity_log.rs` | LAN PIN rate-limited auth (24h token TTL) + pure-Rust ISO 18004 QR SVG generator, aria2-compatible JSON-RPC 2.0, and audit log |

### `crates/hyperpull-host`
Minimal Rust stdio Native Messaging host bridging Chrome/Edge/Brave/Firefox extensions to `127.0.0.1:49217` over raw loopback TCP using the per-session token stored in `%LOCALAPPDATA%\HyperPull\HyperPull\data\session.token`.

### `crates/hyperpull-cli`
Zero-overhead command-line client for scripting (`add`, `list`, `pause`, `resume`, `remove`, `probe`, `status`).

## 3. Single-EXE Packaging & Instant Launch (`tray/HyperPullTray.cs`)

1. `HyperPull.exe` embeds `hyperpull-core.exe`, `hyperpull-host.exe`, `hyperpull-cli.exe`, and `hyperpull.ico` as managed .NET resources.
2. On first launch for a given version, `RuntimeExtractor` unpacks the runtime once into `%LOCALAPPDATA%\HyperPull\Runtime\v12.0.0\` and writes `version.stamp`. Subsequent launches verify the stamp in `< 2 ms`.
3. A Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) ensures background engine processes terminate cleanly when HyperPull exits.
4. A named single-instance mutex (`Local\HyperPull_SingleInstance_Mutex`) makes Desktop shortcut double-clicks reopen the `--app` window in `< 50 ms` whenever HyperPull is already running in the tray.

## 4. UI & Design System Architecture (`ui/index.html`, `ui/design-system.html`)

* **Zero external frontend runtime dependencies:** Self-contained HTML/CSS/JS embedded at compile time via `include_str!`.
* **Sanzo Wada Color System:** Light (`#F7F5EE` / `#EFECE2` / `#0F261F`) and Dark (`#051230` / `#12354E` / `#F8F2C8`) tokens with WCAG AA/AAA verified contrast, `1px` hairlines, zero drop shadows, and strict `tabular-nums`.
* **60fps Windowed Virtualization:** Prefix-sum `rowOffsets[]` viewport windowing + `requestAnimationFrame` coalescing + GPU-composited `transform: scaleX(var(--p))` in-place patching handles `2,500+` transfers smoothly.
