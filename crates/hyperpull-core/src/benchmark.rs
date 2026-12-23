use crate::engine::build_header_map;
use crate::security::validate_url_ssrf;
use anyhow::{anyhow, Result};
use futures_util::StreamExt;
use reqwest::header::RANGE;
use reqwest::Client;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_BENCHMARK_URL: &str = "https://speed.cloudflare.com/__down?bytes=26214400";
const SINGLE_SAMPLE_BYTES: u64 = 4 * 1024 * 1024;
const MULTI_SAMPLE_BYTES: u64 = 24 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkReport {
    pub url: String,
    pub lanes_tested: usize,
    pub latency_ms: u64,
    pub single_lane_mbps: f64,
    pub single_lane_mbit: f64,
    pub multi_lane_mbps: f64,
    pub multi_lane_mbit: f64,
    pub speedup_factor: f64,
    pub bytes_sampled: u64,
    pub recommended_lanes: usize,
    pub verdict: String,
}

/// Pure lane-count recommendation engine based on observed 1-socket vs N-socket scaling.
pub fn recommend_lanes_from_benchmark(single_mbps: f64, multi_mbps: f64, lanes_tested: usize) -> (usize, String) {
    let speedup = if single_mbps > 0.05 {
        multi_mbps / single_mbps
    } else {
        1.0
    };
    let rec = if multi_mbps >= 80.0 {
        48
    } else if multi_mbps >= 35.0 {
        32
    } else if multi_mbps >= 15.0 {
        24
    } else if speedup >= 1.6 {
        16
    } else {
        8
    };
    let verdict = if speedup >= 2.0 {
        format!(
            "Multi-socket scaling works great ({:.1}x faster with {} sockets: {:.1} MB/s / {:.0} Mbps). Recommended Default Lanes: {}.",
            speedup,
            lanes_tested,
            multi_mbps,
            multi_mbps * 8.0,
            rec
        )
    } else if multi_mbps > single_mbps * 1.15 {
        format!(
            "Moderate multi-socket gain ({:.1}x faster: {:.1} MB/s / {:.0} Mbps). Recommended Default Lanes: {}.",
            speedup,
            multi_mbps,
            multi_mbps * 8.0,
            rec
        )
    } else {
        format!(
            "Single socket already saturates this link ({:.1} MB/s / {:.0} Mbps). Recommended Default Lanes: {}.",
            multi_mbps.max(single_mbps),
            multi_mbps.max(single_mbps) * 8.0,
            rec
        )
    };
    (rec, verdict)
}

async fn sample_range_in_ram(
    client: &Client,
    url: &str,
    headers: &reqwest::header::HeaderMap,
    start: u64,
    end: u64,
    max_dur: Duration,
    counter: &AtomicU64,
) -> Result<()> {
    let resp = tokio::time::timeout(
        Duration::from_secs(10),
        client
            .get(url)
            .headers(headers.clone())
            .header(RANGE, format!("bytes={start}-{end}"))
            .send(),
    )
    .await
    .map_err(|_| anyhow!("Benchmark connection timed out"))??;

    if !resp.status().is_success() {
        return Err(anyhow!("Benchmark server returned HTTP {}", resp.status()));
    }
    let mut stream = resp.bytes_stream();
    let deadline = Instant::now() + max_dur;
    let mut local = 0u64;
    let cap = (end.saturating_sub(start)) + 1;

    while Instant::now() < deadline && local < cap {
        let rem = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(rem, stream.next()).await {
            Ok(Some(Ok(chunk))) => {
                let take = (chunk.len() as u64).min(cap - local);
                local += take;
                counter.fetch_add(take, Ordering::Relaxed);
            }
            _ => break,
        }
    }
    Ok(())
}

