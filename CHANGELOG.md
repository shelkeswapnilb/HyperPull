# Changelog

## [12.8.2] — 2026-12-29
### Fixed — Pre-Play Multi-Server Video Capture, KVS Decoder & CORS HLS 403 Recovery
* **Pre-Play Player Config & Lazy-Video Extraction (`extension/stream_bridge.js`, `extension/frame_scanner.js`, `extension-firefox/`):**
  * Added a `MAIN`-world pre-play extractor capturing real full-length streams before pressing Play from KVS `window.flashvars` (including `function/0/` hash decoding via `license_code`), JWPlayer, Video.js, `<meta property="og:video*">`, JSON-LD `contentUrl`, and inline player configs.
  * Added `XMLHttpRequest` `responseType === "blob"` manifest sniffing, `HTMLMediaElement.prototype.src` / `setAttribute("src")` hooks, recursive open Shadow DOM scanning, and `< 220×120` thumbnail hover-video exclusion.
* **Trailing-Slash KVS URL & Preview Filtering (`extension/background.js`, `extension/content.js`, `extension-firefox/`):**
  * Fixed `extractExtension()` and `MEDIA_URL_RE` to strip trailing slashes (`/get_file/.../720p.mp4/` → `mp4`).
  * Classified `< 1.5 MB` finite non-range MP4 clips and preview/thumb URLs as `isPreview`, automatically hiding preview clutter whenever a real video or manifest is detected, and handled `Content-Range: bytes .../*` wildcards and `binary/octet-stream` responses.
  * Live-refreshed open dropdowns when real streams arrive, auto-triggered deep probing when only previews are present, always surfaced probe errors, and forwarded browser cookies, `Referer`, and `User-Agent` on `PROBE_URL`.
* **Rust Deep Probe & HTML/KVS Scanner (`crates/hyperpull-core/src/engine.rs`, `extractor.rs`):**
  * Forwarded browser cookies, `Referer`, and `User-Agent` into `yt-dlp` probes for non-YouTube sites (while preserving the `v12.8.1` YouTube client-matched UA guard).
  * Upgraded `fast_scan_html_media()` with trailing-slash support, KVS `function/0/` decoding, `og:video` parsing, and preview-only fallthrough so preview clips never short-circuit `yt-dlp` probing (`177` automated Rust tests passing with `RUSTFLAGS="-D warnings"`).
* **CORS-Gated HLS `403` Fix (`extension/background.js`, `crates/hyperpull-core/src/engine.rs`, `stream_hls.rs`, `extractor.rs`):**
  * Cached exact browser request headers (`Origin`, `Referer`, `Cookie`, `Sec-Fetch-*`) by URL and tab+host in `onSendHeaders` and merged them into `HLS_PLAYLIST_CAPTURED` instead of discarding `Origin`.
  * Updated `apply_browser_profile_headers()` to send CORS manifest headers (`Accept: */*`, `Sec-Fetch-Dest: empty`, `Sec-Fetch-Mode: cors`, auto-synthesized `Origin` from `Referer`) and bypass `Range: bytes=0-0` / `Accept-Encoding: identity` probes on `.m3u8`/`.mpd` manifests.
  * Added origin-only `Referer` retry on HLS `403` in `stream_hls.rs` and automatic `yt-dlp` fallback (with `Origin`, `Referer`, `User-Agent`, and `Cookie`) if native HTTP/2 HLS still receives `403`.
* **Multi-Server Embed Capture & Active-Frame Switching (`extension/manifest.json`, `background.js`, `content.js`, `stream_bridge.js`, `engine.rs`):**
  * Enabled `match_about_blank` (Chrome & Firefox) and `match_origin_as_fallback` (Chrome) so nested dynamic/sandboxed server iframes are hooked from `document_start`.
  * Added active-server frame tracking (`tabActiveServerMap`), server-host row badges, `ACTIVE_EMBED_CHANGED` iframe switching, 1-click **Clear** reset, active-embed `PROBE_URL` fallback, and frame-scoped `hls_media` handling so Server 1 never suppresses Server 2/3.
  * Added BOM-safe disguised manifest & JSON player-source API (`/getSources`, `sources[]`) extraction, direct HTTP/2 ALPN startup for known HLS/DASH manifests, and `apply_browser_profile_headers_ex()` for extensionless/disguised playlists (`177` automated Rust tests passing with `RUSTFLAGS="-D warnings"`).

## [12.8.1] — 2026-12-28
### Fixed — Automatic YouTube HTTP 403 Recovery, Showcase Hygiene & Latest-Only Release Pruning
* **YouTube HTTP 403 Automatic Recovery (`crates/hyperpull-core/src/extractor.rs`):**
  * Prevented browser extension `--user-agent` / `--referer` headers from overriding `yt-dlp`'s client-matched YouTube User-Agent on `youtube.com`, `youtu.be`, and `music.youtube.com` URLs (while preserving header forwarding for non-YouTube gated video embeds).
  * Added automatic single-retry YouTube fallback (`--extractor-args youtube:player_client=android,tv_embedded,web`) whenever `yt-dlp` reports `HTTP 403` / `Forbidden` / `unable to download video data`.
  * Added `--retries 5 --fragment-retries 5 --retry-sleep 1` for resilient stream fragment downloads and unit test coverage (`169` automated Rust tests passing with `RUSTFLAGS="-D warnings"`).
* **CI Release Policy & Public Showcase Sync (`.github/workflows/release.yml`, `README.md`, `docs/`):**
  * Replaced the 2-version public fallback policy with automatic latest-only pruning in `release.yml`, removing superseded public releases/tags after publishing while preserving full Git history in private `HyperPull-Source`.
  * Fixed `#playground` CSS Grid overflow on GitHub Pages, synced all 5 exact MCP tool names from `debrid_mcp.rs`, aligned `All Rights Reserved (Free for Personal Use)` licensing, and removed palette attribution text while preserving the archival Deep Indigo & Warm Paper color system.

