# How to Use HyperPull v12.7.1

## 1. Installing HyperPull

### Using the Shareable Portable Installer
1. Download and run **`HyperPull_Portable_Setup_v12.7.1.exe`** from the latest GitHub Release.
2. Leave the recommended options checked:
   * **Create Desktop & Start Menu shortcuts**
   * **Start HyperPull automatically in System Tray with Windows**
   * **Auto-install missing CLI dependencies via winget** (`FFmpeg`, `yt-dlp`, `aria2c`)
3. Click **Install HyperPull v12.7.1**. HyperPull installs into `%LOCALAPPDATA%\HyperPull\App` without requiring Administrator privileges.

### Launching & System Tray Controls
* Double-click the **HyperPull** Desktop shortcut to launch (or restore instantly if running in the tray).
* Right-click the **HyperPull** System Tray icon to toggle the **320px Floating Mini-Widget**, **Clipboard Monitor**, **Start with Windows**, **Pause All / Resume All**, or **Open Downloads Folder**.

---

## 2. Browser Companion Setup (Chrome, Edge, Brave & Firefox)

### Chrome / Edge / Brave
1. Open `chrome://extensions` (or `edge://extensions`) and enable **Developer mode**.
2. Click **Load unpacked** and select `%LOCALAPPDATA%\HyperPull\App\extension`.
3. Copy the 32-character Extension ID, open HyperPull **`Ctrl+,` → 6. Browser Extensions**, paste the ID, and click **Save All**.
4. Reload the extension—the popup header shows **`Connected · v12.7.1`** with a Cossack Green dot.

