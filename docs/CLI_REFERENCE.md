# HyperPull CLI Reference (`hyperpull-cli.exe` · `v12.7.1`)

`hyperpull-cli.exe` is a lightweight native Rust command-line companion installed inside `%LOCALAPPDATA%\HyperPull\App\`. It reads your active session token from `%LOCALAPPDATA%\HyperPull\session.token` automatically and communicates over `127.0.0.1:49217` with sub-millisecond latency.

> [!TIP]
> Add `%LOCALAPPDATA%\HyperPull\App` to your Windows User `PATH` so you can invoke `hyperpull-cli` from any PowerShell or Windows Terminal tab.

---

## Quick Command Summary (All 18 Commands)

| Command | Aliases | Syntax & Options | Description |
|---|---|---|---|
| `add` | — | `hyperpull-cli add <url\|magnet> [-n 1-64] [-d PATH] [-c HASH] [-t TAG] [-m URL] [-p high\|normal\|low] [-q QUEUE] [--preview]` | Queue a download into the active HyperPull engine |
| `list` | `ls` | `hyperpull-cli list [--json]` | Print active, queued, paused, and completed transfers |
| `pause` | — | `hyperpull-cli pause <id\|all>` | Pause a specific job by UUID or pause all active transfers |
| `resume` | — | `hyperpull-cli resume <id\|all> [--force]` | Resume a paused job (`--force` bypasses schedule window) |
| `remove` | `rm` | `hyperpull-cli remove <id> [--delete-file]` | Remove job from queue (optionally deleting the file on disk) |
| `priority` | — | `hyperpull-cli priority <id> <high\|normal\|low>` | Change queue dispatch priority (`2` = high, `1` = normal, `0` = low) |
| `refresh` | — | `hyperpull-cli refresh <id> <new-url\|curl> [--force]` | Hot-swap an expired CDN link while preserving partial downloaded bytes |
| `curl` | — | `hyperpull-cli curl "curl 'https://...' -H 'Cookie: ...'"` | Import a copied Chrome/Firefox "Copy as cURL" command directly |
| `rename` | — | `hyperpull-cli rename <id> <new-filename>` | Rename a queued or completed download cleanly on disk |
| `move` | `mv` | `hyperpull-cli move <id> <dest-dir>` | Move a completed file to a new directory and update SQLite history |
| `queues` | — | `hyperpull-cli queues` | List configured named queues, concurrency caps, and schedules |
| `storage` | — | `hyperpull-cli storage` | Show category disk footprint and orphan temp fragment summary |
| `benchmark` | `bench` | `hyperpull-cli benchmark [url] [--lanes 4-48]` | Run an in-RAM multi-mirror bandwidth benchmark (`Cloudflare → Hetzner → OVH`) |
| `export-ef2` | — | `hyperpull-cli export-ef2` | Export the current queue in IDM-compatible `.ef2` format to stdout |
| `webdav` | — | `hyperpull-cli webdav <webdav-url>` | Browse and list files on a remote WebDAV / Nextcloud directory |
| `check-update` | — | `hyperpull-cli check-update` | Check GitHub Releases for a newer HyperPull version |
| `retry-failed` | — | `hyperpull-cli retry-failed` | Re-queue all transfers currently in `Error` state |
| `status` | — | `hyperpull-cli status` | Display engine health, FFmpeg/NVENC/yt-dlp/aria2c status, disk space & power guard |

---

## Detailed `add` Flags

| Flag | Short | Type | Example | Notes |
|---|---|---|---|---|
| `--lanes` | `-n` | `1..64` | `--lanes 32` | Override parallel TCP socket count for this job |
| `--dir` | `-d` | `PATH` | `--dir "D:\ISOs"` | Custom save directory for this transfer |
| `--checksum` | `-c` | `HASH` | `-c sha256:e3b0c4...` | Auto-verify `sha256:`, `sha1:`, or `md5:` upon completion |
| `--tag` | `-t` | `STRING` | `-t linux -t iso` | Repeatable — attaches one or more tags |
| `--mirror` | `-m` | `URL` | `-m https://mirror2...` | Repeatable — pools extra mirror URLs for multi-mirror Turbo-TCP |
| `--priority` | `-p` | `high\|normal\|low` | `-p high` | Also accepts `2`, `1`, `0` |
| `--queue` | `-q` | `QUEUE_ID` | `-q overnight` | Assign to a named queue created in Queue Scheduler |
| `--preview` | `--sequential` | flag | `--preview` | Enables Head+Tail sequential priority for instant mid-download playback |

---

## Exit Codes
* **`0`** — Command completed successfully.
* **`1`** — HyperPull engine is not running (`session.token` missing) or API returned an HTTP error.
* **`2`** — Invalid CLI argument or missing required parameter.

---

## PowerShell Automation Recipes

### 1. Batch-Queue a List of URLs with 32 Lanes & Custom Tag
```powershell
Get-Content .\urls.txt | Where-Object { $_.Trim() -ne "" } | ForEach-Object {
    hyperpull-cli add $_ --lanes 32 --tag batch-import --priority high
}
```

### 2. Inspect Live Queue Programmatically with `ConvertFrom-Json`
```powershell
$jobs = hyperpull-cli list --json | ConvertFrom-Json
$jobs | Where-Object { $_.status -eq "Downloading" } |
    Select-Object filename, status, @{N="MBps";E={[math]::Round($_.speed_bps / 1MB, 2)}}, active_sockets |
    Format-Table -AutoSize
```

### 3. Export Queue to IDM `.ef2` File for Portable Backup
```powershell
hyperpull-cli export-ef2 | Out-File -FilePath ".\hyperpull_queue.ef2" -Encoding utf8
```