## [12.8.0] — 2026-12-27
### Added — Encrypted Private Vault (AES-256-GCM + DPAPI), Multi-NIC Live Telemetry & Failover, and Native Rust E2E QA
* **Encrypted Private Vault (`crates/hyperpull-core/src/vault_crypto.rs`, `Alt+V`, Loopback-Only API):**
  * Zero-dependency pure-Rust **FIPS-197 AES-256-GCM (NIST SP 800-38D)** seekable container format (`HPV1`, 256 KiB authenticated chunks) with master key wrapped via Windows **DPAPI (`CryptProtectData`)** and optional constant-time **Vault PIN** protection.
  * Added **Encrypted Private Vault Studio (`Alt+V`)**, **Save to Vault** toggle in Add URL (`Ctrl+N`), and **Auto-Encrypt Incognito** setting in Settings (`Ctrl+,`), storing opaque `.hpvault` files in `%LOCALAPPDATA%\HyperPull\PrivateVault` and securely wiping plaintext headers/tails before deletion.
  * Added zero-temp-file in-app playback (`GET /api/v1/vault/stream/{id}`) decrypting requested HTTP Range slices directly in RAM, strictly isolated from LAN Remote, MCP, aria2 RPC, and Activity Log (`423 Locked` when locked, automatic key zeroization on lock).
* **Multi-NIC Live Telemetry & Automatic Failover (`crates/hyperpull-core/src/net_bond.rs`, `engine.rs`, `ui/index.html`):**
  * Added lock-free per-adapter byte counters, RAII socket guards (`NicSocketGuard`), 1-second speed delta ticks, 60-second rolling history, and `GET /api/v1/network/telemetry`.
  * Added automatic failover circuit breaker in `download_range_lane()`: 2 consecutive transport errors or chunk stalls degrade a bonded adapter for 30 seconds and immediately migrate lanes to healthy adapters (or OS default route if all bonded adapters fail).
  * Added **Multi-NIC Live Throughput Split & Failover Health** multi-series SVG chart and adapter status list inside **Transfer Analytics (`Ctrl+9`)**.
* **Native Rust E2E QA Runner & Zero-PowerShell Build Hygiene (`crates/hyperpull-cli/src/main.rs`, `Run_Local_QA.cmd`, `Build_Portable_Installer.cmd`):**
  * Added `hyperpull-cli.exe qa` and pure-ASCII `Run_Local_QA.cmd` verifying `RUSTFLAGS="-D warnings"` (`168` tests), all 11 live loopback API/Privacy/Vault/Multi-NIC/MCP gates, and the 12-case Per-Monitor DPI `--qa-audit`.
  * Replaced PowerShell archive invocation in `Build_Portable_Installer.cmd` with native Windows `tar.exe` (`bsdtar`) to eliminate AV script-bypass false positives.

## [12.7.1] — 2026-12-27
### Fixed — Privacy Hardening, Split-HLS Audio, Smooth Streaming, Title Capture, QR Share & Runtime Refresh
* **Privacy-by-Default Studios & 1-Click Privacy Mask (`ui/index.html`, `main.rs`, `audio_studio.rs`, `engine.rs`, `tray/HyperPullTray.cs`):**
  * **Media Converter (`Ctrl+3`)**, **Music Studio (`Ctrl+M` Tabs 1 & 3)**, **Chapter Splitter (`Ctrl+H`)**, and **Storage & Cleanup** keep local filenames hidden on open until you click **Browse Files…** (native Win32 `OFN_ALLOWMULTISELECT` multi-file picker via `POST /api/v1/convert/browse`) or **Discover Files**, with 1-click **Hide** controls.
  * Added **Privacy Mask (`Ctrl+Shift+P` + topbar toggle)** to instantly blur filenames, URLs, paths, studio rows, and Activity Logs across the UI using high-contrast archival tokens.
  * Filtered `incognito: true` jobs out of **LAN Remote**, **LAN SSE**, **Local MCP**, **aria2 JSON-RPC**, **Activity Log** (completions, retries, H2 fallback, failures, renames), and masked them in the floating **Tray Mini-Widget**.
* **Split-HLS Audio & Converter Audio Integrity (`stream_hls.rs`, `media_convert.rs`, `engine.rs`, Chrome & Firefox extensions):**
  * Parsed `#EXT-X-MEDIA:TYPE=AUDIO` groups in both `stream_bridge.js` and `stream_hls.rs`, automatically downloading paired audio playlists and muxing video + audio into a playable `.mp4`.
  * Removed `-fflags +discardcorrupt` in `media_convert.rs`, increased stream probing to `-analyzeduration 100M -probesize 100M`, added `probe_has_audio_stream()` audio integrity verification, and normalized fallback AAC tracks to `48 kHz` stereo.
