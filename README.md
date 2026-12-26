<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/hero-banner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/hero-banner-light.png" />
  <img src="docs/screenshots/hero-banner-dark.png" alt="HyperPull — Local-First Rust Turbo Download &amp; Media Studio" width="100%" />
</picture>

<br /><br />

**The all-in-one local-first Windows download accelerator, zero-copy CUDA NVENC media converter, and Pro Audio AI studio — compiled into a single ~10 MB zero-UAC executable.**

<br />

<a href="https://github.com/shelkeswapnilb/HyperPull/releases/latest">
  <img src="https://img.shields.io/badge/Download_Latest-HyperPull_Portable_Setup_(Windows_x64)-0093A5?style=for-the-badge&logo=windows&logoColor=F8F2C8" alt="Download Latest Release" />
</a>
&nbsp;
<a href="https://shelkeswapnilb.github.io/HyperPull/">
  <img src="https://img.shields.io/badge/Interactive_Showcase-Live_Studio_Explorer_%26_Estimator-437742?style=for-the-badge" alt="Live Interactive Showcase" />
</a>
&nbsp;
<a href="#-engineering-deep-dive-for-developers">
  <img src="https://img.shields.io/badge/Architecture-Rust_%2B_Win32_FFI_%2B_MCP-12354E?style=for-the-badge&logo=rust&logoColor=F8F2C8" alt="Architecture Deep Dive" />
</a>

<br /><br />

