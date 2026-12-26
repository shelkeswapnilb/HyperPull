# Performance Architecture & Compression Benchmarks (`v12.7.1`)

This document outlines the engineering design behind HyperPull's throughput, GPU transcoding efficiency, and low resource footprint, along with reproducible commands so you can verify numbers on your own hardware.

---

## 1. Size-First CUDA NVENC vs. Unconstrained VBR (`TS → MP4`)

Low-bitrate HLS `.ts` captures (~`850–1,100 kbps` H.264) frequently contain compression noise. When passed to unconstrained NVENC VBR (`-cq 24 -b:v 0` with no `-maxrate`), the encoder spends extra bits faithfully reproducing macroblocks — often **doubling** the file size.

HyperPull `v12.4.0+` eliminates this by probing every file's true bitrate (`src_bytes * 8 / duration_secs / 1000`) **before** building the FFmpeg pipeline and applying a mode-appropriate rate policy:

| Converter Mode | Default CQ | Video Bitrate Cap | Audio Bitrate | Cross-Container Bloat Guard | Best For |
|---|---:|---|---:|---|---|
| **Size First (Default)** | `CQ 29` | `~72%` of source video kbps (`-maxrate` / `-bufsize`) | `96k` AAC | **Active (`96%` ceiling → auto lossless remux)** | Everyday `.ts`/`.mkv` → `.mp4` shrinking without bloat |
| **Max Compact** | `CQ 33` | `~58%` of source video kbps | `96k` AAC | **Active (`96%` ceiling → auto lossless remux)** | Archival storage savings on large collections |
| **Quality First** | `CQ 20` | **Unconstrained VBR** (no cap) | `192k` AAC / `160k` Opus / `256k` MP3 | Bypassed intentionally | Master clips & high-bitrate archival preservation |
| **Lossless Remux** | N/A | `0%` re-encode (`-c copy` + `-bsf:a aac_adtstoasc`) | Original (`copy`) | Always `~4–7%` smaller than `.ts` | Instant `<2s` container swap (`TS`/`MKV` → `MP4`) |

### Reference Measurement (RTX 3070 Ti · 881.8 MB Disguised `.ts` · 2h 10m ~945 kbps)
| Method | Output Size | Delta vs. Source | Wall Time | GPU Path |
|---|---:|---:|---:|---|
| Naive Unconstrained `hevc_nvenc -cq 24 -b:v 0` | `1.87 GB` | `+112%` (Bloated) | `54s` | Hybrid |
| **HyperPull Size-First (`CQ 29` + dynamic `-maxrate` + `p6 multipass qres`)** | **`~512 MB`** | **`-41.9%`** | **`48.2s`** | **Zero-Copy CUDA** |
| **HyperPull Lossless Remux (`-c copy` + BMP-TS strip)** | **`~830 MB`** | **`-5.9%`** | **`1.8s`** | **Stream Copy** |

---

## 2. Zero-Copy CUDA Pipeline & 3× Parallel GPU Queue

Most desktop wrappers decode frames on the GPU, copy uncompressed YUV frames back across PCIe to system RAM for `scale`, and re-upload them to NVENC — bottlenecking throughput to ~`8x` realtime.

HyperPull keeps the entire pipeline resident in GPU VRAM:
```text
NVDEC (-hwaccel cuda -hwaccel_output_format cuda)
  -> scale_cuda=-2:<height>:format=nv12
  -> hevc_nvenc -preset p6 -multipass qres -bf 3 -b_ref_mode middle -rc-lookahead 20
```
* **3× Concurrent Encode Slots:** RTX Ampere/Ada/Blackwell GPUs support 3+ concurrent NVENC sessions; HyperPull saturates all 3 slots in parallel while exposing per-job **Win32 `NtSuspendProcess` Pause/Resume** (dropping paused job GPU load to `0%`).
* **Automatic Hybrid Fallback:** If an unusual 10-bit 4:2:2 or non-NVDEC stream fails zero-copy CUDA, HyperPull seamlessly retries Hybrid NVENC (`-hwaccel auto -pix_fmt yuv420p`) and then CPU (`libx265` / `libx264`).

---

## 3. Multi-Lane Disk I/O & Network Acceleration

| Subsystem | Engineering Choice | Practical Benefit |
|---|---|---|
| **Work-Stealing Range Allocator** | Dynamic 1–64 sockets; when a fast lane finishes, it bisects the slowest active segment | Eliminates "99% tail stall" caused by one throttled CDN edge connection |
| **512 KB Coalesced `DiskWriter`** | Bounded `mpsc` channel writing aligned `512 KB` sequential blocks | Prevents SSD random-write thrashing at `100+ MB/s` across 64 lanes |
| **Multi-NIC Bonding (`iphlpapi`)** | Round-robin `.local_address(Ipv4Addr)` across 2+ active adapters | Aggregates Ethernet + Wi-Fi + USB 5G tether bandwidth on multi-range files |
| **Multi-Mirror Speed Benchmark** | Auto-failover `Cloudflare → Hetzner Ashburn → OVH Proof` in RAM (zero disk writes) | Accurate throughput testing even when one CDN returns `HTTP 429` |
| **Virtualized 60 FPS Queue UI** | Windowed DOM rendering + `350ms` SSE diff updates | Smooth scrolling across `2,500+` transfer history items |

---

## 4. Reproduce Benchmarks on Your PC

```powershell
# 1. Run HyperPull's built-in in-RAM multi-mirror bandwidth benchmark (16 lanes)
hyperpull-cli benchmark --lanes 16

# 2. Probe any server for HTTP/2 ALPN, HTTP/3 QUIC (Alt-Svc), 64-lane Range & Zstd/Brotli
$tok = (Get-Content "$env:LOCALAPPDATA\HyperPull\session.token").Trim()
Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:49217/api/v1/system/transport-probe" `
  -Headers @{ Authorization = "Bearer $tok" } -ContentType "application/json" `
  -Body '{"url":"https://speed.cloudflare.com/__down?bytes=1024"}'
```
