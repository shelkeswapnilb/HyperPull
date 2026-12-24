# Changelog

## [12.0.2] — 2026-12-24
### Changed & Fixed
* **Sanzo Wada Contract Compliance Pass (`ui/index.html`, `ui/design-system.html`, `extension/`, `extension-firefox/`):**
  * Switched all Cerulean Blue (`#0093A5`) and English Red (`#D96629`) buttons across the desktop dashboard, Design System Catalog, and Chrome/Firefox companion extensions to bold Sulphur Yellow (`#F8F2C8`) ink (zero black/dark text on primary CTAs).
  * Updated dark-mode secondary muted ink to Nile Blue at 75% opacity (`rgba(188, 228, 229, 0.75)`), standardized input wells to `#0A1C3D`, and eliminated pure `#ffffff` (`.qr-box` now uses Warm Paper `#F7F5EE`).
  * Replaced fixed pixel `height` declarations on headers, footers, buttons, keycaps, pills, badges, and inputs with `min-height`, `line-height: 1.45`, generous padding (`8px 16px` buttons), and `white-space: nowrap` to guarantee zero ascender/descender slicing or button clipping at 125%–150% Windows DPI.
* **DPI-Safe Portable Installer v2 & Automated QA Suite (`installer/HyperPullInstaller.cs`, `installer/installer-preview.html`, `scripts/verify_layout_qa.js`):**
  * Bundled the completely rebuilt Per-Monitor DPI v2 (`760×560` logical minimum) borderless Sanzo Wada installer featuring dynamic content-measured sizing, live 4-row CLI Dependency Provisioner (`FFmpeg`, `yt-dlp`, `aria2c`), restrained Completion Card, inline Safe Uninstall & Data Retention sheet, built-in `Ctrl+Shift+D` stress harness, `--qa-audit` CLI gate, and DOM/WCAG layout verifier (`scripts/verify_layout_qa.js`).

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
  * Consolidated `HP_SHOW_TOAST` inside the main `isExtAlive()`-guarded listener in `content.js`, completed flat Sanzo Wada Deep Indigo styling for the in-page dropdown menu (removing leftover blur/shadows/purple), added a 1-click **Ignore this domain** button in the floating pill menu, and wired 2-second Cossack Green confirmation toasts on right-click context menu clicks.
* **GitHub Privacy & Secret-Scanner Hygiene:** Replaced local drive path placeholders and test fixture strings, strengthened `.gitignore`, and updated `.github/workflows/release.yml` to publish `HyperPull_Portable_Setup_v12.0.1.exe`.

## [11.6.0] — 2026-12-23
* Fixed sidebar header clipping via `flex-shrink: 0`, standardized all keycaps (`⌘N`/`⌘K`/`⌘,`), added bespoke `16×16`/`20×20` SVGs, 3-step Quick Setup sheet, searchable 7-category Settings Hub, `360×480` Sanzo Wada extension popover, and `/design-system` Component Catalog.

## [11.5.0] — 2026-12-23
* Unified 3-zone `StudioShell` across LinkGrabber, H.265/NVENC Converter, Site Grabber, Transfer Analytics, and Storage & Cleanup with resizable `320px` splitters and inline Cross-Studio Pipeline chips.

## [11.4.0] — 2026-12-23
* Refactored Left Navigation Rail into 3 scannable tiers with `More Tools` popover, Deep Indigo `⌘K` fuzzy Command & Studio Launcher, and `HYPERPULL_LAUNCHER_DIR` helper discovery.

## [11.3.0] — 2026-12-23
* Added Smart Batch URL/Checksum Modal, Expandable Torrent File-Tree, 7×24 Paintable Bandwidth Matrix, 60fps Windowed Virtualization (2,500+ rows) with GPU `scaleX()` patching, WCAG ARIA grid/roving tabindex, and 320px Sanzo Wada System-Tray Mini-Widget.

## [11.2.0] — 2026-12-23
* Complete Sanzo Wada Swiss-Grid UI overhaul (Light & Dark archival palettes, Top Telemetry Bar with dual-series SVG sparkline, high-density hover-action rows, Slide-Out Inspector Drawer with 64-block segment grid).

## [11.1.1] — 2026-12-23
* Hardened security audit (9 fixes across hooks, preview allowlist, DOM XSS, CSP/Origin headers, FTP CRLF, aria2c flags, archive symlinks, converter allowlist, and LAN token TTL), single-EXE packaging (`RuntimeExtractor`), and explicit `[ON]`/`[OFF]` System Tray toggles.
