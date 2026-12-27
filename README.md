<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-banner-dark-4k.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/hero-banner-light-4k.png">
  <img src="docs/screenshots/hero-banner-dark-4k.png" alt="HyperPull v12.8.0 — Local-First Rust Multi-NIC Engine, AES-256-GCM Private Vault, GPU Media Studio & AI MCP Hub" width="100%">
</picture>

<br/>

**A single `10.8 MB` local-first Rust + Win32 desktop suite replacing 7 fragmented tools — 64-lane multi-NIC downloader with automatic failover, AES-256-GCM + DPAPI Encrypted Private Vault, CUDA NVENC 3× converter, pro audio studio, split-HLS/DASH muxer, and local AI MCP server.**

<p>
  <a href="https://github.com/shelkeswapnilb/HyperPull/releases/latest"><strong>Download v12.8.0 (Windows x64)</strong></a> &nbsp;·&nbsp;
  <a href="https://shelkeswapnilb.github.io/HyperPull/">Live Interactive Showcase</a> &nbsp;·&nbsp;
  <a href="#-systems-architecture">Architecture</a> &nbsp;·&nbsp;
  <a href="#-engineering-benchmarks--footprint">Benchmarks</a> &nbsp;·&nbsp;
  <a href="#-local-ai--mcp-integration">AI &amp; MCP</a> &nbsp;·&nbsp;
  <a href="#-encrypted-private-vault--security">Vault &amp; Security</a> &nbsp;·&nbsp;
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p>
  <a href="https://github.com/shelkeswapnilb/HyperPull/releases/latest"><img src="https://img.shields.io/badge/Release-v12.8.0-0093A5?style=flat-square&logo=github" alt="Release v12.8.0"></a>
  <img src="https://img.shields.io/badge/Tests-168%20Passing%20(%E2%80%91D%20warnings)-437742?style=flat-square&logo=rust" alt="168 Tests Passing">
  <img src="https://img.shields.io/badge/Crypto-AES%E2%80%91256%E2%80%91GCM%20%2B%20DPAPI-00978D?style=flat-square" alt="AES-256-GCM + DPAPI">
  <img src="https://img.shields.io/badge/AI%20Ready-MCP%20JSON%E2%80%91RPC%202.0-F99D1B?style=flat-square" alt="MCP JSON-RPC 2.0">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-12354E?style=flat-square" alt="MIT License"></a>
</p>

</div>

---

<div align="center">
  <a href="docs/screenshots/dashboard-4k.png">
    <img src="docs/screenshots/dashboard-4k.png" alt="HyperPull v12.8.0 4K UHD Product Dashboard — 64-Lane Multi-NIC Failover, Encrypted Private Vault & 64-Block Segment Inspector" width="100%">
  </a>
  <sub><em>HyperPull v12.8.0 (4K UHD) — Live 64-lane multi-NIC transfer queue with automatic failover, AES-256-GCM Private Vault (<code>Alt+V</code>), Privacy Mask (<code>Ctrl+Shift+P</code>), and 64-block segment inspector. Click image to view full 3840×2160 resolution.</em></sub>
</div>

---

## 🎯 Understand HyperPull in 30 Seconds (By Role)

Whether you are evaluating systems engineering depth, product strategy, or learning desktop architecture, start with the row built for you:

