# HyperPull Local REST API, JSON-RPC & MCP Server Reference (`v12.7.1`)

HyperPull's Rust core (`hyperpull-core.exe`) binds strictly to **`http://127.0.0.1:49217`** — zero external exposure unless you explicitly enable the PIN-protected LAN Remote or ephemeral Wi-Fi QR Audio Share.

---

## 1. Authentication & Security Headers

Every authenticated endpoint under `/api/v1/*` and `/mcp` requires:
* **`Authorization: Bearer <TOKEN>`** — 256-bit CSPRNG session token stored at `%LOCALAPPDATA%\HyperPull\session.token` (rotated on each engine startup, verified in constant time via `subtle::ConstantTimeEq`).
* **`Host: 127.0.0.1:49217`** — strict DNS-rebinding guard.
* **`Origin`** *(when sent by browsers)* — must match `http://127.0.0.1:49217` or an allowlisted browser extension ID.

### Loading Your Session Token in PowerShell
```powershell
$Token = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token").Trim()
$Headers = @{ Authorization = "Bearer $Token" }
```

---

## 2. Opt-In Local MCP Server (`POST /mcp` · Protocol `2024-11-05`)

HyperPull implements the **Model Context Protocol (`2024-11-05`)** over JSON-RPC 2.0 so local AI assistants (**VS Code Copilot**, **Claude Desktop**, **Cursor**, or **Ollama** agents) can inspect transfers, probe streams, and queue downloads safely.

> [!IMPORTANT]
> The MCP endpoint is **disabled by default**. Enable it inside HyperPull via **More Tools → Debrid Vault & MCP Server → Enable Localhost MCP Endpoint** (or set `"mcp_server_enabled": true` via `POST /api/v1/settings`).

### Client Configuration JSON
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

### Supported MCP Methods
* `initialize` — Returns `protocolVersion: "2024-11-05"`, `capabilities.tools`, and `serverInfo` (`hyperpull-mcp` `12.7.0`).
* `ping` / `notifications/initialized` — Returns `{}`.
* `tools/list` — Returns schemas for all 5 registered tools.
* `tools/call` — Executes one of the 5 tools below and wraps the JSON output in a standard MCP text content block.

### Registered MCP Tools (5)

| Tool Name | Required Args | Optional Args | Description |
|---|---|---|---|
| `hyperpull_list_downloads` | *(none)* | `status` (`Downloading`, `Completed`, `Paused`, `Queued`, `Error`), `limit` (`1..100`, default `25`) | Lists current downloads with live progress, speed, status, and saved path |
| `hyperpull_add_download` | `url` | `filename`, `lanes` (`1..64`) | Queues a direct HTTP/HTTPS, HLS/DASH, YouTube, or magnet link into the 64-lane engine |
| `hyperpull_pause_or_resume` | `id`, `action` (`pause` \| `resume`) | *(none)* | Pauses or resumes a download job by UUID |
| `hyperpull_get_analytics` | *(none)* | *(none)* | Returns aggregate transfer volume, peak speed, and active Win32 IPv4 network interfaces |
| `hyperpull_probe_media` | `url` | *(none)* | Probes an audio/video URL for resolutions, bitrates, and container formats without downloading |

### Example: Testing `tools/list` & `tools/call` in PowerShell
```powershell
$Token = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token").Trim()
$Headers = @{ Authorization = "Bearer $Token" }

# 1. List registered MCP tools
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:49217/mcp" `
  -Headers $Headers -ContentType "application/json" `
  -Body '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}'

# 2. Call hyperpull_list_downloads (top 10 active/completed)
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:49217/mcp" `
  -Headers $Headers -ContentType "application/json" `
  -Body '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"hyperpull_list_downloads","arguments":{"limit":10}}}'
```

---

## 3. aria2-Compatible JSON-RPC 2.0 (`POST /jsonrpc`)

Tools that already speak the `aria2` RPC protocol can connect directly to `http://127.0.0.1:49217/jsonrpc` using either `Authorization: Bearer <TOKEN>` or the standard aria2 first parameter `"token:<TOKEN>"`.

**Supported Methods (12):**
`aria2.addUri` · `aria2.pause` · `aria2.pauseAll` · `aria2.unpause` · `aria2.unpauseAll` · `aria2.remove` · `aria2.tellActive` · `aria2.tellWaiting` · `aria2.tellStopped` · `aria2.getGlobalStat` · `aria2.getVersion` · `system.listMethods`

```powershell
$Token = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token").Trim()
$Body = @{
  jsonrpc = "2.0"
  id      = "hp-1"
  method  = "aria2.addUri"
  params  = @("token:$Token", @("https://releases.ubuntu.com/24.04/ubuntu-24.04-desktop-amd64.iso"))
} | ConvertTo-Json -Depth 4

Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:49217/jsonrpc" -ContentType "application/json" -Body $Body
```

---

## 4. Core REST API Endpoints (`/api/v1/*`)