* **Smooth Continuous HLS Streaming & Clean Finalization (`stream_hls.rs`, `engine.rs`):**
  * Replaced whole-segment `resp.bytes().await` buffering with chunk-by-chunk `resp.bytes_stream()`, moved segment writes and final joins onto `tokio::task::spawn_blocking`, expanded `spawn_speed_meter` rolling window to `2.5s`, and moved temporary segment staging into short `%TEMP%\HyperPull_HLS\` paths (eliminating `.hls_parts` clutter in `Downloads\HyperPull\Video`).
* **Bulletproof Download Title Capture (`engine.rs`, `main.rs`, Chrome & Firefox extensions):**
  * Fixed `download.bin (1).mp4` double-extensions via `strip_junk_media_extensions()`, hardened `is_generic_url_leaf()`, added `resolveBestTabContext()` (`frameId: 0`) across `onCreated` / popup / iframe captures, and added automatic `Referer` HTML title & URL-slug recovery.
* **Settings Drawer, Import JSON Fix, QR to Phone, Runtime Refresh & Repo Cleanup (`ui/index.html`, `main.rs`, `tray/HyperPullTray.cs`, `Build_And_Launch.cmd`):**
  * Fixed `.set-group` flex-shrink clipping in Settings (`Ctrl+,`), fixed **Import JSON** settings restore (`importSettingsBackup`), and upgraded **QR to Phone** with auto-tab-switch, auto-file-picker, unclipped `196×196` SVG scaling, and Wi-Fi IP adapter selector.
  * Upgraded `HyperPullTray.cs` `RuntimeExtractor` to verify a SHA-256 hash stamp of the embedded `hyperpull-core.exe` (`12.7.1:<sha256>`) so rebuilt binaries always refresh cleanly.
  * Fixed `check_app_update` GitHub releases URL to `shelkeswapnilb/HyperPull`, and removed 5 obsolete unreferenced scripts/previews and dead UI stubs (`158` automated tests).

## [12.7.0] — 2026-12-26
### Added — Neural Denoise, Reference Mastering, Metered Guard & Unified Toolchain Center
* **Neural Voice Denoise & Reference-Track Auto-Mastering (`crates/hyperpull-core/src/audio_master.rs`, `POST /api/v1/audio/{denoise,master-match}`):**
  * Added **Master & Denoise** as the 4th tab inside Music & Ringtone Studio.
  * **Denoise Engine:** Auto-detects local Rust **DeepFilterNet** (`deep-filter.exe`) or FFmpeg **RNNoise** (`arnndn` with optional `.rnnn` model), backed by a zero-dependency 6-stage **FFmpeg Studio Voice Restoration DSP** (`highpass + afftdn + adeclick + agate + vocal presence EQ + -16 LUFS loudnorm`).
  * **Reference-Track Mastering:** Analyzes both Target and Reference tracks via FFmpeg `ebur128` + 3-band sub/mid/air `volumedetect`, computes bounded EQ tilt (`±5.5 dB`) and target LUFS (`-16..-9.5`), and renders a tone-matched master with live before/after acoustic telemetry.
* **Metered / Mobile Hotspot Guard (`crates/hyperpull-core/src/power_guard.rs`, `db.rs`):** Detects active Android/iPhone USB tether and mobile hotspot subnets (`192.168.42.x`, `192.168.43.x`, `172.20.10.x`, `192.168.137.x`), automatically throttling live speed to your configured cap (default `2.0 MB/s`) or auto-pausing when set to `0 MB/s` with live status badges in Settings and `/api/v1/system/status`.
* **Unified 9-Tool Health Center & HTTP/3 Transport Probe (`crates/hyperpull-core/src/toolchain.rs`, `GET /api/v1/system/toolchain`, `POST /api/v1/system/transport-probe`):** Scans all 9 ecosystem engines (`ffmpeg`, `ffprobe`, `yt-dlp`, `aria2c`, `gallery-dl`, `rclone`, `fpcalc`, `demucs`, `deep-filter`) with detected version strings and 1-click copyable install commands, plus probes any URL for **HTTP/3 QUIC (`Alt-Svc`)**, **HTTP/2 ALPN**, **64-Lane Range**, and **Zstd / Brotli / Gzip** negotiation.

## [12.6.0] — 2026-12-25
### Added — Multi-Track Stream Muxer, Smart Chapter Splitter & Public Torrent Search
* **Multi-Track HLS & DASH Audio/Subtitle Muxer (`crates/hyperpull-core/src/stream_mux.rs`, `Ctrl+H`):** Parses `#EXT-X-MEDIA` (HLS) and `<AdaptationSet>` (DASH MPD) manifests (`POST /api/v1/streams/inspect`) to expose selectable video renditions, multiple audio languages (`en`, `hi`, `ja`, etc.), and soft subtitle tracks, then muxes all chosen tracks losslessly (`-c copy` + per-track ISO-639 language metadata) into a single `.mkv` or `.mp4` (`POST /api/v1/streams/mux`).
* **Smart Chapter Splitter (`crates/hyperpull-core/src/chapter_split.rs`, `POST /api/v1/chapters/{probe,split}`):** Probes embedded chapters from local concerts, podcasts, lectures, and audiobooks via `ffprobe` and splits selected chapters into numbered, metadata-tagged tracks (`01 - Title.mp3/.m4a/.flac/.mp4/.mkv`), plus adds a **Split Chapters (`--split-chapters`)** toggle for `yt-dlp` YouTube downloads in Settings.
* **Built-In Public Torrent Search (`crates/hyperpull-core/src/torrent.rs`, `POST /api/v1/torrent/search`):** Searches zero-API-key public torrent indexes (**Archive.org** + public index) concurrently right inside **Torrent / Magnet Studio**, deduplicating by info-hash and offering 1-click **Inspect Magnet** handoff into the file-tree picker.

