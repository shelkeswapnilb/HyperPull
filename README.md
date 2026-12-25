<div align="center">

<img src="docs/screenshots/hero-banner.png" alt="HyperPull v12.6.0 — Universal Turbo Download Studio" width="100%" />

<br />

[![Latest Release](https://img.shields.io/github/v/release/shelkeswapnilb/HyperPull?style=flat-square&color=0093A5&label=Release)](https://github.com/shelkeswapnilb/HyperPull/releases/latest)
[![Windows CI & Release](https://img.shields.io/badge/Windows%20CI-Verified%20%C2%B7%2012--Case%20DPI%20QA-437742?style=flat-square)](https://github.com/shelkeswapnilb/HyperPull/releases/latest)
[![CodeQL & Cargo Audit](https://img.shields.io/badge/Security-CodeQL%20v4%20%2B%20Cargo%20Audit-00978D?style=flat-square)](SECURITY.md)
[![Platform](https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-12354E?style=flat-square)](#installation--quick-start)
[![Tests](https://img.shields.io/badge/Automated%20Tests-150%20Passing%20%C2%B7%200%20Warnings-437742?style=flat-square)](CHANGELOG.md)

<p>
  <a href="#why-hyperpull-exists">Why HyperPull</a> &nbsp;·&nbsp;
  <a href="#product-screenshots">Screenshots</a> &nbsp;·&nbsp;
  <a href="#standout-features">Standout Features</a> &nbsp;·&nbsp;
  <a href="#system-architecture">Architecture</a> &nbsp;·&nbsp;
  <a href="#technology-stack--tools">Tech Stack</a> &nbsp;·&nbsp;
  <a href="#installation--quick-start">Installation</a> &nbsp;·&nbsp;
  <a href="#documentation">Documentation</a>
</p>

</div>

---

## Why HyperPull Exists

Modern downloading on Windows is fragmented across three flawed categories:

| Approach | Everyday Limitation | How HyperPull Solves It |
|---|---|---|
| **Built-in Browser Downloaders** | Single TCP stream, frequent stalls on large ISOs/archives, no HLS/DASH stream assembly, weak resume integrity | Up to **64 parallel work-stealing HTTP/1.1 & HTTP/2 lanes**, 512 KB coalesced disk writes, ETag-guarded resume, and live SHA-256 verification |
| **Legacy Desktop Managers** | Dated Win32 chrome, paid licenses, adware installers, administrator UAC prompts, no modern GPU media transcoding | **Zero-UAC single-EXE delivery (~9.7 MB)**, borderless Per-Monitor DPI v2 installer, Sanzo Wada Swiss-grid UI, and built-in **NVENC all-format media converter** |
| **Standalone CLI Tools** (`yt-dlp`, `ffmpeg`, `aria2c`) | Powerful but disconnected—requires memorizing flags, manually copying browser cookies, and cleaning orphaned fragments | Unified local studio with **MV3 browser companions**, DPAPI-encrypted cookie sync, live `-progress pipe:1` telemetry, and automatic temp fragment cleanup |

HyperPull unifies **multi-lane file acceleration**, **embedded HLS/DASH stream capture**, **GPU hardware media conversion**, and **local-first security** into a single portable Windows desktop studio.

---

## Product Screenshots

> All screenshots below are captured with generic public demo media and sanitized paths—zero telemetry or personal data ever leaves your machine.

### 1. Live Multi-Lane Transfer Dashboard & 64-Block Segment Inspector
<img src="docs/screenshots/dashboard-live.png" alt="HyperPull Live Multi-Lane Transfer Dashboard and 64-Block Inspector" width="100%" />

### 2. Universal All-Format Media Converter Studio (`Ctrl+3`)
<img src="docs/screenshots/media-converter.png" alt="HyperPull Universal All-Format Media Converter Studio with NVENC and Live Progress" width="100%" />

### 3. Zero-UAC Borderless Portable Installer (Per-Monitor DPI v2)
<div align="center">
  <img src="docs/screenshots/portable-installer.png" alt="HyperPull Borderless High-DPI Portable Installer" width="82%" />
</div>

---

## Standout Features

### High-Throughput Rust Engine (`hyperpull-core`)
* **64-Lane Work-Stealing Turbo-TCP:** Dynamically splits slow segments across parallel sockets with automatic HTTP/2 fallback when hosts throttle HTTP/1.1.
* **Protocol Coverage:** HTTP/1.1, HTTP/2, FTP/FTPS, WebDAV, Metalink v3/v4 mirror pooling, BitTorrent/Magnet (via `aria2c`), HLS (including AES-128 encrypted VOD + Live DVR), and MPEG-DASH.
* **Smart File Hygiene:** Sanitizes titles with slashes/special characters (preserving full video names), auto-routes downloads by wildcard/MIME rules, verifies SHA-256/MD5/SHA-1 manifests, and automatically cleans orphaned `hp_*.f*` / `.part` / `.hpconv.*` fragments.

### Universal Browser Stream Capture (Chrome, Edge, Brave & Firefox MV3)
* **Cross-Frame `MAIN`-World Stream Bridge (`stream_bridge.js`):** Captures `#EXTM3U` and `<MPD` playlists across nested iframes—even when servers disguise manifests as `.txt`, `.png`, or `text/plain`.
* **Variant & Duration Parsing:** Extracts resolution (`1080p HD`, `720p`, `480p`), bitrate (`kbps`), and total duration directly from `#EXT-X-STREAM-INF` / `#EXTINF`, exposing both **MP4 (lossless remux)** and **TS (native)** options while suppressing individual `MP2T` chunk spam.
* **Sub-Millisecond Native Messaging (`hyperpull-host.exe`):** Zero-overhead stdio-to-loopback bridge auto-reconciled on every engine boot.

### Universal All-Format GPU Media Converter (`Ctrl+3`)
* **12 Video & 6 Audio Target Formats:** Convert between `MP4`, `MKV`, `WebM`, `MOV`, `AVI`, `TS`, `FLV`, `WMV`, `M4V`, `OGV`, `3GP`, palette-optimized `GIF`, plus `MP3`, `FLAC`, `WAV`, `M4A`, `Opus`, and `OGG`.
* **Hardware Acceleration + Lossless Remux:** Automatic NVIDIA **NVENC** (`hevc_nvenc`, `h264_nvenc`, `av1_nvenc`) with seamless CPU fallback (`libx265`, `libx264`, `libsvtav1`, `libvpx-vp9`), plus **Lossless Stream Copy** for instant container swaps.
* **Live FFmpeg Telemetry & Bloat Guard:** Streams real-time `%`, speed (`4.6x`), and ETA via `-progress pipe:1`, and automatically discards bloated re-encodes when **`Keep smaller original if encode is larger`** is enabled.

### Music & Ringtone Studio (`Ctrl+M`)
* **Waveform Cutter & Ringtone Maker:** Cut any downloaded song or video with interactive 120-bar waveform auditioning, Fade-In/Fade-Out, and 1-click **30s Android (`.mp3`/`.ogg`)** & **40s iPhone (`.m4r`)** ringtone presets.
* **Studio DSP Quality Enhancer:** Open-source FFmpeg mastering presets (**Studio Master EBU R128**, **Loud Ringtone `-11 LUFS`**, **Vocal Clarity**, **Deep Bass Punch**, **Denoise & Restore**) plus Bass/Treble sliders, FFT Denoise, and Stereo Widening.
* **Open-Source Poster, Song Credits & LRCLIB Synced Lyrics:** Scrapes **MusicBrainz (CC0)**, **Cover Art Archive**, **iTunes Catalog**, and **LRCLIB** (`.lrc` timestamped synced lyrics + sidecar export) to auto-fill and embed album posters, singers, composers, musicians, lyricists, and lyrics directly into ID3v2.3 / MP4 / FLAC tags.

### Productivity Studios & Archival Sanzo Wada UI
* **Unified `Ctrl+K` Command Palette & 60 FPS Virtualized Queue:** Smoothly handles `2,500+` transfer rows across Dark Mode (Deep Indigo `#051230` / Dark Tyrian `#12354E`) and Light Mode (Warm Paper `#F7F5EE`).
* **Built-In Studios:** LinkGrabber (wildcard sequences, IDM `.ef2` & cURL import), Remote ZIP selective extractor, Site Grabber crawler, 7×24 Paintable Bandwidth Scheduler, RSS/Atom auto-downloader, Storage & Duplicate Scanner, and LAN Mobile QR Remote.

### Defense-in-Depth Local-First Security
* **Loopback Isolation:** Binds strictly to `127.0.0.1:49217` with a 256-bit CSPRNG `Bearer` session token verified in constant time (`subtle::ConstantTimeEq`), strict `Host` & `Origin` guards (DNS-rebinding protection), and CSP (`frame-ancestors 'none'`).
* **Windows DPAPI Credential & Cookie Vault:** Encrypts saved site logins, archive passwords, and synced cookies using Windows DPAPI tied to your local Windows account—zero plaintext secrets on disk.
* **Hardened Input & File Guards:** SSRF IP validator, Zip-Slip canonical containment, `cmd.exe` hook metacharacter stripping, and FTP CRLF / `aria2c` flag-injection blocks.

---

## System Architecture

```mermaid
flowchart LR
    subgraph Browser["Browser Companion (Chrome / Edge / Brave / Firefox MV3)"]
        SB["stream_bridge.js\n(MAIN world, all_frames)"] --> FS["frame_scanner.js\n& content.js"]
        FS --> BG["background.js\n(Variant Parser & Sniffer)"]
    end

    subgraph Bridge["Native IPC"]
        HOST["hyperpull-host.exe\n(<0.5ms stdio → TCP)"]
    end

    subgraph Desktop["Single Portable Executable (HyperPull.exe · C# 5.0)"]
        TRAY["System Tray, Shortcuts\n& 320px Mini-Widget"]
        UI["Sanzo Wada Swiss-Grid UI\n(Chromium --app · Virtualized 60fps)"]
    end

    subgraph Core["Rust Engine (hyperpull-core.exe · 127.0.0.1:49217)"]
        API["Axum REST + SSE + JSON-RPC\n(CSPRNG Bearer + Host/Origin Guard)"]
        ENG["Tokio 64-Lane Turbo-TCP\nHTTP/1.1 · HTTP/2 · HLS · DASH · FTP"]
        CONV["Universal Media Converter\n(FFmpeg -progress pipe:1 · NVENC)"]
        STORE["SQLite WAL + Windows DPAPI Vault"]
        API --> ENG
        API --> CONV
        API --> STORE
    end

    subgraph CLIs["Optional Local CLIs (Auto-Discovered / winget)"]
        EXT["FFmpeg · yt-dlp · aria2c"]
    end

    BG <-->|"Native Messaging"| HOST
    HOST -->|"Bearer Auth"| API
    TRAY -->|"Job Object Guard"| API
    UI <-->|"REST + Live SSE"| API
    ENG --> EXT
    CONV --> EXT
```

---

## Technology Stack & Tools

| Layer | Technologies & Tools | Purpose |
|---|---|---|
| **Core Engine & CLI** | **Rust** (2021 edition), `tokio`, `axum`, `reqwest` (`rustls-tls`), `rusqlite` (bundled WAL), `sha2`, `subtle` | 64-lane async downloader, HLS/DASH/FTP/WebDAV/Metalink/Remote-ZIP engine, REST/SSE/JSON-RPC API, `hyperpull-cli` |
| **Desktop Shell & Installer** | **C# 5.0** (`.NET Framework 4.x` `csc.exe`, zero external runtime), Per-Monitor DPI v2 WinForms | Single self-contained `HyperPull.exe` (~9.4 MB) & borderless `760×560` Portable Installer (~9.7 MB) with `--qa-audit` |
| **Frontend & Extensions** | **Vanilla HTML5 / CSS3 / ES2022**, **Manifest V3** (Chrome, Edge, Brave, Firefox) | Zero-framework virtualized UI styled with Sanzo Wada (*Haishoku Sōkan*) tokens + cross-frame media sniffer |
| **Optional Media CLIs** | **FFmpeg** (NVENC / x265 / AV1 / VP9), **yt-dlp**, **aria2c** | All-format GPU/CPU media conversion, 1,000+ site extraction, BitTorrent/Magnet |
| **CI/CD & Security QA** | **GitHub Actions**, `cargo test` (`-D warnings`), `--qa-audit` (12-case DPI matrix), **CodeQL v4**, **`cargo-audit`**, **Dependabot**, **SHA256SUMS.txt** | Automated builds, 109 unit/E2E tests, zero-clipping checks, static code scanning, and CVE monitoring |

---

## Installation & Quick Start

### Option 1 — Portable Installer (Recommended · Zero Administrator Rights)
1. Download **`HyperPull_Portable_Setup_v12.6.0.exe`** from the [**Latest GitHub Release**](https://github.com/shelkeswapnilb/HyperPull/releases/latest).
2. *(Optional)* Verify the download integrity against **`SHA256SUMS.txt`** in PowerShell:
   ```powershell
   Get-FileHash .\HyperPull_Portable_Setup_v12.6.0.exe -Algorithm SHA256
   ```
3. Run the installer—it installs into `%LOCALAPPDATA%\HyperPull\App` with Desktop/Start Menu shortcuts, browser extension bundles, and optional `winget` tools (`FFmpeg`, `yt-dlp`, `aria2c`).

### Option 2 — Load Browser Companion Extension
* **Chrome / Edge / Brave:** Open `chrome://extensions` → enable **Developer mode** → **Load unpacked** → select `%LOCALAPPDATA%\HyperPull\App\extension` → copy the 32-char Extension ID into HyperPull (**`Ctrl+,` → 6. Browser Extensions → Save All**).
* **Firefox:** Load `%LOCALAPPDATA%\HyperPull\App\extension-firefox\manifest.json` via `about:debugging`.

---

## Documentation

| Guide | Description |
|---|---|
| [**How to Use Guide**](docs/HOW_TO_USE.md) | Installation, System Tray controls, browser extension pairing, LinkGrabber, Converter, and Scheduler walkthrough |
| [**System Architecture**](docs/ARCHITECTURE.md) | Process topology, Native Messaging IPC, Tokio chunk scheduler, SQLite WAL schema, and security boundaries |
| [**Dependencies & Toolchain**](docs/DEPENDENCIES.md) | Rust crates, Windows `.NET 4.x` packaging pipeline, and optional `winget` CLI integrations |
| [**Build & Release Guide**](CHANGELOG.md) | Running the 109-test verification suite, local packaging, `--qa-audit`, and automated GitHub Releases |
| [**Security Policy**](SECURITY.md) | Threat model, DPAPI encryption, SSRF/path-traversal protections, and private vulnerability reporting |
| [**Changelog**](CHANGELOG.md) | Full release history from `v12.0.0` through `v12.6.0` |

---

## License & Copyright

See [LICENSE](LICENSE) for full licensing terms and redistribution permissions.