| Audience | What Matters Most About HyperPull | Key Proof Points |
|---|---|---|
| **Recruiters & Hiring Managers** | End-to-end production systems ownership: **Rust async networking + zero-dependency cryptography + Win32 FFI + C# 5.0 native packaging + MV3 Chrome/Firefox extensions + CI/CD**. | Single `10.8 MB` EXE · `37` Rust core modules · `168` unit/E2E tests (`RUSTFLAGS="-D warnings"`) · Native `hyperpull-cli qa` · `12/12` Per-Monitor DPI QA · CodeQL + `SHA256SUMS.txt`. |
| **Product Managers & AI PMs** | **Consolidates 7 separate desktop apps** (IDM + HandBrake + Audacity + Cryptomator + yt-dlp GUI + WinRAR + USB transfer) into one zero-cloud, privacy-first workflow with **native AI Agent control**. | Local **MCP Server** (`5` tools for Claude Desktop / Cursor / Copilot) · **AES-256-GCM Private Vault** (`Alt+V`) with zero-temp-file playback · **Privacy-by-Default** (`Ctrl+Shift+P` blur, hidden pickers) · `15` unified studios. |
| **Trainees & Junior Engineers** | Real-world showcase of foundational CS, networking, and cryptography concepts written cleanly without heavy framework bloat. | Study [Architecture](#-systems-architecture), the [Plain-English Engineering Glossary](#-plain-english-glossary-for-trainees), and the [30-Second Quick Start](#-30-second-quick-start). |
| **Veteran / Staff Engineers** | Deterministic memory/I/O performance, defense-in-depth networking, and pure-Rust verified cryptographic primitives. | Work-stealing 64-lane multi-NIC allocator with 2-error failover circuit breaker · `512 KB` write coalescing · Pure-Rust NIST SP 800-38D AES-256-GCM (`256 KiB` seekable chunks) & FIPS-197 AES-128 & ISO 18004 QR · Win32 DPAPI + SSRF IPv4/IPv6 pinning. |

---

## 💡 Problem → Solution → Quantified Impact

| Traditional Pain Point | How HyperPull v12.8.0 Solves It | Verified Outcome |
|---|---|---|
| **Slow single-stream downloads & fragile multi-NIC drops** | Dynamic 1–64 lane HTTP Range work-stealing + multi-NIC IPv4 bonding (`Ethernet + Wi-Fi + 5G`) + 2-error automatic failover circuit breaker (`net_bond.rs`) + per-adapter live telemetry (`Ctrl+9`). | **Up to 5.4×** throughput on throttled CDNs; zero-byte-loss automatic adapter migration. |
| **Private media sitting unencrypted in `Downloads`** | Pure-Rust **AES-256-GCM + DPAPI Private Vault (`vault_crypto.rs`, `Alt+V`)** encrypts incognito downloads into `256 KiB` seekable `.hpvault` containers, wipes plaintext, and streams in-app via loopback HTTP Range. | **Zero decrypted temp files on disk**; `423 Locked` boundary; NIST SP 800-38D bit-exact verified. |
| **Bloated 150–380 MB Electron / Java download managers** | Native Rust (`hyperpull-core`) + C# 5.0 Win32 tray wrapper with SHA-256 self-healing runtime extraction and native `tar.exe` packaging. | **`10.8 MB`** single EXE · **`~14 MB`** idle RAM · **`<180 ms`** cold start · **0 PowerShell bypass flags**. |
| **Silent split-HLS videos & pulsing `.hls_parts` clutter** | Chrome/Firefox `stream_bridge.js` + Rust `stream_hls.rs` auto-pair `#EXT-X-MEDIA:TYPE=AUDIO`, stream via `bytes_stream()`, stage in `%TEMP%\HyperPull_HLS`, and guard audio with `probe_has_audio_stream()`. | **100% playable video + 48 kHz stereo AAC**; smooth MB/s; zero leftover part folders. |
| **Fragmented post-download & QA toolchain** | 15 built-in studios + compiled **`hyperpull-cli.exe qa`** native Rust E2E verifier covering auth, privacy, Multi-NIC, Vault, studios, and MCP. | **7 desktop apps replaced** with keyboard-first (`Ctrl+K`) workflows and 1-command local QA. |

---

## 🖼️ 4K Studio Suite Showcase

<div align="center">
  <a href="docs/screenshots/studio-suite-4k.png">
    <img src="docs/screenshots/studio-suite-4k.png" alt="HyperPull v12.8.0 4K 4-Panel Studio Suite — Encrypted Private Vault, Multi-NIC Live Telemetry & Failover, Privacy-by-Default NVENC Converter, Local AI MCP & Native Rust QA" width="100%">
  </a>
  <sub><em>4K UHD Studio Bento — (01) Encrypted Private Vault (AES-256-GCM + DPAPI), (02) Multi-NIC Live Telemetry &amp; Auto-Failover, (03) CUDA NVENC Converter with Hidden-by-Default Privacy Gate, and (04) Local AI MCP Server &amp; Native Rust QA Gate.</em></sub>
</div>

### All 15 Integrated Studios at a Glance

<table>
  <tr>
    <td width="50%" valign="top">
      <strong>⚡ High-Speed Acquisition, Vault &amp; Queues</strong>
      <ul>
        <li><strong>All Transfers (<code>Ctrl+1</code>):</strong> 64-lane multi-NIC engine with auto-failover, live 64-block inspector, Mid-Download Live Preview, SHA-256 verify.</li>
        <li><strong>Encrypted Private Vault (<code>Alt+V</code>):</strong> Pure-Rust AES-256-GCM + DPAPI <code>.hpvault</code> containers, optional PIN, zero-temp-file RAM video/audio streaming, 1-click export &amp; shred.</li>
        <li><strong>LinkGrabber &amp; WebDAV (<code>Ctrl+2</code>):</strong> Wildcard expansion (<code>[001-100]</code>), pre-flight HEAD probe, IDM <code>.ef2</code> / cURL import, WebDAV browser.</li>
        <li><strong>Remote ZIP Picker (<code>Ctrl+4</code>):</strong> Inspect EOCD/Central Directory over HTTP Range and extract single files without downloading the full archive.</li>
        <li><strong>Torrent / Magnet (<code>Ctrl+5</code>), Metalink (<code>Ctrl+6</code>), Playlists (<code>Ctrl+7</code>) &amp; Site Grabber (<code>Ctrl+8</code>):</strong> Public torrent search, mirror pooling, batch channels &amp; crawling.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <strong>🎬 GPU Media, Pro Audio, Telemetry &amp; AI</strong>
      <ul>
        <li><strong>CUDA NVENC Converter (<code>Ctrl+3</code>):</strong> 3× parallel GPU H.265/H.264/AV1, Size-First bloat cap, Audio Integrity Guard, privacy-first Win32 multi-file picker.</li>
        <li><strong>Music &amp; Ringtone Studio (<code>Ctrl+M</code>):</strong> Waveform trimmer, Auto-Chorus 30s, Neural Voice Denoise, Reference Mastering, Demucs AI Stems, LRCLIB lyrics, Wi-Fi QR to Phone.</li>
        <li><strong>Multi-Track Muxer &amp; Chapters (<code>Ctrl+H</code>):</strong> Lossless HLS/DASH multi-language audio+subtitle muxing &amp; chapter track splitting.</li>
        <li><strong>Transfer Analytics &amp; Multi-NIC Telemetry (<code>Ctrl+9</code>):</strong> Live per-adapter SVG speed split, failover health monitor, in-RAM mirror benchmark &amp; CSV export.</li>
        <li><strong>Queue Scheduler (<code>Ctrl+S</code>), Social Gallery (<code>Ctrl+G</code>), Debrid/MCP &amp; Storage Cleaner:</strong> 7×24 speed matrix, Battery/Hotspot guards, 5-tool AI MCP &amp; SHA-256 deduplicator.</li>
      </ul>
    </td>
  </tr>
</table>

---

## 🔒 Encrypted Private Vault & Security

HyperPull is engineered as a **strictly local-first application** (`127.0.0.1:49217` with per-session cryptographic Bearer authentication):

* **Seekable AES-256-GCM Private Vault (`v12.8.0`, `Alt+V`):** Enable **Save to Vault** (`Ctrl+N`) or **Auto-Encrypt Incognito** (`Ctrl+,`) to write downloads directly into chunked `256 KiB` AES-256-GCM `.hpvault` files under `%LOCALAPPDATA%\HyperPull\PrivateVault`. Master keys are wrapped via Windows **DPAPI (`CryptProtectData`)** with optional constant-time **Vault PIN** protection. Plaintext headers/tails are overwritten with OS CSPRNG bytes before deletion, and in-app playback streams decrypted Range slices straight from RAM (`GET /api/v1/vault/stream/{id}`) with zero decrypted temp files.
* **On-Demand Local File Discovery:** Media Converter (`Ctrl+3`), Music Studio (`Ctrl+M` Tabs 1 & 3), Chapter Splitter (`Ctrl+H`), and Storage & Cleanup keep local filenames **hidden on open** (`Browse Files…` / `Discover Files` / `Hide`).
* **Instant Privacy Mask (`Ctrl+Shift+P`):** One click (or shortcut) blurs all filenames, URLs, hostnames, paths, studio lists, vault rows, and activity logs across the entire UI without reloading.
* **Strict Zero-Leak Isolation:** Vault routes are strictly loopback-only (`423 Locked` when locked, never mounted on LAN `:49218`). Incognito & vaulted transfers are excluded from **SQLite WAL**, **Activity Logs**, **LAN Remote & SSE**, **Local MCP**, **aria2 JSON-RPC**, and are masked in the floating **Tray Mini-Widget**.
* **Network & Binary Defense:** DNS-pinned **SSRF IPv4/IPv6** blocking, **Zip-Slip** archive protection, **Mark of the Web (`Zone.Identifier`)**, optional **Windows Defender** scanning, zero PowerShell script-bypass flags, and **`SHA256SUMS.txt`** on every release.

See [SECURITY.md](SECURITY.md) for the complete threat model and responsible disclosure policy.

---

## 🤖 Local AI & MCP Integration

HyperPull ships with a native **Model Context Protocol (MCP) JSON-RPC 2.0 server** (`POST http://127.0.0.1:49217/mcp`) so AI assistants can inspect queues, probe HTTP/3 links, and manage transfers locally without cloud middleware.

<details>
<summary><strong>Connect Claude Desktop, Cursor, Windsurf, or VS Code Copilot (5 Built-In MCP Tools)</strong></summary>

Enable **Localhost MCP Server** in **More Tools → Debrid & MCP** (or Settings `Ctrl+,`), copy your local Bearer token from `%LOCALAPPDATA%\HyperPull\HyperPull\data\session.token`, and configure your MCP client:

```json
{
  "mcpServers": {
    "hyperpull": {
      "url": "http://127.0.0.1:49217/mcp",
      "headers": {
        "Authorization": "Bearer <YOUR_LOCAL_SESSION_TOKEN>"
      }
    }
  }
}
```

| MCP Tool | Capability | Privacy Guarantee |
|---|---|---|
| `hyperpull_list_downloads` | Lists active, queued, and completed transfers with speeds & ETAs | Automatically excludes `incognito: true` & vaulted jobs |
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
    <img src="docs/screenshots/architecture-4k-dark.png" alt="HyperPull v12.8.0 4K Systems Architecture Blueprint" width="100%">
  </picture>
  <sub><em>4K Adaptive Systems Architecture Blueprint — Automatically matches your GitHub Light or Dark theme.</em></sub>
</div>

<details>
<summary><strong>Interactive Mermaid Request Lifecycle &amp; Workspace Crate Map (Click to Expand)</strong></summary>

```mermaid
flowchart LR
  subgraph Ingress["1. Capture & Control"]
    EXT["Chrome/Edge/Firefox MV3<br/>(stream_bridge.js Split-HLS)"]
    UI["Sanzo Wada Web UI<br/>(15 Studios · Alt+V · Ctrl+Shift+P)"]
    MCP["Local AI MCP / CLI QA / QR<br/>(JSON-RPC 2.0 · hyperpull-cli qa)"]
  end

  subgraph Core["2. hyperpull-core (Rust · Tokio + Axum)"]
    API["Loopback API :49217<br/>(Bearer + Host Guard)"]
    ENG["64-Lane Multi-NIC Engine<br/>+ 2-Error Auto-Failover"]
    HLS["Split-HLS / DASH Streamer<br/>(bytes_stream + AES-128)"]
  end

  subgraph MediaSec["3. Vault, GPU & Privacy"]
    VLT["AES-256-GCM Private Vault<br/>(256 KiB Chunks + DPAPI)"]
    GPU["CUDA NVENC 3x + Pro Audio<br/>+ Audio Integrity Guard"]
    SEC["SSRF Pinning + Zip-Slip<br/>+ Incognito Zero-Leak Wall"]
  end

  subgraph Store["4. Storage & Runtime"]
    WAL["SQLite WAL + 512 KB<br/>Coalesced Disk I/O"]
    EXE["10.8 MB HyperPull.exe<br/>(SHA-256 Runtime Stamp)"]
  end

  EXT --> API
  UI --> API
  MCP --> API
  API --> SEC
  SEC --> ENG
  SEC --> HLS
  SEC --> VLT
  ENG --> WAL
  HLS --> GPU
  GPU --> WAL
  VLT --> EXE
  WAL --> EXE
```

| Workspace Path | Language / Runtime | Responsibility |
|---|---|---|
| `crates/hyperpull-core/` | Rust (37 modules, Tokio/Axum/Reqwest/SQLite) | Multi-NIC failover engine, AES-256-GCM Private Vault (`vault_crypto.rs`), Split-HLS/DASH, CUDA NVENC, Pro Audio DSP, DPAPI vault, MCP server, REST/SSE/aria2 RPC. |
| `crates/hyperpull-cli/` | Rust | Zero-overhead terminal CLI & native E2E QA verifier (`add`, `list`, `bench`, `qa`, `webdav`, `export-ef2`, `check-update`). |
| `crates/hyperpull-host/` | Rust | Browser Native Messaging stdio bridge (`io.hyperpull.bridge`) for auto-waking the engine. |
| `tray/HyperPullTray.cs` | C# 5.0 (.NET Framework 4.x) | Single-EXE self-extractor with SHA-256 runtime stamp verification, System Tray, and floating Mini-Widget. |
| `installer/HyperPullInstaller.cs` | C# 5.0 (WinForms · Per-Monitor DPI v2) | Zero-UAC portable GUI installer audited across a 12-case View × DPI matrix (`175%–263%`). |
| `extension/` & `extension-firefox/` | JS (Manifest V3) | Live stream sniffer, `#EXT-X-MEDIA:TYPE=AUDIO` pairing, top-frame title capture, and incognito forwarding. |
| `ui/index.html` & `ui/design-system.html` | HTML5 / CSS / Vanilla JS | Archival Sanzo Wada flat UI (`Deep Indigo` & `Warm Paper`), 15 studios, zero external CDN dependencies. |

</details>

<details>
<summary><strong>📖 Plain-English Glossary for Trainees &amp; Non-Systems Readers</strong></summary>

* **Work-Stealing Multi-NIC Lanes & Failover:** Splits a large file into parallel byte ranges across Ethernet, Wi-Fi, or 5G tether. If one adapter drops or errors twice, HyperPull marks it degraded for 30 seconds and migrates lanes to healthy adapters automatically.
* **Seekable AES-256-GCM (`.hpvault`):** Encrypts files in independent 256 KiB authenticated blocks so the in-app media player can seek to any timestamp in a 4K video and decrypt only the needed bytes in RAM — never writing decrypted temp files to disk.
* **512 KB Disk Write Coalescing:** Buffers incoming network packets in RAM before flushing sequential 512 KB writes on a dedicated thread pool (`spawn_blocking`), cutting disk thrashing and antivirus overhead by ~32×.
* **Windows DPAPI (`CryptProtectData`):** Encrypts vault master keys, site logins, and cookies using cryptographic keys bound to your Windows user account — no plaintext key files.
* **SQLite WAL (Write-Ahead Logging):** Keeps normal transfer progress crash-safe across reboots while strictly excluding incognito and vaulted transfers.
* **MCP (Model Context Protocol):** An open JSON-RPC 2.0 standard allowing local AI assistants (Claude Desktop, Cursor, Copilot) to invoke HyperPull tools safely on localhost.

</details>

---

## 📊 Engineering Benchmarks & Footprint

<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/benchmarks-4k-dark.png">
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/benchmarks-4k-light.png">
    <img src="docs/screenshots/benchmarks-4k-dark.png" alt="HyperPull v12.8.0 4K Engineering Benchmarks & Resource Footprint Comparison" width="100%">
  </picture>
  <sub><em>4K Adaptive Engineering Footprint Comparison — Rust + Win32 vs Electron, JVM, and standard browser downloads.</em></sub>
</div>

### How HyperPull Compares

| Capability | **HyperPull v12.8.0** | IDM (Paid) | JDownloader 2 | Motrix (Electron) | yt-dlp CLI |
|---|:---:|:---:|:---:|:---:|:---:|
| **64-Lane Multi-NIC + Auto-Failover & Live Chart** | ✅ Native Rust | 32-lane (Single NIC) | ✅ | aria2c | External |
| **AES-256-GCM + DPAPI Vault (Zero-Temp Stream)** | ✅ Built-in | ❌ | ❌ | ❌ | ❌ |
| **Zero-Bloat Footprint (`~14 MB` Idle RAM)** | ✅ `10.8 MB` EXE | ✅ | ❌ `~380 MB` JVM | ❌ `~240 MB` RAM | ✅ CLI only |
| **Split-HLS AES-128 + Audio Integrity Guard** | ✅ Built-in | Partial | Partial | ❌ | ✅ |
| **CUDA NVENC 3× Converter & Pro Audio Studio** | ✅ Built-in | ❌ | ❌ | ❌ | Manual FFmpeg |
| **Privacy-by-Default (`Ctrl+Shift+P` + Hidden Pickers)** | ✅ Built-in | ❌ | ❌ | ❌ | N/A |
| **Local AI MCP Server (Claude / Cursor / Copilot)** | ✅ 5 Tools | ❌ | ❌ | ❌ | ❌ |
| **Price & Telemetry** | **Free · MIT · 0 Telemetry** | Paid | Ad-supported installer | Free | Free |

---

## ⚡ 30-Second Quick Start

### 1. One-Click Install (Windows 10/11 x64 · Zero Admin Rights Required)
1. Download **`HyperPull_Portable_Setup_v12.8.0.exe`** from the [**Latest Release**](https://github.com/shelkeswapnilb/HyperPull/releases/latest) (or standalone **`HyperPull.exe`** for zero-install portable use).
2. *(Optional)* Verify your download against **`SHA256SUMS.txt`**:
   ```bat
   certutil -hashfile HyperPull_Portable_Setup_v12.8.0.exe SHA256
   ```
3. Run the installer — it unpacks the app, prepares the SHA-256 verified runtime, registers browser Native Messaging, and optionally installs `ffmpeg` / `yt-dlp` / `aria2c` via `winget`.
4. Load the unpacked browser companion from `%LOCALAPPDATA%\HyperPull\App\extension` in `chrome://extensions` or `edge://extensions` (or `extension-firefox` in Firefox).

### 2. CLI & Native E2E QA Commands

```bat
:: Queue a download with 32 parallel lanes & custom tag
hyperpull-cli.exe add "https://releases.ubuntu.com/24.04.2/ubuntu-24.04.2-desktop-amd64.iso" --lanes 32 --tag linux

:: Run an in-RAM multi-mirror speed benchmark
hyperpull-cli.exe bench "https://speed.cloudflare.com/__down?bytes=25000000"

:: Run the native compiled 10-check E2E API, Privacy, Multi-NIC & Vault audit
hyperpull-cli.exe qa
```

---

## 🛡️ Engineering Quality Gates & CI/CD

Every public release on `shelkeswapnilb/HyperPull` is automatically built and gated by GitHub Actions:
* **Zero-Warning Rust Gate:** `RUSTFLAGS="-D warnings" cargo test --workspace` (`168` automated unit & E2E tests covering NIST SP 800-38D AES-256-GCM vectors, `.hpvault` cross-chunk Range decryption, tamper detection, Multi-NIC automatic failover E2E, multi-lane 206 coalescing, HTTP 429 recovery, Split-HLS audio pairing, ISO 18004 QR Reed-Solomon, DPAPI roundtrips, and SSRF/Zip-Slip guards).
* **Native Compiled QA Gate:** `hyperpull-cli.exe qa` + pure-ASCII `Run_Local_QA.cmd` verify all 11 live loopback endpoints (auth, privacy, Multi-NIC, locked `423` vault boundary, studios, MCP) without invoking PowerShell bypass flags.
* **12-Case Per-Monitor DPI QA Gate:** `HyperPull_Portable_Setup_v12.8.0.exe --qa-audit` programmatically inspects all 4 installer views across `175%`, `219%`, and `263%` DPI scales with `0` overflows and `0` collisions.
* **Cryptographic Release Integrity:** Automated `SHA256SUMS.txt` generation and CodeQL security scanning on every tag.

---

## 📚 Documentation & Support

| Document | Contents |
|---|---|
| [**Interactive Showcase Site**](https://shelkeswapnilb.github.io/HyperPull/) | Live interactive feature explorer, studio walkthrough & compression estimator |
| [**Architecture Guide**](docs/ARCHITECTURE.md) | Deep dive into Multi-NIC failover, AES-256-GCM Vault, 512 KB coalescing & security invariants |
| [**API & MCP Reference**](docs/API_AND_MCP.md) | Complete REST, Vault, Multi-NIC Telemetry, SSE, aria2 JSON-RPC & MCP documentation |
| [**CLI Reference**](docs/CLI_REFERENCE.md) | Every `hyperpull-cli.exe` command (including `qa`), flag & scripting recipe |
| [**Benchmarks**](docs/BENCHMARKS.md) | Throughput methodology, memory footprint & NVENC transcode profiles |
| [**How to Use**](docs/HOW_TO_USE.md) & [**FAQ**](docs/FAQ.md) | Step-by-step setup, keyboard shortcuts (`Alt+V`, `Ctrl+Shift+P`) & troubleshooting |
| [**Security Policy**](SECURITY.md) & [**Changelog**](CHANGELOG.md) | Threat model, vulnerability reporting & full version history (`v1.0` → `v12.8.0`) |

---

<div align="center">
  Built with Rust, Win32 FFI &amp; Sanzo Wada's archival color system by <a href="https://github.com/shelkeswapnilb"><strong>Swapnil Shelke</strong></a> · Released under the <a href="LICENSE">MIT License</a>.
</div>