## [12.5.0] — 2026-12-25
### Added — Pro Audio AI & Power Suite
* **Local AI Vocal Remover & 2/4/6-Stem Splitter (`crates/hyperpull-core/src/audio_ai_pro.rs`, `POST /api/v1/audio/stems`):** Auto-detects local CUDA-accelerated **Demucs v4** (`htdemucs` 4-stem / `htdemucs_6s` 6-stem) and **UVR5 `audio-separator`**, paired with an instant built-in zero-dependency **FFmpeg Mid/Side Studio Vocal Remover** (Pure Instrumental BGM + Vocals Focus) and 1-click **Open in Waveform** / **QR to Phone** handoff.
* **Acoustic Fingerprint Auto-ID (`POST /api/v1/audio/fingerprint`):** Runs Chromaprint `fpcalc -json` and queries **AcoustID → MusicBrainz** to auto-identify untagged or randomly named songs purely from audio waveform with 1-click **Apply + Credits**.
* **Batch Album Tagger, ReplayGain (`EBU R128`) & Mask Renamer (`POST /api/v1/audio/batch-tag`):** Scans multi-track folders with FFmpeg `ebur128`, writes non-destructive `REPLAYGAIN_TRACK_GAIN` and shared Album/Artist/Composer/Year/Genre tags losslessly (`-c copy`), and renames tracks via customizable masks (`%track% - %title% (%artist%)`).
* **Crossfade Audio Merger & Mashup (`POST /api/v1/audio/merge`):** Joins 2–12 selected tracks into a seamless 320k MP3 mix with configurable `0–8s` triangular crossfades (`acrossfade`) and EBU R128 loudness normalization.
* **Laptop Battery Power Guard (`crates/hyperpull-core/src/power_guard.rs`):** Zero-dependency Win32 `kernel32::GetSystemPowerStatus` monitor that auto-pauses active queues when unplugged below your battery threshold (default `25%`), auto-resumes on AC power restoration, and surfaces live AC/Battery telemetry in Settings and `/api/v1/system/status`.
* **Cloud / NAS Auto-Push (`crates/hyperpull-core/src/hooks.rs`, `POST /api/v1/hooks/test-cloud`):** Mirrors completed downloads automatically to any `rclone` remote (`gdrive:Backups`, `onedrive:Media`) or local/UNC NAS folder (`\\NAS\Media`) with Activity Log recording and a 1-click **Test** button.

### Fixed
* **Zero-Warning Release Hygiene (`media_convert.rs`, `net_bond.rs`):** Gated test-only helpers (`build_universal_ffmpeg_attempts`, `pick_bonded_ip_for_lane`) with `#[cfg(test)]` so both `cargo test --workspace` and `cargo build --release --workspace` compile with **0 warnings** under `RUSTFLAGS="-D warnings"`.

## [12.4.0] — 2026-12-25
### Fixed — Size-First TS → MP4 Optimization + Quality-First Override
* **Size-First Dynamic Bitrate Capping (`crates/hyperpull-core/src/media_convert.rs`):** Eliminated TS → MP4 bloat (where unconstrained `CQ 24` VBR could double low-bitrate HLS `.ts` streams) by computing source bitrate from file size + duration and enforcing a dynamic NVENC `-maxrate`/`-bufsize` ceiling (`~72%` on Size-First `CQ 29`, `~58%` on Max Compact `CQ 33`) with `-preset p6 -multipass qres -bf 3 -b_ref_mode middle -rc-lookahead 20` and `96k` AAC.
* **Cross-Container Bloat Guard:** Extended `should_discard_bloated_encode` across `.ts`/`.mkv`/`.flv` → `.mp4` (96% threshold) with automatic lossless `.ts` → `.mp4` remux fallback so Size-First outputs are always smaller than the source.
* **Quality-First Override Toggle (`quality_first`):** Added a **Quality First** preset (`CQ 20`) and explicit **Prioritize Quality over Size** toggle in Media Converter that removes the bitrate cap, upgrades audio to `192k` AAC / `160k` Opus / `256k` MP3, and disables the bloat guard whenever archival quality is preferred.

### Added — Flagship Engine & Studio Upgrades
* **Instagram & Social Gallery Studio (`crates/hyperpull-core/src/social_studio.rs`, `Ctrl+G`):** Inspects Instagram Reels, Posts, Multi-Slide Carousels, Stories, Highlights, HD Profile Avatars, X/Twitter, TikTok, Reddit, and Pinterest via a 3-tier cascade (`gallery-dl` → `yt-dlp` → Native OpenGraph/JSON) with humanized per-slide rate-limit jitter, `caption.txt` archiving, and 1-click **Send to Music Studio** handoff.
* **Mid-Download Live Media Preview (`GET /api/v1/downloads/{id}/stream`, `POST /api/v1/downloads/{id}/sequential`):** Adds **▶ Preview** and **Seq** buttons directly on active media transfers, streaming partial downloads into an embedded HTML5 video/audio player via authenticated localhost HTTP `Range` requests.
* **Multi-NIC Network Bonding (`crates/hyperpull-core/src/net_bond.rs`, `engine.rs`):** Zero-dependency Win32 `iphlpapi::GetIpAddrTable` adapter discovery and round-robin `.local_address()` socket pooling so HTTP/1.1 downloads aggregate Ethernet + Wi-Fi + USB 5G tethering simultaneously.
* **DPAPI Debrid Vault & Opt-In Local MCP Server (`crates/hyperpull-core/src/debrid_mcp.rs`, `db.rs`):** Stores Real-Debrid, AllDebrid, and TorBox API tokens encrypted with Windows DPAPI to unrestrict hoster links into 64-lane HTTPS downloads, plus an opt-in localhost **MCP 2024-11-05 JSON-RPC 2.0 server** (`POST /mcp`) exposing 5 tools for VS Code, Claude Desktop, and Ollama agents.

## [12.3.0] — 2026-12-25
### Added — Music Studio v2 Power Pack
* **Zero-Reencode Lossless Cut & Tag Mode (`-c:a copy`):** Instant (<0.2s) lossless trim + album poster & ID3v2.3/MP4/FLAC metadata update whenever **Lossless Copy** is enabled on matching containers (`MP3`, `M4A`/`M4R`, `FLAC`, `WAV`, `OGG`, `Opus`), with automatic re-encode fallback if needed.
* **Interactive Draggable Dual-Handle Zoom Waveform + Cut-Middle + Auto-Chorus 30s Hook Finder:**
  * Upgraded waveform extraction to **240 bars** with pointer-draggable **IN** (cream) and **OUT** (amber) handles, **1× / 2× / 4× / 8×** zoom + scroll-wheel zoom + pan slider.
  * Added **Keep** vs **Cut Middle** mode (removes the highlighted middle section and smoothly crossfades/joins outer segments via FFmpeg `filter_complex`).
  * Added pure-Rust **Auto-Chorus 30s Hook Finder** (`find_best_chorus_window`) that locates the loudest sustained 30-second chorus/drop in 0ms on probe.
