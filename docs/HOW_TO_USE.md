# How to Use HyperPull v12.0.1

## 1. Installing HyperPull

### Using the Shareable Portable Installer
1. Run **`HyperPull_Portable_Setup_v12.0.1.exe`**.
2. Leave the recommended checkboxes enabled:
   * **Create Desktop & Start Menu shortcuts**
   * **Start HyperPull automatically in System Tray with Windows**
   * **Auto-install missing CLI dependencies via winget** (`FFmpeg`, `yt-dlp`, `aria2c`)
3. Click **Install HyperPull v12.0.1**. HyperPull installs into `%LOCALAPPDATA%\HyperPull\App` without requiring Administrator privileges.

### Launching & System Tray Controls
* Double-click the **HyperPull** Desktop shortcut to launch (or bring up the dashboard instantaneously if already running in the tray).
* Right-click the **HyperPull** icon in the Windows System Tray to toggle:
  * **Enable / Disable Floating Drop-Target & Speed Widget** (`320px` top-3 live monitor + drop zone)
  * **Enable / Disable Clipboard Monitor** (auto-queues copied download URLs)
  * **Enable / Disable Start with Windows**
  * **Pause All / Resume All / Open Downloads Folder / Refresh Desktop Shortcut / Exit**

---

## 2. Browser Companion Setup (Chrome, Edge, Brave & Firefox)

### Chrome / Edge / Brave
1. Open `chrome://extensions` (or `edge://extensions`) and enable **Developer mode**.
2. Click **Load unpacked** and select `%LOCALAPPDATA%\HyperPull\App\extension`.
3. Copy the generated 32-character Extension ID.
4. In HyperPull, press **`Ctrl+,`** → **6. Browser Extensions**, paste the ID into **Chromium Extension ID(s)**, and click **Save All**.
5. Reload the extension — the popover header will display **`Connected · v12.0.1`** with a Cossack Green status dot.

### Firefox
1. Open `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on…** (or sign via AMO for permanent install).
2. Select `%LOCALAPPDATA%\HyperPull\App\extension-firefox\manifest.json`. The Firefox Native Messaging manifest is pre-registered automatically.

---

## 3. Core Workflows & Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| **`Ctrl+N` / `Ctrl+L`** | Open Smart Add / Batch URL, cURL, Magnet & Checksum modal |
| **`Ctrl+K`** | Open Deep Indigo Fuzzy Command & Studio Launcher |
| **`Ctrl+,`** | Open Searchable 7-Category Settings & Extension Hub (`Ctrl+F` filters inside Settings) |
| **`Ctrl+1` .. `Ctrl+9`** | Jump to Transfers (`1`), LinkGrabber (`2`), Converter (`3`), Remote ZIP (`4`), Torrent (`5`), Metalink (`6`), Playlist (`7`), Site Grabber (`8`), Analytics (`9`) |
| **`↑` / `↓` / `Enter`** | Navigate transfer rows and toggle the Slide-Out Inspector Drawer (64-block segment grid) |
| **`Space`** | Pause / Resume focused transfer |
| **`Shift+Click` / `Ctrl+A`** | Contiguous range or full visible batch selection |
| **`/`** | Focus transfer search filter |
| **`Ctrl+B`** | Collapse / expand the Left Navigation Rail |
| **`Esc`** | Close modal → close Inspector Drawer → return to Transfers |

---

## 4. Key Studios

* **Smart Add & Batch Parser (`Ctrl+N`):** Paste one URL, multiple URLs (auto-parsed into a selectable table), a DevTools `Copy as cURL` command, or drop a `.torrent`/`.magnet`/`.ef2` file. Expand **Advanced Options** for HTTP Basic/Bearer auth, custom headers, thread slider (`1–32`), and live Cossack Green checksum validation.
* **Cross-Studio Pipeline:** Completed video/audio rows include an inline **`⚡ Convert to H.265`** chip; completed archives include **`📦 Inspect Archive`**.
* **Queue Scheduler & 7×24 Matrix:** Paint hourly speed zones (Full Speed = Cossack Green, Quiet = Yellow Orange, Paused = English Red) and build extension-to-folder routing rules.
* **Command-Line Interface (`hyperpull-cli.exe`):**
  ```cmd
  hyperpull-cli status
  hyperpull-cli add "https://example.org/file.iso" --lanes 16
  hyperpull-cli list
  hyperpull-cli pause <job-id>
  ```

---

## 5. Uninstalling Cleanly

Uninstall anytime via **Windows Settings → Apps → HyperPull Turbo Download Studio**, by running `HyperPull_Portable_Setup_v12.0.1.exe --uninstall`, or by executing `%LOCALAPPDATA%\HyperPull\App\Uninstall_HyperPull.cmd`. **Your downloaded files in `Downloads\HyperPull` are never deleted.**