/// Runs a zero-disk-write in-RAM bandwidth benchmark comparing 1 socket vs `lanes` parallel sockets.
pub async fn run_bandwidth_benchmark(
    client: &Client,
    raw_url: Option<&str>,
    raw_headers: &HashMap<String, String>,
    lanes: usize,
    allow_lan: bool,
) -> Result<BenchmarkReport> {
    let target_str = raw_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_BENCHMARK_URL);
    let validated = validate_url_ssrf(target_str, allow_lan).await?;
    let url = validated.to_string();
    let hdrs = build_header_map(raw_headers);
    let lanes_tested = lanes.clamp(4, 48);

    let t_lat = Instant::now();
    let probe_resp = tokio::time::timeout(
        Duration::from_secs(10),
        client
            .get(&url)
            .headers(hdrs.clone())
            .header(RANGE, "bytes=0-0")
            .send(),
    )
    .await
    .map_err(|_| anyhow!("Benchmark probe timed out"))??;
    let latency_ms = t_lat.elapsed().as_millis().max(1) as u64;
    if !probe_resp.status().is_success() {
        return Err(anyhow!("Benchmark URL returned HTTP {}", probe_resp.status()));
    }
    let remote_total = probe_resp
        .headers()
        .get(reqwest::header::CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|cr| cr.split('/').nth(1))
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or_else(|| probe_resp.content_length())
        .unwrap_or(MULTI_SAMPLE_BYTES);

    let single_target = SINGLE_SAMPLE_BYTES.min(remote_total.max(1));
    let single_counter = Arc::new(AtomicU64::new(0));
    let t1 = Instant::now();
    sample_range_in_ram(
        client,
        &url,
        &hdrs,
        0,
        single_target.saturating_sub(1),
        Duration::from_secs(4),
        &single_counter,
    )
    .await?;
    let dt1 = t1.elapsed().as_secs_f64().max(0.05);
    let b1 = single_counter.load(Ordering::Relaxed);
    let single_mbps = (b1 as f64 / 1_048_576.0) / dt1;

    let multi_target = MULTI_SAMPLE_BYTES.min(remote_total.max(1));
    let multi_counter = Arc::new(AtomicU64::new(0));
    let slice_len = (multi_target / lanes_tested as u64).max(16 * 1024);
    let t2 = Instant::now();
    let mut handles = Vec::with_capacity(lanes_tested);
    for idx in 0..lanes_tested {
        let s = (idx as u64) * slice_len;
        if s >= multi_target {
            break;
        }
        let e = if idx + 1 == lanes_tested {
            multi_target - 1
        } else {
            (s + slice_len - 1).min(multi_target - 1)
        };
        let c = client.clone();
        let u = url.clone();
        let h = hdrs.clone();
        let ctr = multi_counter.clone();
        handles.push(tokio::spawn(async move {
            let _ = sample_range_in_ram(&c, &u, &h, s, e, Duration::from_secs(7), &ctr).await;
        }));
    }
    for h in handles {
        let _ = h.await;
    }
    let dt2 = t2.elapsed().as_secs_f64().max(0.05);
    let b2 = multi_counter.load(Ordering::Relaxed);
    let multi_mbps = (b2 as f64 / 1_048_576.0) / dt2;

    let speedup_factor = if single_mbps > 0.05 {
        ((multi_mbps / single_mbps) * 100.0).round() / 100.0
    } else {
        1.0
    };
    let (recommended_lanes, verdict) = recommend_lanes_from_benchmark(single_mbps, multi_mbps, lanes_tested);

    Ok(BenchmarkReport {
        url,
        lanes_tested,
        latency_ms,
        single_lane_mbps: (single_mbps * 100.0).round() / 100.0,
        single_lane_mbit: (single_mbps * 8.0 * 10.0).round() / 10.0,
        multi_lane_mbps: (multi_mbps * 100.0).round() / 100.0,
        multi_lane_mbit: (multi_mbps * 8.0 * 10.0).round() / 10.0,
        speedup_factor,
        bytes_sampled: b1.saturating_add(b2),
        recommended_lanes,
        verdict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_recommend_lanes_scaling_tiers() {
        let (l_fast, v_fast) = recommend_lanes_from_benchmark(12.0, 95.0, 32);
        assert_eq!(l_fast, 48);
        assert!(v_fast.contains("faster"));

        let (l_mid, _) = recommend_lanes_from_benchmark(5.0, 22.0, 16);
        assert_eq!(l_mid, 24);

        let (l_sat, v_sat) = recommend_lanes_from_benchmark(8.0, 8.2, 16);
        assert_eq!(l_sat, 8);
        assert!(v_sat.contains("Single socket"));
    }
}