* **Open-Source LRCLIB Synced Lyrics (`.lrc` & Embedded):** Zero-API-key `GET /api/v1/audio/lyrics/search` client pulling millisecond-timestamped `[mm:ss.xx]` lyrics from `lrclib.net`, embedding into tags, and optionally saving a matching `.lrc` sidecar file beside exported tracks.
* **Pitch-Safe Speed (`0.50×–2.00×`), Key (`±12 st`) & Hall Reverb FX:** Independent FFmpeg `asetrate` + `aresample` + chained `atempo` + `aecho` hall reverb with 1-click **Slowed + Reverb**, **Nightcore**, and **1.0× Reset** presets, plus live preview playback speed sync.
* **1-Click QR Code Send-to-Phone (Zero USB Cable):** On-demand read-only local Wi-Fi transfer server (`POST /api/v1/audio/share` → `/dl/{id}`, 30-minute auto-expiring links) rendering an ISO 18004 SVG QR code via HyperPull's pure-Rust QR engine so any exported ringtone or track downloads straight to Android/iPhone over Wi-Fi.

## [12.2.4] — 2026-12-25
### Fixed & Improved
* **Disguised HLS / MPEG-TS Anti-Leech Auto-Strip & Recovery (`crates/hyperpull-core/src/stream_hls.rs`, `media_convert.rs`):**
  * Automatically strips fake 1×1 `BMP` / `PNG` / `JPEG` / `GIF` headers prepended to HLS segments by anti-leech CDNs (`strip_disguised_hls_segment_prefix`) during both VOD and Live DVR downloads so streams remux cleanly to `.mp4` on the first pass.
  * Automatically detects already-downloaded disguised `.ts` files (`is_disguised_mpegts_file`, preventing FFmpeg's `bmp_pipe` 1×1 misdetection) and forces `-f mpegts -fflags +genpts+discardcorrupt -err_detect ignore_err` with safe video/audio stream mapping (`-map 0:v:0? -map 0:a:0? -sn -dn`) in duration probing, `convert_ts_to_mp4`, and Media Converter.
* **Real FFmpeg Error Capture & Activity Log Recording (`crates/hyperpull-core/src/media_convert.rs`, `main.rs`):**
  * Replaced `.stderr(Stdio::null())` in `convert_local_media` with a bounded async `stderr` reader and `summarize_convert_stderr()` so any conversion failure displays the exact FFmpeg root cause instead of a generic error.
  * Wired Media Converter completions, cancellations, and failures directly into **Live Engine Activity & Event Log** (`CONVERTER` category, visible under **Errors** and **OK** filters).
* **Evergreen Hero Banner (`docs/screenshots/hero-banner.png`):** Removed hardcoded `v12.1.1` version text and updated the status pill to `CI Verified · 0 Warnings` so GitHub showcase artwork never goes stale across releases.

## [12.2.3] — 2026-12-25
### Added & Improved
* **Media Converter Pause / Resume / Cancel Controls (`crates/hyperpull-core/src/media_convert.rs`, `main.rs`, `ui/index.html`):**
  * Added per-job **Pause / Resume** (suspends/resumes live `ffmpeg.exe` via `ntdll.dll` `NtSuspendProcess`/`NtResumeProcess` resolved safely at runtime through `kernel32`, freeing GPU/CPU load without losing progress, and holds paused queued jobs without consuming a GPU slot) and instant **Cancel** (kills active FFmpeg and deletes partial `.hpconv.*` temp files).
  * Added queue-wide **Pause All**, **Resume All**, and **Cancel All** controls in the Encoding Queue header, plus automatic FFmpeg cleanup on app shutdown.
* **RTX Zero-Copy CUDA Acceleration & 3-Slot Parallel NVENC (`crates/hyperpull-core/src/media_convert.rs`, `main.rs`):**
  * Upgraded `hevc_nvenc` and `h264_nvenc` to a zero-copy VRAM pipeline (`-hwaccel cuda -hwaccel_output_format cuda` + `scale_cuda=-2:<h>:format=nv12` + `-spatial-aq 1 -temporal-aq 1`) with automatic hybrid NVENC & CPU fallbacks for exotic pixel formats.
  * Added CUDA NVDEC hardware decode + `scale_cuda` assist for CPU encoders (`libsvtav1`, `libvpx-vp9` with `-cpu-used 2`, `mpeg4`, and `gif`) and increased converter concurrency to **3 parallel GPU/FFmpeg slots**.
* **Multi-Mirror Speed Benchmark Fallback (`crates/hyperpull-core/src/benchmark.rs`):** Automatically falls back across **Cloudflare → Hetzner Ashburn → OVH Proof** when repeated runs trigger `HTTP 429 Too Many Requests` or `503`.
* **HLS Build Hygiene (`crates/hyperpull-core/src/stream_hls.rs`):** Baked in the `Arc::clone(&done_bytes)` closure ownership fix.

## [12.2.2] — 2026-12-25
### Fixed
* **Instant Lossless HLS → MP4 Remux & Real Telemetry (`crates/hyperpull-core/src/stream_hls.rs`):** Switched HLS stream finalization from slow full re-encoding to an instant lossless `-c copy` MP4 remux, replaced segment-count `total_bytes` reporting with real byte projection (`estimate_hls_total_bytes`) so transfers never display `1.53 KB / 784.00 B`, and added RAII `active_sockets` tracking so live thread counts display accurately during parallel segment capture.
* **FFmpeg Hang & Corrupt-Timestamp Guard (`crates/hyperpull-core/src/media_convert.rs`):** Detached `stdin`/`stdout`/`stderr` (`Stdio::null()`) and added `-fflags +genpts+discardcorrupt -err_detect ignore_err` across all `convert_ts_to_mp4` stages so malformed HLS timestamps or stderr pipe buffers can never stall post-processing.
* **Live Post-Download Stage Badges (`ui/index.html`):** Active rows in `Probing`, `Extracting`, `Muxing`, `Compressing MP4`, or `Verifying` now show their live phase badge (e.g. `MUXING` / `VERIFYING`) and detail message instead of appearing frozen at `100.0% · 0 KB/s · 0 threads`.
* **Media Converter Form Alignment (`ui/index.html`):** Bottom-aligned `.row2` / `.row3` form grids (`align-items: end`) and shortened `Target Format` and `Auto (Best)` labels to eliminate vertical dropdown stagger and clipped dropdown text.
* **Audio Studio Link Fetcher Compile Fix (`crates/hyperpull-core/src/main.rs`):** Fixed `AppSettings::ytdlp_cookies_browser` field lookup inside `audio_studio_fetch_url`.

## [12.2.1] — 2026-12-25
### Fixed & Added
* **Fixed Audio Export Failure (`libmp3lame` 96 kHz error):** Added codec-aware sample-rate clamping (`clamp_sample_rate_for_format`) in `audio_studio.rs` and auto-synced `#audioSampleRate` in `ui/index.html` (MP3/M4R/M4A/Opus/OGG capped cleanly at `48 kHz`; `96 kHz` enabled for FLAC/WAV), plus `summarize_ffmpeg_error()` and compact scrollable `.toast` bounds.
* **Choose From Local PC (`Browse…`) or Any Link (`From Link`):** Added a native Windows File Explorer picker (`POST /api/v1/audio/browse` via Win32 `comdlg32::GetOpenFileNameW`) and a direct URL/YouTube/SoundCloud audio fetcher (`POST /api/v1/audio/fetch-url`) straight inside **Music & Ringtone Studio**.
* **Swiss-Grid Layout Polish (`ui/index.html`):** Fixed wrapped `Bass Trim` / `Treble Trim` labels via `.field-hdr`, eliminated right-pane horizontal overflow & clipped `Lyricist` input by enforcing `minmax(0, 1fr)` / `min-width: 0` / `overflow-x: hidden`, grouped the 3 ringtone presets cleanly into a 3-column row, and moved `Set In` / `Set Out` directly into the waveform audition toolbar.

## [12.2.0] — 2026-12-25
### Added
* **Music & Ringtone Studio (`crates/hyperpull-core/src/audio_studio.rs`, `main.rs`, `ui/index.html` — `Ctrl+M`):**
  * **Audio Cutter & Ringtone Maker:** Interactive 120-bar archival waveform player with HTTP `Range`-capable local audition streaming, Start/End trim controls, Fade-In/Fade-Out, and 1-click ringtone presets (`30s Ringtone`, `40s iPhone .m4r`, Android `.ogg`/`.mp3`/`.m4a`/`.opus`, lossless `.flac`/`.wav`).
  * **Open-Source FFmpeg DSP Enhancement:** 6 mastering presets (**Studio Master EBU R128**, **Loud Ringtone -11 LUFS**, **Vocal Clarity**, **Deep Bass Punch**, **Restore/Denoise + Declick**, **Original Clean**) plus custom Bass/Treble dB sliders, FFT Denoise, Loudness Normalization, Stereo Widening, and `44.1 / 48 / 96 kHz` output.
  * **Album Poster & Full Song Credits Editor:** Embeds cover art (`-disposition:v:0 attached_pic` for MP3 ID3v2.3, M4A, M4R, FLAC) plus **Title, Singers/Artists, Composer(s), Musicians/Instruments, Lyricist, Album, Year, Genre, Track #, Publisher, Lyrics, and Comment**.
  * **Open-Source Metadata & Poster Scraper:** Queries **MusicBrainz (CC0)** (including `artist-rels` & `work-rels` for composers, musicians, lyricists, and vocalists), **Cover Art Archive**, and **iTunes Public Catalog** (high-res `600×600` poster upgrade) with zero API keys required.
* **Installer & Private CI Sync:** Bundled the WinForms `ReferenceEquals` font-disposal fix in `installer/HyperPullInstaller.cs`, private-to-public release workflow (`.github/workflows/release.yml`), and `cargo-audit` CVE workflow (`.github/workflows/codeql.yml`).

## [12.1.1] — 2026-12-24
### Security & Hardening
* **Least-Privilege CI/CD & CodeQL Scanning (`.github/workflows/release.yml`, `.github/workflows/codeql.yml`):** Locked default workflow permissions to `contents: read`, disabled persisted git credentials (`persist-credentials: false`), isolated `contents: write` strictly to the tag-only `publish-release` job, added `concurrency` cancellation, and enabled automated GitHub CodeQL analysis (`javascript-typescript` & `actions`).
* **SSE DNS-Rebinding Guard (`crates/hyperpull-core/src/main.rs`):** Enforced strict `Host: 127.0.0.1:49217` validation on `/api/v1/events` matching all other local API routes.
* **Extension `postMessage` & URL Validation (`extension/`, `extension-firefox/`):** Restricted `stream_bridge.js` `postMessage` target origin to `location.origin` and validated `HLS_PLAYLIST_CAPTURED` URLs/variants in `background.js` (HTTP/HTTPS only, non-loopback, capped at 12 variants).
* **Installer Canonical Zip-Slip & Binary-Planting Guard (`installer/HyperPullInstaller.cs`):** Added canonical `Path.GetFullPath` containment checks in `ExtractEmbeddedZip()` and explicit `%LOCALAPPDATA%\Microsoft\WindowsApps\winget.exe` resolution via `ResolveWingetExe()`.

## [12.1.0] — 2026-12-24
### Added & Fixed
* **IDM-Grade Universal HLS / DASH Stream Capture (`extension/stream_bridge.js`, `frame_scanner.js`, `background.js`, `content.js`, `engine.rs`, `stream_hls.rs`):**
  * Added `stream_bridge.js` (`world: "MAIN"`, `all_frames: true`, `document_start`) to capture `#EXTM3U` and `<MPD` manifests across cross-origin embedded players even when URLs are disguised as `.txt`/`.png`/extensionless with `text/plain` or `application/octet-stream`.
  * Parses `#EXT-X-STREAM-INF` resolutions/bitrates (`1080p HD · 2590 kbps`, `720p HD`, `480p`) and `#EXTINF:` total duration (`2h 10m`), exposes both **MP4 (remuxed)** and **TS (native)** download options, and suppresses/purges individual `MP2T` / `.ts` / `.m4s` segment chunk spam.
  * Added magic-byte `#EXTM3U` / `<MPD` detection in `engine.rs` and native `.ts` output support in `stream_hls.rs`.
* **Universal All-Video & Audio Format Converter (`media_convert.rs`, `main.rs`, `ui/index.html`):**
  * Convert between **12 video containers** (`MP4`, `MKV`, `WebM`, `MOV`, `AVI`, `TS`, `FLV`, `WMV`, `M4V`, `OGV`, `3GP`, `GIF`) and **6 audio formats** (`MP3`, `FLAC`, `WAV`, `M4A`, `Opus`, `OGG`) with selectable codec (`Auto`, `Lossless Stream Copy`, `H.265 NVENC`, `H.264 NVENC`, `AV1`, `VP9`, `MPEG-4`), live CRF/CQ slider (`14–36`), resolution scaling (`4K` down to `480p`), and **live FFmpeg percentage progress bars** with real-time speed (`4.2x`) and ETA telemetry streamed via `-progress pipe:1`.

## [12.0.4] — 2026-12-24
### Added & Fixed
* **Auto-Clean `hp_*.f*` yt-dlp Temp Fragments (`crates/hyperpull-core/src/extractor.rs`, `storage.rs`):** Automatically removes temporary `hp_<id>.f*` fragments on cancel, pause, yt-dlp error, and after final merge/rename; added `hp_*.f*` and `*.hpconv.*` detection to **Storage & Cleanup** orphan reclamation.
* **Hide Internal Temp Files from Media Converter (`crates/hyperpull-core/src/media_convert.rs`):** Filtered `hp_*.f*`, `*.hpconv.*`, `*.v_part.*`, and `*.a_part.*` out of local media scans so interrupted fragments never clutter the converter list.
* **Smart Bloat Guard (`media_convert.rs`, `main.rs`, `ui/index.html`):** Added **`Keep smaller original if encode is larger`** (enabled by default for `hevc_compact`, `hevc_ultra`, and `h264_compat`) to automatically discard bloated re-encodes and preserve the smaller original file without deleting the source.

## [12.0.3] — 2026-12-24
### Fixed
* **YouTube / Video Title Slash-Truncation Fix (`crates/hyperpull-core/src/security.rs`, `engine.rs`, `extractor.rs`):** Fixed titles containing `/` or `\` (e.g., `"Highlights 2026/27"`) being truncated to `"27.mkv"` by `Path::file_name()` inside `safe_destination_path()`. `sanitize_filename_stem()` now maps `/` and `\` to `-` and is applied across `download_cached_stream_pair`, `download_via_extractor`, and HTML/page-title filename derivation (backed by new unit test `test_video_title_with_slash_preserves_full_filename`).
* **Missing Primary CTA in Portable Installer (`installer/HyperPullInstaller.cs`):** Fixed `LayoutAllControls()` checking `_btnPrimary.Visible` (which WinForms returns as `false` before `Form.Show()`) by gating footer layout on `!_uninstallDone` and asserting minimum CTA dimensions inside `RunGeometricAudit()`.
* **Surgical UI Layout Polish (`ui/index.html`, `extension/`, `extension-firefox/`):** Widened navigation rail (`256px`) so `Settings & Extensions [Ctrl+,]` renders unclipped, added custom dark scrollbars & checkboxes across the dashboard and extension popovers, enforced `>= 8px` gaps / `20px` outer padding, and eliminated all remaining Tailwind hexes (`#f87171`, `#94a3b8`, `#065f46`, `#7f1d1d`, `#10b981`, `#1e293b`).

## [12.0.2] — 2026-12-24
### Changed & Fixed
* **Design System Contract Compliance Pass (`ui/index.html`, `ui/design-system.html`, `extension/`, `extension-firefox/`):**
  * Switched all Cerulean Blue (`#0093A5`) and English Red (`#D96629`) buttons across the desktop dashboard, Design System Catalog, and Chrome/Firefox companion extensions to bold Sulphur Yellow (`#F8F2C8`) ink (zero black/dark text on primary CTAs).
  * Updated dark-mode secondary muted ink to Nile Blue at 75% opacity (`rgba(188, 228, 229, 0.75)`), standardized input wells to `#0A1C3D`, and eliminated pure `#ffffff` (`.qr-box` now uses Warm Paper `#F7F5EE`).
  * Replaced fixed pixel `height` declarations on headers, footers, buttons, keycaps, pills, badges, and inputs with `min-height`, `line-height: 1.45`, generous padding (`8px 16px` buttons), and `white-space: nowrap` to guarantee zero ascender/descender slicing or button clipping at 125%–150% Windows DPI.
* **DPI-Safe Portable Installer v2 & Automated QA Suite (`installer/HyperPullInstaller.cs`, `installer/installer-preview.html`, `scripts/verify_layout_qa.js`):**
  * Bundled the completely rebuilt Per-Monitor DPI v2 (`760×560` logical minimum) borderless archival-flat installer featuring dynamic content-measured sizing, live 4-row CLI Dependency Provisioner (`FFmpeg`, `yt-dlp`, `aria2c`), restrained Completion Card, inline Safe Uninstall & Data Retention sheet, built-in `Ctrl+Shift+D` stress harness, `--qa-audit` CLI gate, and DOM/WCAG layout verifier (`scripts/verify_layout_qa.js`).

## [12.0.1] — 2026-12-24
### Fixed
* **Browser Native Messaging Auto-Reconciliation (`crates/hyperpull-core/src/main.rs`, `tray/HyperPullTray.cs`, `installer/HyperPullInstaller.cs`):** Added `sync_native_messaging_on_startup()` so `hyperpull-core.exe` automatically re-registers Chrome, Edge, Brave, and Firefox Native Messaging manifests pointing to the active version's `Runtime\v12.0.1\hyperpull-host.exe` on every launch, and added `HyperPull.exe --prepare-runtime` during installation—permanently fixing `Error: Specified native messaging host not found.` across upgrades.
* **Blank Empty-Queue Canvas & Settings Save Fix (`ui/index.html`):** Restored the 5 missing top-level UI state declarations (`searchQuery`, `sortMode`, `knownJobStatus`, `soundsEnabled`, `smartConfig`) so the Swiss-grid empty drop canvas and live transfers render immediately, and reconciled all 5 Settings/Studio DOM IDs (`setDeleteAfterExtract`, `routingList`, `hostStatesList`, `rpcUrlCode`, `rzipUrl`) so opening and saving Settings never throws a null-element error.
* **Windows Keycap Typography Polish (`ui/index.html`):** Replaced overlapping `⌘` glyphs with crisp Windows-native `Ctrl+N` / `Ctrl+K` / `Ctrl+2..9` / `Ctrl+,` badges with `white-space: nowrap`.

## [12.0.0] — 2026-12-24
### Added
* **Shareable Portable Installer & Uninstaller (`installer/HyperPullInstaller.cs`, `Build_Portable_Installer.cmd`):** Single-file zero-UAC Windows GUI installer (`HyperPull_Portable_Setup_v12.0.1.exe`) that embeds `HyperPull.exe` + Chrome/Firefox extensions, auto-installs optional CLI dependencies (`FFmpeg`, `yt-dlp`, `aria2c`) via `winget`, creates Desktop/Start Menu shortcuts, registers Native Messaging & Windows Apps Uninstaller, and supports `--uninstall`.
* **Complete GitHub Repository Documentation Suite:** Added `docs/ARCHITECTURE.md`, `docs/HOW_TO_USE.md`, `docs/DEPENDENCIES.md`, `docs/BUILD_AND_RELEASE.md`, `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, and `.github/` issue & PR templates.

### Fixed
* **Browser Extension Runtime Fixes (`extension/` & `extension-firefox/`):**
  * Fixed undefined `API_BASE` reference (`ENGINE_BASE`) in `background.js` `GET_DESKTOP_STATUS` and `OPEN_DESKTOP_DASHBOARD`.
  * Wired popover **Intercept** checkbox (`hpInterceptEnabled`) directly into `chrome.downloads.onCreated` and enabled `Send Selected → Studio` with asset checkboxes.
  * Consolidated `HP_SHOW_TOAST` inside the main `isExtAlive()`-guarded listener in `content.js`, completed flat Deep Indigo styling for the in-page dropdown menu (removing leftover blur/shadows/purple), added a 1-click **Ignore this domain** button in the floating pill menu, and wired 2-second Cossack Green confirmation toasts on right-click context menu clicks.
* **GitHub Privacy & Secret-Scanner Hygiene:** Replaced local drive path placeholders and test fixture strings, strengthened `.gitignore`, and updated `.github/workflows/release.yml` to publish `HyperPull_Portable_Setup_v12.0.1.exe`.

## [11.6.0] — 2026-12-23
* Fixed sidebar header clipping via `flex-shrink: 0`, standardized all keycaps (`⌘N`/`⌘K`/`⌘,`), added bespoke `16×16`/`20×20` SVGs, 3-step Quick Setup sheet, searchable 7-category Settings Hub, `360×480` extension popover, and `/design-system` Component Catalog.

## [11.5.0] — 2026-12-23
* Unified 3-zone `StudioShell` across LinkGrabber, H.265/NVENC Converter, Site Grabber, Transfer Analytics, and Storage & Cleanup with resizable `320px` splitters and inline Cross-Studio Pipeline chips.

## [11.4.0] — 2026-12-23
* Refactored Left Navigation Rail into 3 scannable tiers with `More Tools` popover, Deep Indigo `⌘K` fuzzy Command & Studio Launcher, and `HYPERPULL_LAUNCHER_DIR` helper discovery.

## [11.3.0] — 2026-12-23
* Added Smart Batch URL/Checksum Modal, Expandable Torrent File-Tree, 7×24 Paintable Bandwidth Matrix, 60fps Windowed Virtualization (2,500+ rows) with GPU `scaleX()` patching, WCAG ARIA grid/roving tabindex, and 320px System-Tray Mini-Widget.

## [11.2.0] — 2026-12-23
* Complete Swiss-Grid Archival UI overhaul (Light & Dark archival palettes, Top Telemetry Bar with dual-series SVG sparkline, high-density hover-action rows, Slide-Out Inspector Drawer with 64-block segment grid).

## [11.1.1] — 2026-12-23
* Hardened security audit (9 fixes across hooks, preview allowlist, DOM XSS, CSP/Origin headers, FTP CRLF, aria2c flags, archive symlinks, converter allowlist, and LAN token TTL), single-EXE packaging (`RuntimeExtractor`), and explicit `[ON]`/`[OFF]` System Tray toggles.
