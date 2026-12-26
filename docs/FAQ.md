# Frequently Asked Questions & Troubleshooting (`v12.7.1`)

### 1. Why does Windows SmartScreen show a warning on first run?
HyperPull is an independent, zero-UAC single-EXE distribution without a paid EV Authenticode certificate. Every release ships with **`SHA256SUMS.txt`** built directly in automated CI. Verify your download in PowerShell before running:
```powershell
Get-FileHash .\HyperPull_Portable_Setup_v12.7.1.exe -Algorithm SHA256
```
Then click **More info → Run anyway** on SmartScreen.

---

### 2. Does HyperPull require Administrator privileges or modify system files?
**No.** The portable installer installs exclusively into `%LOCALAPPDATA%\HyperPull\App` and writes user-level shortcuts/registry entries (`HKCU` only). You can also run the standalone `HyperPull.exe` directly from any folder or USB drive.

---

### 3. Which external tools are required vs. optional?
HyperPull's core 64-lane downloader, Remote ZIP picker, LinkGrabber, Multi-NIC bonding, Debrid Vault, MCP server, and Battery/Hotspot guards work **out of the box with zero external dependencies**. Open **Settings (`Ctrl+,`) → Scan 9 Tools** to see live versions and copy 1-click install commands for optional engines:

| Tool | Required For | Install Command |
|---|---|---|
| **FFmpeg & FFprobe** | Media Converter, HLS/DASH muxing, Music Studio, Chapter Splitter | `winget install Gyan.FFmpeg` |
| **yt-dlp** | YouTube & 1,000+ streaming sites | `winget install yt-dlp.yt-dlp` |
| **aria2c** | BitTorrent & Magnet DHT/PEX downloads | `winget install aria2.aria2` |
| **gallery-dl** | Multi-slide Instagram Carousels, Stories & Highlights | `winget install gallery-dl.gallery-dl` |
| **rclone** | Cloud Auto-Push (Google Drive, OneDrive, S3) | `winget install Rclone.Rclone` |
| **Chromaprint (`fpcalc`)** | Acoustic audio fingerprint song Auto-ID | `winget install AcoustID.Chromaprint` |
| **Demucs v4** | Local CUDA 4/6-stem neural audio separation | `pip install demucs` |
| **DeepFilterNet** | Local Rust neural speech denoiser | `cargo install deep-filter-cli` |

---

### 4. Why did a `.ts` video convert into a huge `.mp4` before, and how does `v12.7.1` prevent it?
Low-bitrate HLS `.ts` streams often trigger bitrate bloat under unconstrained VBR. In `v12.4.0+`, **Size First (`CQ 29`)** is the default: HyperPull calculates the file's exact source bitrate, enforces a dynamic `-maxrate` cap, and runs a cross-container **Size-First Bloat Guard** (falling back to a lossless `.ts` → `.mp4` remux if an encode nears source size). Need maximum archival fidelity instead? Click **Quality First** (or check **Prioritize Quality over Size**) to encode unconstrained at `CQ 20` with `192k` AAC.

---

### 5. What is a "disguised BMP/PNG `.ts`" stream?
Some streaming CDNs prepend a fake `1×1` BMP or PNG header to every HLS `.ts` segment to break standard downloaders and cause FFmpeg to fail with `bmp_pipe` errors. HyperPull automatically detects and strips fake image headers down to the real `0x47` MPEG-TS sync cadence during HLS downloads and automatically passes `-f mpegts` when converting existing disguised `.ts` files.

---

### 6. Why can't my phone open the Music Studio Wi-Fi QR link?
1. Confirm your PC and phone are connected to the **same Wi-Fi network** (not Guest Wi-Fi with AP isolation).
2. If Windows Defender Firewall prompts when you first click **QR to Phone**, allow **`hyperpull-core.exe`** on **Private networks** (port `49219`).
3. Links automatically expire after **30 minutes** for safety — click **Refresh Link** to generate a fresh QR code.

---

### 7. How are saved logins, browser cookies, and Debrid API keys protected?
All secrets are encrypted with **Windows DPAPI (`CryptProtectData`, `CurrentUser` scope)** before being saved into SQLite WAL. No plaintext passwords, cookies, or API tokens are written to disk, and the encrypted blobs cannot be decrypted on another Windows user account or machine.

---

### 8. Does HyperPull send any telemetry or analytics?
**Zero.** HyperPull makes network requests only to the URLs you explicitly download, probe, or query (e.g., MusicBrainz/LRCLIB when you click search, or GitHub Releases when you click Check Update).

---

### 9. Where are my logs and database stored?
* **SQLite Database & Session Token:** `%LOCALAPPDATA%\HyperPull\`
* **Installed App & Extensions:** `%LOCALAPPDATA%\HyperPull\App\`
* **Live Activity Log:** Press **`Ctrl+K` → Activity Log** (or export directly via **Export .txt** when filing a bug report).
