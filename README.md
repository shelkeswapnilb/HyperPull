# HyperPull v12.0.1 — Universal Turbo Download Studio

[![Windows CI & Release](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0093A5?style=flat-square)](#)
[![Engine](https://img.shields.io/badge/engine-Rust%20%2B%20Tokio%20%2B%20SQLite%20WAL-437742?style=flat-square)](#)
[![License](https://img.shields.io/badge/license-MIT-064F6E?style=flat-square)](LICENSE)

**HyperPull** is a high-throughput, local-first Windows download manager built with a **Rust + Tokio multi-threaded Turbo-TCP engine**, a **single self-contained portable Windows executable (`HyperPull.exe`)**, **Chrome/Edge/Brave & Firefox MV3 browser companions**, and an archival **Sanzo Wada Swiss-grid UI**.

---

## Highlights

* **Multi-Threaded Turbo-TCP Engine:** Up to 64 dynamic work-stealing HTTP/1.1 & HTTP/2 lanes, 512 KB coalesced disk writes, automatic HTTP/2 fallback on throttling, FTP/WebDAV/Metalink/BitTorrent/HLS/DASH support, and live SHA-256 verification.
* **Single Portable EXE & Shareable Installer:** `Build_Portable_Installer.cmd` builds a zero-UAC **`HyperPull_Portable_Setup_v12.0.1.exe`** that installs the app, browser extensions, Desktop & Start Menu shortcuts, Windows Uninstaller entry, and optional CLI dependencies (`ffmpeg`, `yt-dlp`, `aria2c`).
* **Unified Studio Workspaces & `⌘K` Launcher:** High-density virtualized transfer list (`2,500+` rows at 60fps), Slide-Out Inspector with 64-block segment visualizer, LinkGrabber Studio, H.265/NVENC Converter, Remote ZIP Picker, Torrent File-Tree, 7×24 Bandwidth Matrix, Site Grabber, RSS Feeds, Transfer Analytics, and Storage & Cleanup.
* **Security-First Local Architecture:** Loopback-only (`127.0.0.1:49217`), per-session CSPRNG Bearer token with constant-time verification, strict Host/Origin/CSP/nosniff/DENY headers, SSRF private-IP blocking, Windows DPAPI encrypted credential vault, and sanitized hooks/commands.

---

## Quick Start

### Option A — Shareable Portable Installer (Recommended for End Users)
1. Download **`HyperPull_Portable_Setup_v12.0.1.exe`** from GitHub Releases (or build it with `Build_Portable_Installer.cmd`).
2. Double-click **`HyperPull_Portable_Setup_v12.0.1.exe`** (no admin/UAC required).
3. Choose options (Desktop shortcut, Start with Windows, auto-install optional FFmpeg / yt-dlp / aria2c via `winget`) and click **Install HyperPull v12.0.1**.
4. Double-click the **HyperPull** Desktop shortcut anytime for instant launch.

### Option B — Build from Source (Developers)
Requirements: Windows 10/11 x64 + Rust (`winget install Rustlang.Rustup`). Built-in Windows `.NET Framework 4.x csc.exe` handles single-EXE and installer packaging automatically.

```cmd
Run_Tests.cmd
Build_Portable_Installer.cmd
```

---

## Documentation Index

| Document | Contents |
|---|---|
| **[`docs/HOW_TO_USE.md`](docs/HOW_TO_USE.md)** | Complete user manual: installation, tray toggles, shortcuts, studios, browser extension pairing, CLI, and uninstalling |
| **[`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)** | System diagram, Rust crate map, IPC/REST/SSE/JSON-RPC architecture, single-EXE runtime model, and Sanzo Wada UI architecture |
| **[`docs/DEPENDENCIES.md`](docs/DEPENDENCIES.md)** | Compile-time Rust crates, Windows toolchain, and optional runtime CLI tools (`ffmpeg`, `yt-dlp`, `aria2c`, `7-Zip`) |
| **[`docs/BUILD_AND_RELEASE.md`](docs/BUILD_AND_RELEASE.md)** | Testing, compiling `HyperPull.exe`, packaging `HyperPull_Portable_Setup_v12.0.1.exe`, and GitHub Actions CI/CD |
| **[`SECURITY.md`](SECURITY.md)** | Threat model, security hardening controls, and vulnerability disclosure policy |
| **[`CONTRIBUTING.md`](CONTRIBUTING.md)** | Coding standards, zero-warning Rust gate, C# 5.0 rules, and PR checklist |
| **[`CHANGELOG.md`](CHANGELOG.md)** | Version history and release notes |
| **[`ui/design-system.html`](ui/design-system.html)** | Living Sanzo Wada Design System & Component Catalog (also served live at `/design-system`) |

---

## Repository Structure

```text
HyperPull/
├── crates/
│   ├── hyperpull-core/       # Rust Tokio download engine, Axum API/SSE/RPC server, SQLite WAL, extractors
│   ├── hyperpull-host/       # Browser Native Messaging stdio-to-loopback bridge (<0.5ms IPC)
│   └── hyperpull-cli/        # Command-line client (add, list, pause, resume, probe, status)
├── tray/
│   └── HyperPullTray.cs      # Single-EXE Windows System Tray host, RuntimeExtractor & 320px Mini-Widget
├── installer/
│   ├── HyperPullInstaller.cs # Shareable zero-UAC GUI Portable Installer & Uninstaller
│   └── HyperPull_Setup.iss   # Optional Inno Setup script
├── ui/
│   ├── index.html            # Embedded Sanzo Wada Swiss-Grid Desktop Dashboard & 14 Studios
│   └── design-system.html    # Interactive Design System & Component Catalog (/design-system)
├── extension/                # Chrome / Edge / Brave MV3 Companion Extension
├── extension-firefox/        # Firefox MV3 Companion Add-on
├── assets/                   # Application icon (hyperpull.ico, icon_192.png, icon_512.png)
├── docs/                     # Architecture, How-to-Use, Dependencies, and Build & Release guides
├── Build_And_Launch.cmd      # Fast dev build -> single dist\HyperPull.exe + Desktop shortcut + launch
├── Build_Portable_Installer.cmd # Builds shareable dist\HyperPull_Portable_Setup_v12.0.1.exe
├── Run_Tests.cmd             # Runs all 102 automated Rust unit & live mock-HTTP E2E tests
└── Uninstall_HyperPull.cmd   # Clean CLI uninstaller (preserves user downloads)
```

---

## License

Released under the [MIT License](LICENSE).