### Firefox
1. Open `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on…** and select `%LOCALAPPDATA%\HyperPull\App\extension-firefox\manifest.json`.

---

## 3. Keyboard Shortcuts & 14 Integrated Studios

| Shortcut | Workspace / Action | What You Can Do |
|---|---|---|
| **`Ctrl+K`** | **Command Palette** | Instant fuzzy jump to any studio, setting, or bulk queue action |
| **`Ctrl+N`** | **Add URL / cURL / Torrent** | Paste direct links, HLS/DASH streams, YouTube URLs, cURL commands, or magnets |
| **`Ctrl+1`** | **All Transfers Queue** | 64-lane transfers, 64-block segment inspector, **▶ Preview** live playback & **Seq** Head+Tail mode |
| **`Ctrl+2`** | **LinkGrabber Studio** | Wildcard expansion (`[001-050]`), pre-flight probe, IDM `.ef2` import, WebDAV browser |
| **`Ctrl+3`** | **CUDA NVENC Converter** | 12 video & 6 audio formats, **Size First / Max Compact / Quality First**, 3× parallel GPU queue, **Pause/Resume/Cancel** |
| **`Ctrl+M`** | **Music & Ringtone Studio** | 4 tabs: **Waveform & Tags** (240-bar zoom, Auto-Chorus, Lossless `-c copy`, LRCLIB `.lrc`, QR to Phone), **AI Stems & ID**, **Batch & Merger**, **Master & Denoise** |
| **`Ctrl+G`** | **Instagram & Social Gallery** | Reels, multi-slide Carousels, Stories, Highlights, HD Avatars, X, TikTok, Reddit + `caption.txt` + 1-click Music Studio handoff |
| **`Ctrl+H`** | **Multi-Track Muxer & Chapters** | Mux HLS/DASH video + multiple audio languages + soft subtitles into `.mkv`/`.mp4`, or split local concerts/podcasts by chapter |
| **`Ctrl+4`** | **Remote ZIP Picker** | Inspect & extract individual files from remote ZIPs over HTTP Range without downloading the entire archive |
| **`Ctrl+5`** | **Torrent / Magnet Studio** | **Built-In Public Torrent Search** (Archive.org + public index), `.torrent`/magnet inspector, file-tree & priority picker |
| **`Ctrl+6`** | **Metalink / Mirrors** | Multi-mirror pooling and `.meta4` XML parsing |
| **`Ctrl+7`** | **Playlist / Channel** | Batch YouTube & media playlist selection |
| **`Ctrl+8`** | **Site Grabber Crawler** | Depth-controlled domain asset discovery |
| **`Ctrl+9`** | **Transfer Analytics** | 5-min throughput timeline, CSV export, and multi-mirror in-RAM bandwidth benchmark (`Cloudflare → Hetzner → OVH`) |
| **`Ctrl+S`** | **Queue Scheduler** | Named queues, 7×24 paintable bandwidth matrix, and post-queue power actions |
| **`Ctrl+,`** | **Settings & Extensions** | **Multi-NIC Bonding**, **Battery & Metered Guards**, **Cloud/NAS Auto-Push (`rclone`)**, **9-Tool Toolchain Health Center**, and **HTTP/3 Transport Probe** |

---

## 4. Quick Walkthroughs for Key v12.2–v12.7.1 Workflows

### Shrinking Large `.ts` / `.mkv` / `.mp4` Videos Without Bloat (`Ctrl+3`)
* **Size First (Default):** Leaves **Size First** (`CQ 29`) and **Size-First Bloat Guard** checked. HyperPull probes each file's true bitrate, caps NVENC below source bitrate using zero-copy CUDA (`-preset p6 -multipass qres`), and automatically strips disguised BMP/PNG `.ts` headers.
* **Quality First (Archival):** Click **Quality First** (or check **Prioritize Quality over Size**) to remove the bitrate ceiling and encode at `CQ 20` with `192k` AAC.
* **Pause Mid-Encode:** Click **Pause** on any running job to freeze `ffmpeg.exe` via Win32 `NtSuspendProcess` (dropping GPU load to 0%) and **Resume** from the exact frame later.

### Making a 30s Ringtone & Sending It to Your Phone Cable-Free (`Ctrl+M`)
1. Pick a local audio/video file or switch to **From Link (URL)** to fetch directly.
2. Click **⚡ Auto-Chorus 30s** (or drag the cream **IN** and amber **OUT** handles on the zoomable waveform).
3. *(Optional)* Click **Search Open Sources** for MusicBrainz/Cover Art Archive credits and **Fetch LRCLIB Synced Lyrics** for `.lrc` timestamps.
4. Click **Export Track**, then click **QR to Phone** and scan the QR code on your Android or iPhone over the same Wi-Fi network.

### Connecting AI Agents via Local MCP Server (`More Tools → Debrid Vault & MCP Server`)
1. Toggle **Enable Localhost MCP Endpoint** on (`POST http://127.0.0.1:49217/mcp`).
2. Click **Copy MCP JSON Config** and paste it into your VS Code / Claude Desktop / local Ollama MCP configuration.
3. Click **Test tools/list** to confirm all 5 local tools (`hyperpull_list_downloads`, `hyperpull_add_download`, `hyperpull_pause_or_resume`, `hyperpull_get_analytics`, `hyperpull_probe_media`) respond cleanly.

### Checking Optional Tools & Enabling Multi-NIC / Power Guards (`Ctrl+,`)
* **Scan 9 Tools (Section 7):** Click **Scan 9 Tools** to verify versions of `ffmpeg`, `ffprobe`, `yt-dlp`, `aria2c`, `gallery-dl`, `rclone`, `fpcalc`, `demucs`, and `deep-filter`, with 1-click copyable `winget` / `pip` / `cargo` commands.
* **Multi-NIC Bonding (Section 3):** Click **Scan Adapters**, check 2+ active adapters (e.g., Wi-Fi + Ethernet or USB 5G tether), and enable **Multi-NIC**.
* **Battery & Metered Guards (Section 2):** Set your unplugged battery floor (e.g., `25%`) and mobile hotspot speed cap (e.g., `2.0 MB/s`, or `0` to auto-pause on hotspot).
