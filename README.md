<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-banner-dark-4k.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/hero-banner-light-4k.png">
  <img src="docs/screenshots/hero-banner-dark-4k.png" alt="HyperPull v12.7.1 — Local-First Rust Turbo Download Engine, GPU Media Studio & AI MCP Hub" width="100%">
</picture>

<br/>

**A single `10.7 MB` local-first Rust + Win32 desktop suite replacing 6 fragmented tools — high-speed 64-lane multi-NIC downloader, CUDA NVENC converter, pro audio studio, split-HLS/DASH muxer, privacy-hardened DPAPI vault, and local AI MCP server.**

<p>
  <a href="https://github.com/shelkeswapnilb/HyperPull/releases/latest"><strong>Download v12.7.1 (Windows x64)</strong></a> &nbsp;·&nbsp;
  <a href="https://shelkeswapnilb.github.io/HyperPull/">Live Interactive Showcase</a> &nbsp;·&nbsp;
  <a href="#-systems-architecture">Architecture</a> &nbsp;·&nbsp;
  <a href="#-engineering-benchmarks--footprint">Benchmarks</a> &nbsp;·&nbsp;
  <a href="#-local-ai--mcp-integration">AI &amp; MCP</a> &nbsp;·&nbsp;
  <a href="#-privacy-by-default--security">Security</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p>
  <a href="https://github.com/shelkeswapnilb/HyperPull/releases/latest"><img src="https://img.shields.io/badge/Release-v12.7.1-0093A5?style=flat-square&logo=github" alt="Release v12.7.1"></a>
  <img src="https://img.shields.io/badge/Tests-158%20Passing%20(%E2%80%91D%20warnings)-437742?style=flat-square&logo=rust" alt="158 Tests Passing">
  <img src="https://img.shields.io/badge/Binary-10.7%20MB%20Single%20EXE-00978D?style=flat-square&logo=windows" alt="10.7 MB Single EXE">
  <img src="https://img.shields.io/badge/AI%20Ready-MCP%20JSON%E2%80%91RPC%202.0-F99D1B?style=flat-square" alt="MCP JSON-RPC 2.0">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-12354E?style=flat-square" alt="MIT License"></a>
</p>

</div>

---

<div align="center">
  <a href="docs/screenshots/dashboard-4k.png">
    <img src="docs/screenshots/dashboard-4k.png" alt="HyperPull v12.7.1 4K UHD Product Dashboard — 64-Lane Multi-NIC Transfers, Privacy Mask & 64-Block Segment Inspector" width="100%">
  </a>
  <sub><em>HyperPull v12.7.1 (4K UHD) — Live 64-lane multi-NIC transfer queue, Split-HLS AES-128 streaming, Privacy Mask (<code>Ctrl+Shift+P</code>), and 64-block segment inspector. Click image to view full 3840×2160 resolution.</em></sub>
</div>

---

## 🎯 Understand HyperPull in 30 Seconds (By Role)

Whether you are evaluating engineering depth, product strategy, or learning systems architecture, start with the row built for you:

