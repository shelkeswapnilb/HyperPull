# Dependencies & Toolchain Reference

## 1. Compile-Time Toolchain (Developers Only)

| Tool | Requirement | Install Command |
|---|---|---|
| **Rust (stable, 2021 edition)** | Required to compile `hyperpull-core`, `hyperpull-host`, and `hyperpull-cli` | `winget install Rustlang.Rustup` |
| **Windows .NET Framework 4.x (`csc.exe`)** | Built into Windows 10/11 (`C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe`) — compiles `HyperPull.exe` and `HyperPull_Portable_Setup_v12.1.0.exe` | Pre-installed on Windows |
| **PowerShell 5.1+** | Built into Windows — archives MV3 extension folders during installer packaging | Pre-installed on Windows |

## 2. Rust Crate Dependencies (`Cargo.toml`)

All crates are pinned via Cargo SemVer and compiled into static Windows executables with LTO enabled (`opt-level = 3`, `lto = "fat"`, `strip = true`):

| Crate | Purpose | License |
|---|---|---|
| `tokio` (`1`, `full`) | Async I/O runtime, timers, multi-lane task scheduling | MIT |
| `reqwest` (`0.12`, `rustls-tls`, `http2`, `stream`, `socks`, `json`) | Pure-Rust TLS HTTP/1.1 & HTTP/2 client with SOCKS5 support | MIT / Apache-2.0 |
| `axum` (`0.8`) | Local REST API, SSE live telemetry stream, and JSON-RPC server | MIT |
| `rusqlite` (`0.32`, `bundled`) | Embedded SQLite WAL database (statically bundled, zero DLL dependencies) | MIT |
| `serde` / `serde_json` (`1`) | JSON serialization for REST API, settings, and Native Messaging IPC | MIT / Apache-2.0 |
| `parking_lot` (`0.12`) | Low-overhead mutexes and read-write locks | MIT / Apache-2.0 |
| `sha2` (`0.10`), `hex` (`0.4`), `crc32fast` (`1`) | File integrity verification (SHA-256) and archive CRC validation | MIT / Apache-2.0 |
| `getrandom` (`0.2`), `subtle` (`2.6`) | OS CSPRNG session tokens and constant-time token comparison | MIT / Apache-2.0 |
| `flate2` (`1`), `roxmltree` (`0.20`), `url` (`2.5`) | Remote ZIP deflate parsing, Metalink/RSS/DASH XML parsing, URL validation | MIT / Apache-2.0 |
| `directories` (`5`), `uuid` (`1`), `bytes` (`1`), `futures-util` (`0.3`), `anyhow` (`1`), `tracing` (`0.1`) | Cross-version AppData paths, UUIDs, zero-copy buffers, structured logging | MIT / Apache-2.0 |

## 3. Optional Runtime CLI Dependencies (Auto-Installed by Portable Setup)

HyperPull's core HTTP/HTTPS/FTP/WebDAV/HLS/DASH/Remote-ZIP/Metalink engine works with **zero external dependencies**. The following optional tools unlock additional features and are automatically discovered from `PATH`, WinGet, Scoop, or next to `HyperPull.exe`:

| Tool | Unlocks | WinGet Package ID | Fallback if Missing |
|---|---|---|---|
| **FFmpeg** (`ffmpeg.exe`) | H.265/NVENC Converter, DASH/YouTube A+V muxing, `.ts` → `.mp4` compression, MP3/FLAC extraction | `Gyan.FFmpeg` | Direct downloads still work; DASH streams save separate video/audio files |
| **yt-dlp** (`yt-dlp.exe`) | Format probing & downloading across 1,000+ video/audio platforms, subtitles, SponsorBlock | `yt-dlp.yt-dlp` | Browser extension still sniffs direct MP4/HLS/DASH streams natively |
| **aria2c** (`aria2c.exe`) | BitTorrent DHT/PEX and Magnet URI downloads | `aria2.aria2` | `.torrent` inspection & file-tree still work via pure-Rust Bencode parser |
| **7-Zip** (`7z.exe`) | Password-protected `.zip`/`.7z`/`.rar` auto-extraction | `7zip.7zip` | Falls back to built-in Windows 11 `tar.exe` for standard archives |
| **Deno / Node.js** | Enhanced JavaScript extraction for `yt-dlp` | `DenoLand.Deno` | Optional |