[![Latest Release](https://img.shields.io/github/v/release/shelkeswapnilb/HyperPull?style=flat-square&color=0093A5&label=Release)](https://github.com/shelkeswapnilb/HyperPull/releases/latest)
[![Total Downloads](https://img.shields.io/github/downloads/shelkeswapnilb/HyperPull/total?style=flat-square&color=12354E&label=Downloads)](https://github.com/shelkeswapnilb/HyperPull/releases)
[![Windows CI & QA](https://img.shields.io/badge/Windows_CI-12--Case_DPI_QA_Verified-437742?style=flat-square)](https://github.com/shelkeswapnilb/HyperPull/releases/latest)
[![Automated Tests](https://img.shields.io/badge/Tests-154_Passing_%C2%B7_0_Warnings-437742?style=flat-square)](CHANGELOG.md)
[![Security](https://img.shields.io/badge/Security-CodeQL_v4_%2B_DPAPI_%2B_SSRF_Guard-00978D?style=flat-square)](SECURITY.md)
[![Platform](https://img.shields.io/badge/Platform-Windows_10%2F11_x64-051230?style=flat-square)](#-60-second-quick-start)

<p>
  <a href="#-product-tour">Product Tour</a> &nbsp;·&nbsp;
  <a href="#-60-second-quick-start">Quick Start</a> &nbsp;·&nbsp;
  <a href="#-studio-gallery">14 Studios</a> &nbsp;·&nbsp;
  <a href="#-how-hyperpull-compares">Comparison</a> &nbsp;·&nbsp;
  <a href="#-engineering-deep-dive-for-developers">Engineering Deep-Dive</a> &nbsp;·&nbsp;
  <a href="#-release-highlights-v122--v1270">What's New</a> &nbsp;·&nbsp;
  <a href="#-documentation--support">Docs</a>
</p>

</div>

---

## 🎬 Product Tour

<div align="center">
  <img src="docs/screenshots/hyperpull-tour.gif" alt="HyperPull Interactive 5-Studio Tour: 64-Lane Multi-NIC Dashboard, Zero-Copy CUDA NVENC Converter, Music Studio v2, Social Gallery + Debrid + MCP, Multi-Track HLS/DASH Muxer" width="100%" />
</div>

> [!TIP]
> **Zero cloud accounts. Zero telemetry. Zero admin prompts.** Everything runs strictly on your own PC (`127.0.0.1:49217`), with saved site logins, cookies, archive passwords, and Debrid API keys encrypted locally via **Windows DPAPI (`CurrentUser`)**.

---

## ⚡ 60-Second Quick Start

### 1. Install in One Click (No Administrator Rights Required)
1. Download **`HyperPull_Portable_Setup_v12.7.1.exe`** from [**Latest Releases**](https://github.com/shelkeswapnilb/HyperPull/releases/latest).
2. *(Optional)* Verify integrity against **`SHA256SUMS.txt`** in PowerShell:
   ```powershell
   Get-FileHash .\HyperPull_Portable_Setup_v12.7.1.exe -Algorithm SHA256
   ```
3. Run the installer — it installs cleanly into `%LOCALAPPDATA%\HyperPull\App`, creates Desktop/Start Menu shortcuts, and offers optional one-click `winget` installation for `FFmpeg`, `yt-dlp`, and `aria2c`.

> [!NOTE]
> **Want browser stream capture?** Load `%LOCALAPPDATA%\HyperPull\App\extension` in Chrome/Edge/Brave (`chrome://extensions` → **Developer mode** → **Load unpacked**) or `%LOCALAPPDATA%\HyperPull\App\extension-firefox\manifest.json` in Firefox (`about:debugging`).

### 2. "I Want To…" — Pick Your Studio Instantly

| Goal | Open Studio | Shortcut | Key Highlight |
|---|---|---|---|
| **Max out download speed across Wi-Fi + Ethernet + 5G** | **All Transfers** | `Ctrl+1` | 64 work-stealing lanes + Multi-NIC bonding + **▶ Preview** mid-download |
| **Shrink bloated `.ts` / `.mkv` / `.mp4` videos on GPU** | **CUDA NVENC Converter** | `Ctrl+3` | Zero-copy CUDA `scale_cuda`, **Size First** (`-42%`) or **Quality First**, Pause/Resume |
| **Cut a 30s ringtone, strip vocals, master & send to phone** | **Music & Ringtone Studio** | `Ctrl+M` | 240-bar zoom waveform, Auto-Chorus, AI Stems, LRCLIB `.lrc`, **Wi-Fi QR** |
| **Download Instagram Reels, Carousels, Stories & HD DPs** | **Social Gallery Studio** | `Ctrl+G` | `gallery-dl` → `yt-dlp` → Native OG cascade + `caption.txt` + jitter |
| **Mux multiple HLS/DASH audio languages + soft subs** | **Multi-Track Muxer** | `Ctrl+H` | Lossless `-c copy` `.mkv`/`.mp4` + **Smart Chapter Splitter** |
| **Search & download torrents selectively by file** | **Torrent / Magnet Studio** | `Ctrl+5` | Built-in zero-API public search (Archive.org + index) + file-tree picker |
| **Unrestrict Real-Debrid / TorBox or connect AI agents** | **Debrid Vault & MCP** | `Ctrl+K` | DPAPI-locked Debrid unrestrictor + opt-in **Local MCP 2024-11-05** (`POST /mcp`) |
| **Extract 1 file from a 10 GB remote ZIP without downloading all** | **Remote ZIP Picker** | `Ctrl+4` | Pure-Rust EOCD/CD HTTP Range parser — zero full download |

---

## 🖼️ Studio Gallery

Click any thumbnail below to inspect the full high-resolution studio screenshot (`1600×900` / `1920×1080`).

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/dashboard-live.png"><img src="docs/screenshots/dashboard-live.png" alt="64-Lane Multi-NIC Transfer Dashboard" width="100%" /></a>
      <h4>1. Live 64-Lane Dashboard &amp; Segment Inspector (<code>Ctrl+1</code>)</h4>
      <ul>
        <li><strong>Multi-NIC Bonding:</strong> Aggregates Ethernet + Wi-Fi + 5G USB tether via Win32 <code>iphlpapi</code>.</li>
        <li><strong>Mid-Download Preview:</strong> Toggle <code>Seq</code> (Head+Tail) &amp; stream live partial bytes via <code>▶ Preview</code>.</li>
        <li><strong>Disguised HLS Auto-Strip:</strong> Strips fake 1×1 BMP/PNG anti-leech headers automatically.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/media-converter.png"><img src="docs/screenshots/media-converter.png" alt="Zero-Copy CUDA NVENC Media Converter" width="100%" /></a>
      <h4>2. Zero-Copy CUDA NVENC Converter (<code>Ctrl+3</code>)</h4>
      <ul>
        <li><strong>Size First + Quality First:</strong> Dynamic bitrate ceiling prevents TS→MP4 bloat; 1-click <code>CQ 20</code> archival override.</li>
        <li><strong>3× Parallel GPU Queue:</strong> Keeps decode, <code>scale_cuda</code>, and <code>hevc_nvenc</code> inside VRAM.</li>
        <li><strong>Real Pause / Resume / Cancel:</strong> Suspends <code>ffmpeg.exe</code> via Win32 <code>NtSuspendProcess</code> at 0% GPU load.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/music-studio-v2.png"><img src="docs/screenshots/music-studio-v2.png" alt="Music Studio v2 and Pro Audio AI" width="100%" /></a>
      <h4>3. Music Studio v2 &amp; Pro Audio AI (<code>Ctrl+M</code>)</h4>
      <ul>
        <li><strong>4-Tab Audio Workstation:</strong> 240-bar draggable waveform, <strong>Auto-Chorus 30s</strong>, Lossless <code>-c:a copy</code> &amp; Slowed+Reverb.</li>
        <li><strong>AI Stems, Denoise &amp; Mastering:</strong> CUDA Demucs / FFmpeg Vocal Remover, AcoustID Fingerprint, DeepFilterNet &amp; Reference Match.</li>
        <li><strong>Zero-USB Wi-Fi QR Transfer:</strong> Auto-expiring local LAN QR code + <strong>LRCLIB</strong> synced <code>.lrc</code> lyrics.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/social-debrid-mcp.png"><img src="docs/screenshots/social-debrid-mcp.png" alt="Social Gallery, Debrid Vault and Local MCP Server" width="100%" /></a>
      <h4>4. Social Gallery, Debrid Vault &amp; Local MCP (<code>Ctrl+G</code>)</h4>
      <ul>
        <li><strong>Social Gallery Studio:</strong> Multi-slide Instagram Carousels, Reels, Stories, HD Avatars + 1-click Music Studio handoff.</li>
        <li><strong>Windows DPAPI Debrid Vault:</strong> Real-Debrid, AllDebrid &amp; TorBox hoster unrestrictor into 64-lane HTTPS.</li>
        <li><strong>Opt-In MCP 2024-11-05 Server:</strong> Exposes 5 safe local tools to VS Code, Claude Desktop &amp; Ollama.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/screenshots/stream-muxer-chapters.png"><img src="docs/screenshots/stream-muxer-chapters.png" alt="Multi-Track HLS/DASH Muxer and Chapter Splitter" width="100%" /></a>
      <h4>5. Multi-Track Muxer, Chapters &amp; Toolchain (<code>Ctrl+H</code>)</h4>
      <ul>
        <li><strong>HLS / DASH Multi-Track Muxer:</strong> Combine 1080p/4K video + multiple audio languages + soft subtitles into <code>.mkv</code>/<code>.mp4</code>.</li>
        <li><strong>Smart Chapter Splitter:</strong> Split concerts, podcasts &amp; audiobooks into auto-numbered tagged tracks.</li>
        <li><strong>9-Tool Health &amp; Power Guards:</strong> Live binary versions, HTTP/3 probe, Battery Guard, Hotspot Guard &amp; <code>rclone</code> push.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <a href="docs/screenshots/portable-installer.png"><img src="docs/screenshots/portable-installer.png" alt="Zero-UAC Borderless Portable Installer" width="100%" /></a>
      <h4>6. Zero-UAC Borderless Portable Installer</h4>
      <ul>
        <li><strong>~10 MB Single Executable:</strong> Zero Administrator privileges, zero external runtime dependencies.</li>
        <li><strong>Per-Monitor DPI v2:</strong> Verified by an automated <strong>12-case DPI &amp; layout QA matrix</strong> (<code>--qa-audit</code>) on every release.</li>
        <li><strong>Clean Uninstall &amp; Portable Mode:</strong> Installs to <code>%LOCALAPPDATA%\HyperPull\App</code> with SHA-256 verified artifacts.</li>
      </ul>
    </td>
  </tr>
</table>

---

## 📊 How HyperPull Compares

| Capability | **HyperPull `v12.7.1`** | Traditional Paid DM (IDM) | Java Multi-Host DM (JD2) | Browser Built-In | Standalone `yt-dlp` / `ffmpeg` |
|---|:---:|:---:|:---:|:---:|:---:|
| **Zero-UAC Portable Single-EXE (~10 MB)** | ✅ | ❌ (Admin + License) | ❌ (JVM Runtime) | ✅ | ⚠️ (Multiple CLIs) |
| **64-Lane Work-Stealing + Multi-NIC Bonding** | ✅ | ⚠️ (32 lanes, single NIC) | ⚠️ (20 chunks) | ❌ (1 stream) | ❌ |
| **Zero-Copy CUDA NVENC Converter (`3×` Parallel)** | ✅ | ❌ | ❌ | ❌ | ⚠️ (Manual flags) |
| **Size-First Bitrate Cap + TS→MP4 Bloat Guard** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **Disguised BMP/PNG HLS Anti-Leech Stripper** | ✅ | ❌ | ❌ | ❌ | ⚠️ (Partial) |
| **4-Tab Pro Audio Studio (Stems, Mastering, QR)** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **Multi-Track HLS/DASH Muxer & Chapter Splitter** | ✅ | ❌ | ❌ | ❌ | ⚠️ (Manual flags) |
| **Windows DPAPI Debrid Vault & Cookie Sync** | ✅ | ❌ | ⚠️ (Plain/Master PW) | ❌ | ⚠️ (Cookies only) |
| **Opt-In Local AI MCP Server (`2024-11-05`)** | ✅ | ❌ | ❌ | ❌ | ❌ |
| **Zero Telemetry / Strict `127.0.0.1` Isolation** | ✅ | ⚠️ | ⚠️ (Adware installer risk) | ❌ | ✅ |

---

## 🧠 Engineering Deep-Dive (For Developers)

Expand any section below to inspect HyperPull's architecture, Win32 FFI systems engineering, performance numbers, copy-pasteable API/CLI/MCP examples, and security threat model.

<details>
<summary><strong>1. System Architecture &amp; Live Data-Flow Diagrams (Mermaid)</strong></summary>

<br />

```mermaid
flowchart LR
    subgraph Browser["Browser Companion (Chrome / Edge / Brave / Firefox MV3)"]
        SB["stream_bridge.js\n(MAIN world, all_frames)"] --> FS["frame_scanner.js\n& content.js"]
        FS --> BG["background.js\n(HLS/DASH Variant Parser)"]
    end

    subgraph Agents["Optional Local AI Agents"]
        MCP["VS Code / Claude / Ollama\n(MCP 2024-11-05 · POST /mcp)"]
    end

    subgraph Bridge["Native IPC"]
        HOST["hyperpull-host.exe\n(<0.5ms stdio → TCP)"]
    end

    subgraph Desktop["Single Portable Host (HyperPull.exe · C# 5.0)"]
        TRAY["System Tray, Job Object Guard\n& 320px Wada Mini-Widget"]
        UI["Sanzo Wada Swiss-Grid UI\n(14 Studios · 60fps Virtualized)"]
    end

    subgraph Core["Rust Engine (hyperpull-core.exe · 127.0.0.1:49217 · 36 Modules)"]
        API["Axum REST + SSE + JSON-RPC + MCP\n(CSPRNG Bearer + Host/Origin Guard)"]
        ENG["64-Lane Turbo-TCP · Multi-NIC Bonding\nHTTP/1.1 · HTTP/2 · HLS/DASH · Torrent"]
        MEDIA["Zero-Copy CUDA NVENC (3x Parallel)\nMulti-Track Muxer · Chapter Splitter"]
        AUDIO["Music Studio v2 · AI Stems · Fingerprint\nNeural Denoise · Reference Master · QR"]
        GUARD["SQLite WAL + DPAPI Vaults (Debrid/Auth)\nBattery & Hotspot Guards · rclone Push"]
        API --> ENG
        API --> MEDIA
        API --> AUDIO
        API --> GUARD
    end

    subgraph CLIs["Unified 9-Tool Ecosystem (Auto-Discovered)"]
        EXT["FFmpeg/FFprobe · yt-dlp · aria2c · gallery-dl\nrclone · fpcalc · Demucs · DeepFilterNet"]
    end

    BG <-->|"Native Messaging"| HOST
    HOST -->|"Bearer Auth"| API
    MCP -.->|"Opt-In Localhost"| API
    TRAY -->|"Lifecycle Guard"| API
    UI <-->|"REST + SSE + HTTP Range"| API
    ENG --> EXT
    MEDIA --> EXT
    AUDIO --> EXT
    GUARD --> EXT
```

```mermaid
sequenceDiagram
    participant U as Browser / UI / MCP Agent
    participant A as Axum Core (127.0.0.1:49217)
    participant E as 64-Lane Work-Stealing Engine
    participant D as 512 KB Coalescing DiskWriter
    participant G as CUDA NVENC / FFmpeg Pipeline

    U->>A: POST /api/v1/downloads (Bearer + Host/Origin verified)
    A->>E: SSRF check → Probe ETag / Content-Range / Multi-NIC pool
    par Parallel Socket Lanes (1..64)
        E->>D: Bounded mpsc chunks (coalesced 512 KB sequential writes)
    and Live Telemetry
        E-->>U: SSE /api/v1/events (350ms active throttle, 64-block map)
    end
    opt Mid-Download Preview
        U->>A: GET /api/v1/downloads/{id}/stream (HTTP Range bytes=...)
        A-->>U: 206 Partial Content (8 MB capped local stream)
    end
    opt Post-Download Pipeline
        E->>G: Strip disguised BMP/PNG HLS headers → Lossless MP4 / CUDA Size-First
        E->>A: SHA-256 verify + SQLite WAL checkpoint + rclone/Webhook hook
    end
```

</details>

<details>
<summary><strong>2. Low-Level Rust &amp; Win32 Systems Engineering Highlights</strong></summary>

<br />

* **Zero-Crate Win32 Native FFI:**
  * **Multi-NIC Socket Bonding (`net_bond.rs`):** Calls `iphlpapi::GetIpAddrTable` using the flat 24-byte `MIB_IPADDRROW` ABI to enumerate active non-loopback IPv4 adapters and binds pooled `reqwest` HTTP/1.1 clients via `.local_address(IpAddr::V4(ip))` round-robin across transfer lanes.
  * **True FFmpeg Pause / Resume (`media_convert.rs`):** Resolves `NtSuspendProcess` / `NtResumeProcess` dynamically at runtime via `kernel32::{GetModuleHandleA, GetProcAddress}` against `ntdll.dll` (zero MSVC `ntdll.lib` link hazard) — freezing live GPU encodes at 0% utilization and resuming from the exact frame.
  * **Laptop Battery & Hotspot Guards (`power_guard.rs`):** Polls `kernel32::GetSystemPowerStatus` plus mobile tether subnets (`192.168.42.x`, `192.168.43.x`, `172.20.10.x`, `192.168.137.x`) inside the scheduler tick loop to pause/throttle automatically and resume on AC/unmetered restoration.
  * **Windows DPAPI Vaults (`security.rs`, `db.rs`):** Calls `crypt32::{CryptProtectData, CryptUnprotectData}` (`CurrentUser` scope) to encrypt site logins, cookies, archive passwords, and Debrid API keys before writing hex blobs to SQLite WAL.
* **Zero-Copy VRAM GPU Pipeline (`media_convert.rs`):** Keeps decode, `scale_cuda=-2:<h>:format=nv12`, and `hevc_nvenc`/`h264_nvenc` inside GPU VRAM (`-hwaccel cuda -hwaccel_output_format cuda -preset p6 -multipass qres -bf 3 -b_ref_mode middle -rc-lookahead 20`), with automatic hybrid NVENC and CPU fallback for non-NVDEC pixel formats.
* **Disguised HLS Sync Scanner (`stream_hls.rs`, `media_convert.rs`):** Scans incoming segments and local `.ts` files for anti-leech fake image headers (`BM`, PNG, JPEG, GIF, WebP) and slices directly to the verified `0x47` 188-byte MPEG-TS sync cadence (or ISO BMFF `ftyp`/`moof` box), preventing FFmpeg's `bmp_pipe` 1×1 trap.
* **512 KB Coalesced Disk I/O (`engine.rs`):** Avoids random SSD write amplification across 64 concurrent lanes by funneling range chunks through a bounded channel into an aligned `DiskWriter` with live SHA-256 hashing and ETag/Last-Modified resume verification.

</details>

<details>
<summary><strong>3. Size-First Compression &amp; Performance Characteristics</strong></summary>

<br />

| Scenario | Previous / Naive Approach | HyperPull `v12.7.1` Behavior | Typical Result |
|---|---|---|---|
| **HLS `.ts` (881 MB, ~945 kbps) → `.mp4`** | Unconstrained `CQ 24` VBR tries to preserve source noise → **1.87 GB (+112% bloat)** | Probes true bitrate, caps NVENC at `~72%` (`-maxrate` + `-multipass qres` + `96k` AAC) + 96% bloat guard | **~510 MB (`-42%`)** or instant lossless remux (`-6%`) |
| **Batch 4K/1080p Local Queue (RTX 3070 Ti)** | 1 job at a time + CPU `scale` round-trip over PCIe (`~8x`) | **3× parallel NVENC slots** + zero-copy `scale_cuda` in VRAM | **~15x–28x** per stream (~2× batch throughput) |
| **30s Ringtone Cut + Poster &amp; Tag Update** | Full decode &amp; re-encode (`~3–6s` + generation loss) | **Lossless Stream Copy (`-c:a copy`)** when format matches &amp; DSP off | **`~0.14s` · 0% audio quality loss** |
| **Repeated Speed Benchmarks (`HTTP 429`)** | Single Cloudflare endpoint fails with `429 Too Many Requests` | Automatic in-RAM failover: **Cloudflare → Hetzner Ashburn → OVH Proof** | **Zero rate-limit dead ends** |
| **2,500+ Queue Items in UI** | Full DOM re-render jank | Virtualized 60 FPS viewport + 350ms SSE diff throttling | **Constant low RAM &amp; smooth scroll** |

</details>

<details>
<summary><strong>4. Developer Cookbook: Local MCP Server (2024-11-05), CLI &amp; REST API</strong></summary>

<br />

#### A. Connect VS Code Copilot / Claude Desktop / Local Ollama via MCP
Enable **Localhost MCP Endpoint** in **More Tools → Debrid Vault & MCP Server**, then add this config (replacing `<TOKEN>` from `%LOCALAPPDATA%\HyperPull\session.token`):

```json
{
  "mcpServers": {
    "hyperpull": {
      "url": "http://127.0.0.1:49217/mcp",
      "headers": {
        "Authorization": "Bearer <HYPERPULL_SESSION_TOKEN>"
      }
    }
  }
}
```

Exposed tools: `hyperpull_list_downloads`, `hyperpull_add_download`, `hyperpull_pause_or_resume`, `hyperpull_get_analytics`, `hyperpull_probe_media`.

#### B. Terminal Automation with `hyperpull-cli.exe`
```powershell
# Queue a download with 32 parallel lanes & custom tag
hyperpull-cli add "https://releases.ubuntu.com/24.04/ubuntu-24.04-desktop-amd64.iso" --lanes 32 --tag linux

# Run an in-RAM multi-mirror speed benchmark
hyperpull-cli benchmark --lanes 16

# List active transfers, pause, or export an IDM-compatible .ef2 batch file
hyperpull-cli list
hyperpull-cli export-ef2 .\backup.ef2
```

#### C. Direct Loopback REST API (PowerShell)
```powershell
$tok = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token").Trim()
$hdr = @{ Authorization = "Bearer $tok" }

# Probe any URL for HTTP/3 QUIC (Alt-Svc), Range & Zstd/Brotli compression
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:49217/api/v1/system/transport-probe" `
  -Headers $hdr -ContentType "application/json" `
  -Body '{"url":"https://speed.cloudflare.com/__down?bytes=1024"}'

# Inspect all 9 ecosystem CLI tools & versions
Invoke-RestMethod -Uri "http://127.0.0.1:49217/api/v1/system/toolchain" -Headers $hdr
```

</details>

<details>
<summary><strong>5. Security &amp; Threat Model Matrix</strong></summary>

<br />

| Attack Vector | HyperPull Defense |
|---|---|
| **Unauthorized Local Process / Browser Tab Access** | Strict `127.0.0.1:49217` bind + 256-bit CSPRNG `Bearer` token compared in constant time (`subtle::ConstantTimeEq`) |
| **DNS Rebinding &amp; Cross-Origin CSRF** | Strict `Host` &amp; `Origin` header validation middleware + `Content-Security-Policy: frame-ancestors 'none'` |
| **Plaintext Secret Exposure on Disk** | Windows DPAPI (`CryptProtectData`, `CurrentUser`) on site logins, cookies, archive passwords &amp; Debrid tokens |
| **SSRF (Internal LAN / Metadata Endpoints)** | Pre-request DNS + IPv4/IPv6 private/loopback/link-local validator (opt-in LAN toggle required for local targets) |
| **Zip-Slip &amp; Path Traversal** | Canonical containment checks on Remote ZIP extraction, archive unpack, and `.torrent` file paths |
| **CLI / Shell Command Injection** | Metacharacter sanitizer on post-download hooks (`& | < > ^ % ! ; \``), FTP CRLF rejection, and `aria2c` `--` flag-injection guard |

See [**SECURITY.md**](SECURITY.md) for full details and responsible disclosure instructions.

</details>

---

## 🗺️ Release Highlights (`v12.2` → `v12.7.1`)

| Version | Key Milestones |
|---|---|
| **`v12.7.1`** | Neural Voice Denoise (`DeepFilterNet` / `RNNoise` / 6-stage Studio DSP), Reference-Track Auto-Mastering, Metered / Hotspot Guard, 9-Tool Health Center & HTTP/3 Transport Probe |
| **`v12.6.0`** | Multi-Track HLS/DASH Audio+Subtitle Muxer (`Ctrl+H`), Smart Chapter Splitter (`--split-chapters`), and Built-In Public Torrent Search |
| **`v12.5.0`** | Local AI Vocal Remover & 2/4/6-Stem Splitter (CUDA Demucs / FFmpeg DSP), Chromaprint AcoustID Auto-ID, Batch ReplayGain 2.0, Crossfade Merger, Battery Guard & `rclone` Cloud/NAS Push |
| **`v12.4.0`** | Size-First TS→MP4 Dynamic Bitrate Cap + Quality-First Override, Instagram & Social Gallery Studio (`Ctrl+G`), Mid-Download Live Preview, Multi-NIC Bonding, DPAPI Debrid Vault & Local MCP Server |
| **`v12.3.0`** | Music Studio v2 Power Pack: 240-bar draggable zoom waveform, Auto-Chorus 30s, Keep/Cut Middle, Lossless `-c:a copy`, Speed/Pitch/Reverb, LRCLIB `.lrc` & Wi-Fi QR Send-to-Phone |
| **`v12.2.x`** | Music & Ringtone Studio launch, Zero-Copy CUDA `scale_cuda` + 3× parallel NVENC, `NtSuspendProcess` Converter Pause/Resume/Cancel, Disguised BMP/PNG HLS Auto-Strip & Multi-Mirror Benchmark |

---

## 📚 Documentation & Support

| Resource | Description |
|---|---|
| [**Interactive Showcase Site**](https://shelkeswapnilb.github.io/HyperPull/) | Live Dark/Light Sanzo Wada Studio Explorer, CUDA/Multi-NIC Estimator & MCP/CLI Command Builder |
| [**How to Use Guide**](docs/HOW_TO_USE.md) | Installation, System Tray controls, browser extension pairing, keyboard shortcuts & studio walkthroughs |
| [**System Architecture**](docs/ARCHITECTURE.md) | 36-module Rust core breakdown, Native Messaging IPC, SQLite WAL + DPAPI vaults & security boundaries |
| [**REST API, JSON-RPC & MCP Reference**](docs/API_AND_MCP.md) | Complete `/api/v1/*`, 12 aria2 JSON-RPC methods, and MCP `2024-11-05` tool schemas & examples |
| [**CLI Reference (`hyperpull-cli`)**](docs/CLI_REFERENCE.md) | All 18 subcommands, flags, exit codes, and PowerShell batch automation recipes |
| [**Benchmarks & CUDA Notes**](docs/BENCHMARKS.md) | Size-First vs. Quality-First NVENC math, 3× parallel `scale_cuda`, and 512 KB coalesced I/O |
| [**FAQ & Troubleshooting**](docs/FAQ.md) | SmartScreen verification, optional 9-tool installs, disguised BMP-TS, Wi-Fi QR & DPAPI |
| [**Security Policy**](SECURITY.md) | Threat model, local-only guarantees, DPAPI encryption & private vulnerability reporting |
| [**Full Changelog**](CHANGELOG.md) | Detailed release history from `v12.0.0` through `v12.7.1` |
| [**Latest Releases & Checksums**](https://github.com/shelkeswapnilb/HyperPull/releases/latest) | Windows portable installer, standalone executable, browser companions & `SHA256SUMS.txt` |

> [!IMPORTANT]
> **About This Repository:** This public repository hosts HyperPull's documentation, architecture guides, visual showcase, issue tracking, and verified Windows release binaries (automatically built and published with 154 passing tests, CodeQL v4 scanning, and 12-case DPI QA). Source code is maintained privately.

---

<div align="center">

See [**LICENSE**](LICENSE) for licensing terms and redistribution permissions.

*Built with Rust, Tokio, FFmpeg/CUDA & the Sanzo Wada Haishoku Sōkan design system.*

</div>