| Audience | What Matters Most About HyperPull | Key Proof Points |
|---|---|---|
| **Recruiters & Hiring Managers** | End-to-end production systems ownership: **Rust async backend + Win32 FFI + C# 5.0 native packaging + MV3 Chrome/Firefox extensions + CI/CD**. | Single `10.7 MB` EXE · `36` Rust core modules · `158` unit/E2E tests (`RUSTFLAGS="-D warnings"`) · `12/12` Per-Monitor DPI QA gate · CodeQL + `SHA256SUMS.txt` supply chain. |
| **Product Managers & AI PMs** | **Consolidates 6 separate desktop apps** (IDM + HandBrake + Audacity + yt-dlp GUI + WinRAR + USB transfer) into one zero-cloud, privacy-first workflow with **native AI Agent control**. | Local **MCP Server** (`5` tools for Claude Desktop / Cursor / Copilot) · **Privacy-by-Default** (`Ctrl+Shift+P` blur, hidden local pickers) · **Zero UAC** onboarding · `14` unified studios. |
| **Trainees & Junior Engineers** | Real-world showcase of foundational CS & systems concepts written cleanly without heavy framework bloat. | Study [Architecture](#-systems-architecture), the [Plain-English Engineering Glossary](#-plain-english-glossary-for-trainees), and the [30-Second Quick Start](#-30-second-quick-start). |
| **Veteran / Staff Engineers** | Deterministic memory/I/O performance, defense-in-depth networking, and zero-dependency cryptographic primitives. | Work-stealing 64-lane range allocator · `512 KB` write coalescing · `bytes_stream()` + `spawn_blocking` I/O · HTTP/1.1↔H2 403 governor · Pure-Rust FIPS-197 AES-128 & ISO 18004 QR · Win32 DPAPI + SSRF IPv4/IPv6 pinning. |

---

## 💡 Problem → Solution → Quantified Impact

| Traditional Pain Point | How HyperPull v12.7.1 Solves It | Verified Outcome |
|---|---|---|
| **Slow single-stream browser downloads & broken resumes** | Dynamic 1–64 lane HTTP Range work-stealing + multi-NIC IPv4 bonding (`Ethernet + Wi-Fi + 5G`) + ETag/If-Range SQLite WAL checkpoints. | **Up to 5.4×** throughput on throttled CDNs; crash-safe exact-byte resume. |
| **Bloated 150–380 MB Electron / Java download managers** | Native Rust (`hyperpull-core`) + C# 5.0 Win32 tray wrapper with SHA-256 self-healing runtime extraction. | **`10.7 MB`** single EXE · **`~14 MB`** idle RAM · **`<180 ms`** cold start. |
| **Silent split-HLS videos & pulsing `.hls_parts` clutter** | Chrome/Firefox `stream_bridge.js` + Rust `stream_hls.rs` auto-pair `#EXT-X-MEDIA:TYPE=AUDIO`, stream via `bytes_stream()`, stage in `%TEMP%\HyperPull_HLS`, and guard audio with `probe_has_audio_stream()`. | **100% playable video + 48 kHz stereo AAC**; smooth MB/s; zero leftover part folders. |
| **Privacy leaks when sharing screens or using LAN/AI tools** | Local media lists stay **hidden by default** (`Browse Files…` Win32 multi-picker / `Discover` / `Hide`); `Ctrl+Shift+P` blurs the entire UI; `incognito` jobs are stripped from SQLite, Logs, LAN, MCP, RPC & Tray. | **Zero accidental filename exposure** and **0 bytes** of cloud telemetry. |
| **Fragmented post-download toolchain** | 14 built-in studios: CUDA NVENC 3× converter, Music & Ringtone Studio (Neural Denoise, Reference Mastering, AI Stems, Wi-Fi QR), Multi-Track Muxer, Chapter Splitter, Remote ZIP, Torrent, and Storage Cleaner. | **6 desktop apps replaced** with keyboard-first (`Ctrl+K`) workflows. |

---

## 🖼️ 4K Studio Suite Showcase

<div align="center">
  <a href="docs/screenshots/studio-suite-4k.png">
    <img src="docs/screenshots/studio-suite-4k.png" alt="HyperPull v12.7.1 4K 4-Panel Studio Suite — Privacy-by-Default NVENC Converter, Music Studio & QR, Split-HLS Multi-Track Muxer, Local AI MCP & 9-Tool Health" width="100%">
  </a>
  <sub><em>4K UHD Studio Bento — (01) CUDA NVENC Converter with Hidden-by-Default Privacy Gate, (02) Music Studio + unclipped Wi-Fi QR, (03) Split-HLS/DASH Multi-Track Muxer, and (04) Local AI MCP Server + 9-Tool Health Center.</em></sub>
</div>

### All 14 Integrated Studios at a Glance

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>⚡ High-Speed Acquisition &amp; Queues</strong>
      <ul>
        <li><strong>All Transfers (<code>Ctrl+1</code>):</strong> 64-lane multi-NIC engine, live 64-block inspector, Mid-Download Live Preview, SHA-256 verify.</li>
        <li><strong>LinkGrabber &amp; WebDAV (<code>Ctrl+2</code>):</strong> Wildcard expansion (<code>[001-100]</code>), pre-flight HEAD probe, IDM <code>.ef2</code> / cURL import, WebDAV browser.</li>
        <li><strong>Remote ZIP Picker (<code>Ctrl+4</code>):</strong> Inspect EOCD/Central Directory over HTTP Range and extract single files without downloading the full archive.</li>
        <li><strong>Torrent / Magnet &amp; Search (<code>Ctrl+5</code>):</strong> Built-in public torrent search, bencode file-tree picker, and aria2c DHT bridge.</li>
        <li><strong>Metalink (<code>Ctrl+6</code>), Playlists (<code>Ctrl+7</code>) &amp; Site Grabber (<code>Ctrl+8</code>):</strong> Mirror pooling, batch channels, and depth-limited asset crawling.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <strong>🎬 GPU Media, Pro Audio &amp; Automation</strong>
      <ul>
        <li><strong>CUDA NVENC Converter (<code>Ctrl+3</code>):</strong> 3× parallel GPU H.265/H.264/AV1, Size-First bloat cap, Audio Integrity Guard, privacy-first file picker.</li>
        <li><strong>Music &amp; Ringtone Studio (<code>Ctrl+M</code>):</strong> Waveform trimmer, Auto-Chorus 30s, Neural Voice Denoise, Reference Mastering, Demucs AI Stems, LRCLIB lyrics, Wi-Fi QR to Phone.</li>
        <li><strong>Multi-Track Muxer &amp; Chapters (<code>Ctrl+H</code>):</strong> Lossless HLS/DASH multi-language audio+subtitle muxing &amp; chapter track splitting.</li>
        <li><strong>Queue Scheduler (<code>Ctrl+S</code>) &amp; Power Guards:</strong> 7×24 paintable speed matrix, Battery Guard, and Metered Hotspot auto-throttle.</li>
        <li><strong>Social Gallery (<code>Ctrl+G</code>), Debrid/MCP, Analytics (<code>Ctrl+9</code>) &amp; Storage Cleaner:</strong> Instagram/social slides, 5-tool AI MCP, in-RAM mirror benchmark, orphan &amp; SHA-256 duplicate cleaner.</li>
      </ul>
    </td>
  </tr>
</table>

---

## 🔒 Privacy-by-Default & Security

HyperPull is engineered as a **strictly local-first application** (`127.0.0.1:49217` with per-session cryptographic Bearer authentication):

* **On-Demand Local File Discovery (`v12.7.1`):** Media Converter (`Ctrl+3`), Music Studio (`Ctrl+M` Tabs 1 & 3), Chapter Splitter (`Ctrl+H`), and Storage & Cleanup keep local disk filenames **hidden on open**. Pick exact files via the native Win32 multi-file dialog (**`Browse Files…`**), opt in with **`Discover Files`**, or clear immediately with **`Hide`**.
* **Instant Privacy Mask (`Ctrl+Shift+P`):** One click (or shortcut) blurs all filenames, URLs, hostnames, paths, studio lists, and activity logs across the entire interface without reloading.
* **Strict Incognito Zero-Leak Isolation:** Transfers started in Incognito (or from Chrome/Edge/Firefox private windows) are excluded from **SQLite WAL persistence**, **Activity Logs** (completions, retries, H2 fallbacks, failures, renames), **LAN Remote & SSE**, **Local MCP (`hyperpull_list_downloads`)**, **aria2 JSON-RPC**, and are masked in the floating **Tray Mini-Widget**.
* **Hardware-Bound DPAPI Vault & Network Defense:** Site logins, cookies, Debrid API keys, and archive passwords are encrypted via Windows **DPAPI (`CryptProtectData`)**. Every remote URL passes **DNS-pinned SSRF IPv4/IPv6 validation**, archives pass **Zip-Slip traversal validation**, completed files receive **Mark of the Web (`Zone.Identifier`)** and optional **Windows Defender** scans, and all releases ship with **`SHA256SUMS.txt`**.

See [SECURITY.md](SECURITY.md) for the complete threat model and responsible disclosure policy.

---

## 🤖 Local AI & MCP Integration

HyperPull ships with a native **Model Context Protocol (MCP) JSON-RPC 2.0 server** (`POST http://127.0.0.1:49217/api/v1/mcp`) so AI assistants can inspect queues, probe HTTP/3 links, and manage transfers locally without cloud middleware.

<details>
<summary><strong>Connect Claude Desktop, Cursor, Windsurf, or VS Code Copilot (5 Built-In MCP Tools)</strong></summary>

Enable **Localhost MCP Server** in **More Tools → Debrid & MCP** (or Settings `Ctrl+,`), copy your local Bearer token from `%LOCALAPPDATA%\HyperPull\session.token`, and configure your MCP client:

```json
{
  "mcpServers": {
    "hyperpull": {
      "url": "http://127.0.0.1:49217/api/v1/mcp",
      "headers": {
        "Authorization": "Bearer <YOUR_LOCAL_SESSION_TOKEN>"
      }
    }
  }
}
```

| MCP Tool | Capability | Privacy Guarantee |
|---|---|---|
| `hyperpull_list_downloads` | Lists active, queued, and completed transfers with speeds & ETAs | Automatically excludes `incognito: true` jobs |
| `hyperpull_add_download` | Dispatches HTTP/HLS/DASH/Magnet/YouTube URLs with auto-routing | Enforces SSRF & path-traversal validation |
| `hyperpull_probe_url` | Probes resolutions, Range support, HTTP/3 `Alt-Svc`, and sizes | Zero disk writes |
| `hyperpull_control_job` | Pauses, resumes, or retries failed transfers by job ID | Bearer-authenticated loopback only |
| `hyperpull_system_status` | Reports NVENC GPU, 9-tool health, Battery/Metered guards & free disk | Local telemetry only |

</details>

---

## 🏗️ Systems Architecture

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/architecture-4k-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/architecture-4k-light.png">
    <img src="docs/screenshots/architecture-4k-dark.png" alt="HyperPull v12.7.1 4K Systems Architecture Blueprint" width="100%">
  </picture>
  <sub><em>4K Adaptive Systems Architecture Blueprint — Automatically matches your GitHub Light or Dark theme.</em></sub>
</div>

<details>
<summary><strong>Interactive Mermaid Request Lifecycle &amp; Workspace Crate Map (Click to Expand)</strong></summary>

```mermaid
flowchart LR
  subgraph Ingress["1. Capture & Control"]
    EXT["Chrome/Edge/Firefox MV3<br/>(stream_bridge.js Split-HLS)"]
    UI["Sanzo Wada Web UI<br/>(14 Studios + Ctrl+Shift+P)"]
    MCP["Local AI MCP / CLI / QR<br/>(JSON-RPC 2.0 + :49218)"]
  end

  subgraph Core["2. hyperpull-core (Rust · Tokio + Axum)"]
    API["Loopback API :49217<br/>(Bearer + Host Guard)"]
    ENG["64-Lane Work-Stealing<br/>+ Multi-NIC + H1/H2 Gov"]
    HLS["Split-HLS / DASH Streamer<br/>(bytes_stream + AES-128)"]
  end

  subgraph MediaSec["3. Processing & Privacy"]
    GPU["CUDA NVENC 3x<br/>+ Audio Integrity Guard"]
    AUD["Pro Audio + Neural Denoise<br/>+ ISO 18004 QR"]
    SEC["DPAPI Vault + SSRF Pinning<br/>+ Incognito Zero-Leak"]
  end

  subgraph Store["4. Storage & Runtime"]
    WAL["SQLite WAL + 512 KB<br/>Coalesced Disk I/O"]
    EXE["10.7 MB HyperPull.exe<br/>(SHA-256 Runtime Stamp)"]
  end

  EXT --> API
  UI --> API
  MCP --> API
  API --> SEC
  SEC --> ENG
  SEC --> HLS
  ENG --> WAL
  HLS --> GPU
  GPU --> WAL
  AUD --> WAL
  WAL --> EXE
```

| Workspace Path | Language / Runtime | Responsibility |
|---|---|---|
| `crates/hyperpull-core/` | Rust (36 modules, Tokio/Axum/Reqwest/SQLite) | Core HTTP/HLS/DASH/FTP/WebDAV engine, CUDA NVENC orchestrator, Pro Audio DSP, DPAPI vault, MCP server, REST/SSE/aria2 RPC. |
| `crates/hyperpull-cli/` | Rust | Zero-overhead terminal CLI (`add`, `list`, `pause`, `bench`, `webdav`, `export-ef2`, `check-update`). |
| `crates/hyperpull-host/` | Rust | Browser Native Messaging stdio bridge (`io.hyperpull.bridge`) for auto-waking the engine. |
| `tray/HyperPullTray.cs` | C# 5.0 (.NET Framework 4.x) | Single-EXE self-extractor with SHA-256 runtime stamp verification, System Tray, and floating Mini-Widget. |
| `installer/HyperPullInstaller.cs` | C# 5.0 (WinForms · Per-Monitor DPI v2) | Zero-UAC portable GUI installer audited across a 12-case View × DPI matrix (`175%–263%`). |
| `extension/` & `extension-firefox/` | JS (Manifest V3) | Live stream sniffer, `#EXT-X-MEDIA:TYPE=AUDIO` pairing, top-frame title capture, and incognito forwarding. |
| `ui/index.html` & `ui/design-system.html` | HTML5 / CSS / Vanilla JS | Archival Sanzo Wada flat UI (`Deep Indigo` & `Warm Paper`), 14 studios, zero external CDN dependencies. |

</details>

<details>
<summary><strong>📖 Plain-English Glossary for Trainees &amp; Non-Systems Readers</strong></summary>

* **Work-Stealing HTTP Range Lanes:** Splits a large file into byte chunks downloaded in parallel; if one server socket slows down, faster lanes steal half of its remaining bytes so downloads don't stall at 99%.
* **512 KB Disk Write Coalescing:** Buffers incoming network packets in RAM before flushing sequential 512 KB writes on a dedicated thread pool (`spawn_blocking`), cutting disk thrashing and antivirus overhead by ~32×.
* **Split-HLS & AES-128:** Many streaming platforms serve video and audio as separate encrypted `.m3u8` playlists. HyperPull detects both, decrypts AES-128-CBC segments in pure Rust, and muxes them into one playable `.mp4`.
* **Windows DPAPI (`CryptProtectData`):** Encrypts saved site logins and cookies using cryptographic keys tied to your Windows user profile — no hardcoded master password file.
* **SQLite WAL (Write-Ahead Logging):** Keeps transfer progress crash-safe so a power loss or reboot resumes from the exact downloaded byte offset.
* **MCP (Model Context Protocol):** An open JSON-RPC 2.0 standard allowing local AI assistants (Claude Desktop, Cursor, Copilot) to call HyperPull's tools safely on localhost.

</details>

---

## 📊 Engineering Benchmarks & Footprint

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/benchmarks-4k-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/benchmarks-4k-light.png">
    <img src="docs/screenshots/benchmarks-4k-dark.png" alt="HyperPull v12.7.1 4K Engineering Benchmarks & Resource Footprint Comparison" width="100%">
  </picture>
  <sub><em>4K Adaptive Engineering Footprint Comparison — Rust + Win32 vs Electron, JVM, and standard browser downloads.</em></sub>
</div>

### How HyperPull Compares

| Capability | **HyperPull v12.7.1** | IDM (Paid) | JDownloader 2 | Motrix (Electron) | yt-dlp CLI |
|---|:---:|:---:|:---:|:---:|:---:|
| **64-Lane Work-Stealing + Multi-NIC Bonding** | ✅ Native Rust | 32-lane (Single NIC) | ✅ | aria2c | External |
| **Zero-Bloat Footprint (`~14 MB` Idle RAM)** | ✅ `10.7 MB` EXE | ✅ | ❌ `~380 MB` JVM | ❌ `~240 MB` RAM | ✅ CLI only |
| **Split-HLS AES-128 + Audio Integrity Guard** | ✅ Built-in | Partial | Partial | ❌ | ✅ |
| **CUDA NVENC 3× Converter & Pro Audio Studio** | ✅ Built-in | ❌ | ❌ | ❌ | Manual FFmpeg |
| **Privacy-by-Default (`Ctrl+Shift+P` + Hidden Pickers)** | ✅ Built-in | ❌ | ❌ | ❌ | N/A |
| **Local AI MCP Server (Claude / Cursor / Copilot)** | ✅ 5 Tools | ❌ | ❌ | ❌ | ❌ |
| **Win32 DPAPI Vault + SSRF + MotW + Defender** | ✅ Built-in | Partial | Partial | ❌ | ❌ |
| **Price & Telemetry** | **Free · MIT · 0 Telemetry** | Paid | Ad-supported installer | Free | Free |

---

## ⚡ 30-Second Quick Start

### 1. One-Click Install (Windows 10/11 x64 · Zero Admin Rights Required)
1. Download **`HyperPull_Portable_Setup_v12.7.1.exe`** from the [**Latest Release**](https://github.com/shelkeswapnilb/HyperPull/releases/latest) (or standalone **`HyperPull.exe`** for zero-install portable use).
2. *(Optional)* Verify your download against **`SHA256SUMS.txt`** in PowerShell:
   ```powershell
   Get-FileHash .\HyperPull_Portable_Setup_v12.7.1.exe -Algorithm SHA256
   ```
3. Run the installer — it unpacks the app, prepares the SHA-256 verified runtime, registers browser Native Messaging, and optionally installs `ffmpeg` / `yt-dlp` / `aria2c` via `winget`.
4. Load the unpacked browser companion from `%LOCALAPPDATA%\HyperPull\App\extension` in `chrome://extensions` or `edge://extensions` (or `extension-firefox` in Firefox).

### 2. CLI & Localhost REST API Examples

```powershell
# Queue a download with 32 parallel lanes & custom tag via CLI
.\hyperpull-cli.exe add "https://releases.ubuntu.com/24.04.2/ubuntu-24.04.2-desktop-amd64.iso" --lanes 32 --tag linux

# Run an in-RAM multi-mirror speed benchmark
.\hyperpull-cli.exe bench "https://speed.cloudflare.com/__down?bytes=25000000"

# Probe HTTP/3 QUIC (Alt-Svc), HTTP/2 ALPN & Range capabilities via REST API
$tok = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token" -Raw).Trim()
Invoke-RestMethod "http://127.0.0.1:49217/api/v1/system/transport-probe" -Method Post `
  -Headers @{ Authorization = "Bearer $tok" } -ContentType "application/json" `
  -Body '{"url":"https://cloudflare.com"}'
```

---

## 🛡️ Engineering Quality Gates & CI/CD

Every public release on `shelkeswapnilb/HyperPull` is automatically built and gated by GitHub Actions:
* **Zero-Warning Rust Gate:** `RUSTFLAGS="-D warnings" cargo test --workspace` (`158` automated unit & E2E tests covering multi-lane 206 coalescing, HTTP 429 recovery, partial resume, Split-HLS audio pairing, FIPS-197 AES-128, ISO 18004 QR Reed-Solomon, DPAPI roundtrips, SSRF/Zip-Slip guards, and Win32 multi-file picker parsing).
* **12-Case Per-Monitor DPI QA Gate:** `HyperPull_Portable_Setup_v12.7.1.exe --qa-audit` programmatically inspects all 4 installer views across `175%`, `219%`, and `263%` DPI scales with `0` overflows and `0` collisions.
* **Cryptographic Release Integrity:** Automated `SHA256SUMS.txt` generation and CodeQL security scanning on every tag.

---

## 🗺️ Roadmap & Documentation

* **Shipped (`v12.7.1`):** Privacy-by-Default studios (`Browse Files…` / `Discover` / `Hide`), `Ctrl+Shift+P` Privacy Mask, Incognito zero-leak isolation, Split-HLS audio pairing & Converter Audio Integrity Guard, smooth `bytes_stream()` HLS streaming, bulletproof title capture, unclipped Wi-Fi QR to Phone, and SHA-256 self-healing single-EXE runtime refresh.
* **Next (`v12.8.0` Planned):** Encrypted AES-256-GCM Private Vault folder for incognito media, native HTTP/3 QUIC multi-NIC lanes, and automated headless UI/extension E2E regression tests.

| Document | Contents |
|---|---|
| [**Interactive Showcase Site**](https://shelkeswapnilb.github.io/HyperPull/) | Live interactive feature explorer, studio walkthrough & compression estimator |
| [**Architecture Guide**](docs/ARCHITECTURE.md) | Deep dive into multi-lane work stealing, 512 KB coalescing, WAL & security invariants |
| [**API & MCP Reference**](docs/API_AND_MCP.md) | Complete REST, SSE, aria2 JSON-RPC & Model Context Protocol documentation |
| [**CLI Reference**](docs/CLI_REFERENCE.md) | Every `hyperpull-cli.exe` command, flag & scripting recipe |
| [**Benchmarks**](docs/BENCHMARKS.md) | Throughput methodology, memory footprint & NVENC transcode profiles |
| [**How to Use**](docs/HOW_TO_USE.md) & [**FAQ**](docs/FAQ.md) | Step-by-step setup, keyboard shortcuts & troubleshooting |
| [**Security Policy**](SECURITY.md) & [**Changelog**](CHANGELOG.md) | Threat model, vulnerability reporting & full version history (`v1.0` → `v12.7.1`) |

---

<div align="center">
  Built with Rust, Win32 FFI &amp; Sanzo Wada's archival color system by <a href="https://github.com/shelkeswapnilb"><strong>Swapnil Shelke</strong></a> · Released under the <a href="LICENSE">MIT License</a>.
</div>