### Transfers, Live SSE & Mid-Download Preview
| Method & Endpoint | Purpose |
|---|---|
| `GET /api/v1/downloads` | List all transfer jobs (sorted newest first) |
| `POST /api/v1/downloads` | Queue a new HTTP/HTTPS, HLS/DASH, YouTube, FTP, WebDAV, or Magnet transfer |
| `DELETE /api/v1/downloads/{id}` | Remove job (`?delete_file=true` removes local file) |
| `POST /api/v1/downloads/{id}/{pause\|resume\|rename\|move\|priority\|lanes\|speed-limit\|queue\|tags\|mirrors\|refresh-url\|verify-checksum\|extract\|stop-dvr}` | Per-job lifecycle & metadata controls |
| `POST /api/v1/downloads/{id}/sequential` | Toggle Head+Tail sequential priority (`{"enabled": true}`) for mid-download playback |
| `GET /api/v1/downloads/{id}/stream?token=<TOKEN>` | Localhost HTTP `Range` (`206 Partial Content`) stream of partial or completed media |
| `GET /api/v1/events?token=<TOKEN>` | Real-time Server-Sent Events (SSE) queue & 64-block segment map stream |
| `POST /api/v1/downloads/{pause-all\|resume-all\|clear-finished\|retry-failed}` | Bulk queue operations |

### Zero-Copy CUDA NVENC Media Converter
| Method & Endpoint | Purpose |
|---|---|
| `GET /api/v1/convert/scan` | Scan `Downloads\HyperPull` for local video/audio files |
| `GET /api/v1/convert/jobs` | List active, paused, and completed FFmpeg jobs with live `%`, speed (`18.4x`), ETA & space saved |
| `POST /api/v1/convert/start` | Queue encodes (`paths`, `preset`, `target_format`, `video_codec`, `crf`, `scale`, `delete_source`, `keep_smaller_original`, `quality_first`) |
| `POST /api/v1/convert/jobs/{id}/{pause\|resume\|cancel}` | Per-job Win32 `NtSuspendProcess` pause/resume or instant cancel + temp cleanup |
| `POST /api/v1/convert/action/{pause-all\|resume-all\|cancel-all}` | Queue-wide converter pause, resume, or cancel |

### Music Studio v2 & Pro Audio AI Suite
| Method & Endpoint | Purpose |
|---|---|
| `POST /api/v1/audio/probe` | Extract 240-bar waveform, Auto-Chorus 30s window, tags, codec & embedded cover art |
| `POST /api/v1/audio/fetch-url` | Download audio + thumbnail directly from URL into `Downloads\HyperPull\Audio` |
| `GET /api/v1/audio/metadata/search?q=...` | Search MusicBrainz (CC0) & iTunes Catalog for posters and credits |
| `GET /api/v1/audio/lyrics/search?q=...&artist=...` | Query open-source LRCLIB for timestamped `.lrc` synced lyrics |
| `POST /api/v1/audio/process` | Export trimmed/cut-middle/lossless (`-c:a copy`)/DSP/speed/pitch/reverb track + `.lrc` sidecar |
| `POST /api/v1/audio/share` | Create a 30-min auto-expiring LAN Wi-Fi QR download link (`http://<LAN_IP>:49219/dl/{id}`) |
| `GET /api/v1/audio/pro-tools` | Detect `ffmpeg`, `fpcalc`, `demucs`, `audio-separator`, and `rclone` |
| `POST /api/v1/audio/stems` | Separate 2/4/6 stems (CUDA Demucs / UVR5 / instant FFmpeg Mid-Side Vocal Remover) |
| `POST /api/v1/audio/fingerprint` | Chromaprint `fpcalc` + AcoustID acoustic song identification |
| `POST /api/v1/audio/batch-tag` | Lossless batch metadata update + EBU R128 ReplayGain 2.0 + mask renaming |
| `POST /api/v1/audio/merge` | Crossfade audio merger (`0–8s` triangular crossfade + loudnorm) |
| `POST /api/v1/audio/denoise` | Neural (DeepFilterNet / RNNoise) or 6-stage Studio Voice Restoration denoise |
| `POST /api/v1/audio/master-match` | 3-band spectral + EBU R128 reference-track auto-mastering |

### Multi-Track Muxer, Chapters, Social, Torrent, Debrid & System
| Method & Endpoint | Purpose |
|---|---|
| `POST /api/v1/streams/inspect` & `/api/v1/streams/mux` | Inspect HLS/DASH tracks and mux video + multiple audio languages + soft subtitles losslessly |
| `POST /api/v1/chapters/probe` & `/api/v1/chapters/split` | Probe embedded chapters via `ffprobe` and split into numbered, tagged files |
| `POST /api/v1/social/inspect` & `/api/v1/social/download` | Inspect & download Instagram Reels/Carousels/Stories/Avatars, X, TikTok & Reddit with jitter |
| `POST /api/v1/torrent/search` & `/api/v1/torrent/inspect` | Zero-API public torrent search (Archive.org + public index) and `.torrent`/magnet file-tree parser |
| `GET/POST /api/v1/debrid/accounts`, `POST /api/v1/debrid/{verify\|unrestrict}` | DPAPI-encrypted Real-Debrid / AllDebrid / TorBox vault & 64-lane link unrestrictor |
| `GET /api/v1/network/interfaces` | Enumerate active Windows IPv4 adapters via `iphlpapi` for Multi-NIC bonding |
| `GET /api/v1/system/status` | Live tool availability, NVENC status, free disk, Battery Guard & Metered Hotspot telemetry |
| `GET /api/v1/system/toolchain` | Unified 9-tool health & version report with install commands |
| `POST /api/v1/system/transport-probe` | Probe any URL for HTTP/2 ALPN, HTTP/3 QUIC (`Alt-Svc`), 64-lane Range & Zstd/Brotli/Gzip |
| `POST /api/v1/system/benchmark` | In-RAM multi-mirror speed benchmark (`Cloudflare → Hetzner → OVH` auto-failover) |
