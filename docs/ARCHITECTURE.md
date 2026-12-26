# HyperPull System Architecture (v12.7.1)

## 1. High-Level Process & IPC Topology

```text
+---------------------------+     Native Messaging (stdio)     +--------------------------+
| Chrome / Edge / Firefox   | <------------------------------> | hyperpull-host.exe       |
| MV3 Companion Extension   |                                  | (<0.5ms raw TCP bridge)  |
+---------------------------+                                  +------------+-------------+
                                                                            |
+---------------------------+     Opt-In Localhost JSON-RPC                 | Bearer Token
| VS Code / Claude / Ollama | -----------------------------+                | (127.0.0.1:49217)
| Local MCP 2024-11-05      |                              |                v
+---------------------------+                              +--> +--------------------------+
                                                                | hyperpull-core.exe       |
+---------------------------+     Spawns + Job Object Guard     | - Axum REST/SSE/RPC/MCP  |
| HyperPull.exe (C# 5.0)    | --------------------------------> | - 64-Lane Multi-NIC TCP  |
| - Embedded single-EXE     |                                   | - CUDA NVENC + Pro Audio |
| - System Tray + Shortcuts |     Opens Chromium --app UI       | - SQLite WAL + DPAPI     |
| - 320px Wada Mini-Widget  | --------------------------------> +------------+-------------+
+---------------------------+     http://127.0.0.1:49217/                    |
                                                                             | Auto-discovered CLIs
                                                                             v
                                                 [ ffmpeg · ffprobe · yt-dlp · aria2c · gallery-dl ]
                                                 [ rclone · fpcalc · demucs · deep-filter          ]
```

## 2. Rust Workspace Modules (`crates/hyperpull-core` — 36 Source Files)

| Group | Modules | Responsibilities |
|---|---|---|
| **Server, API & Storage** | `main.rs`, `db.rs`, `rpc.rs`, `remote.rs`, `activity_log.rs`, `storage.rs` | Axum HTTP/SSE/JSON-RPC/MCP server (`127.0.0.1:49217`), SQLite WAL persistence, DPAPI-backed vaults, LAN PIN/QR server, ephemeral Wi-Fi audio share server, orphan/duplicate/split-file storage tools |
| **Core Transfer & Network** | `engine.rs`, `net_bond.rs`, `benchmark.rs`, `power_guard.rs`, `hooks.rs`, `watch_folder.rs`, `rss_feeds.rs`, `linkgrabber.rs`, `grabber.rs` | 1–64 lane work-stealing HTTP/1.1 & HTTP/2 engine, 512 KB coalesced `DiskWriter`, Win32 `iphlpapi` Multi-NIC socket bonding, Cloudflare→Hetzner→OVH benchmark, Win32 Battery & Hotspot Guards, webhooks & `rclone`/NAS Auto-Push |
| **Protocols & Extractors** | `stream_hls.rs`, `stream_dash.rs`, `stream_mux.rs`, `extractor.rs`, `social_studio.rs`, `torrent.rs`, `ftp_client.rs`, `webdav.rs`, `metalink.rs`, `remote_zip.rs`, `archive_extract.rs`, `debrid_mcp.rs` | AES-128 HLS + disguised BMP/PNG auto-strip + Live DVR, DASH, Multi-Track Audio/Sub MKV/MP4 muxer, `yt-dlp`, Instagram/Social Gallery Studio, BitTorrent + Public Search, FTP/WebDAV/Metalink/Remote-ZIP, Real-Debrid/AllDebrid/TorBox + MCP 2024-11-05 |
| **GPU Media & Pro Audio AI** | `media_convert.rs`, `chapter_split.rs`, `audio_studio.rs`, `audio_ai_pro.rs`, `audio_master.rs`, `toolchain.rs`, `security.rs` | Zero-copy CUDA `scale_cuda` + 3× parallel NVENC (Size-First & Quality-First), Win32 `NtSuspendProcess` Pause/Resume, Smart Chapter Splitter, 240-bar waveform/Auto-Chorus/LRCLIB, Demucs/UVR5/FFmpeg Vocal Remover, AcoustID Fingerprint, Batch ReplayGain, Crossfade Merger, DeepFilterNet/RNNoise Denoise, Reference Mastering, 9-Tool Health Center & HTTP/3 Transport Probe |

## 3. Companion Crates & Desktop Packaging
* **`crates/hyperpull-cli`:** Full terminal CLI (`add`, `list`, `pause`, `resume`, `benchmark`, `export-ef2`, `queue`, `move`, `rename`, `storage`, `webdav`, `check-update`).
* **`crates/hyperpull-host`:** Ultra-thin Chrome/Firefox Native Messaging stdio-to-TCP bridge (`<0.5 ms` overhead).
* **`tray/HyperPullTray.cs` & `installer/HyperPullInstaller.cs`:** C# 5.0 (`.NET Framework 4.x`) single-EXE host (with Win32 Job Object child-process cleanup) and Per-Monitor DPI v2 borderless portable installer validated by a 12-case `--qa-audit` gate.

## 4. Security Boundaries
* **Strict Loopback Binding:** Core API binds exclusively to `127.0.0.1:49217` with a 256-bit CSPRNG `Bearer` token checked via `subtle::ConstantTimeEq`.
* **DNS-Rebinding & CSRF Defense:** Validates `Host` and `Origin` headers on every authenticated route and sets `Content-Security-Policy: frame-ancestors 'none'`.
* **Windows DPAPI Encryption:** Site credentials, cookies, archive passwords, and Debrid API keys are protected with `CryptProtectData` (`CurrentUser` scope) before SQLite storage.
* **Input & Filesystem Hardening:** SSRF IP range blocking (with explicit LAN opt-in), canonical Zip-Slip path validation, shell metacharacter sanitization on post-download hooks, and flag-injection guards on external CLI invocations.
