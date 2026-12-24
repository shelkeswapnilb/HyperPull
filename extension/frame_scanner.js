(() => {
  const reported = new Set();
  const MEDIA_URL_RE = /\.(mp4|m3u8|mpd|webm|mkv|mov|mp3|m4a|flac|ogg|opus|glb|gltf|obj|fbx|stl|usdz)(\?|$)/i;
  const PHP_STREAM_RE = /(remote_control\.php|get_file|stream\.php|video\.php|download\.php|play\.php|media\.php)/i;
  let dead = false;
  let pollTimer = null;
  let obs = null;

  function isAlive() {
    if (dead) return false;
    try {
      return Boolean(chrome && chrome.runtime && chrome.runtime.id);
    } catch (_) {
      teardown();
      return false;
    }
  }

  function teardown() {
    dead = true;
    if (pollTimer !== null) { clearInterval(pollTimer); pollTimer = null; }
    if (obs) { try { obs.disconnect(); } catch (_) {} obs = null; }
  }

  function reportUrl(rawUrl, kind, mimeHint) {
    if (!isAlive()) return;
    if (!rawUrl || !rawUrl.startsWith("http") || rawUrl.startsWith("blob:")) return;
    if (rawUrl.includes("googlevideo.com/videoplayback")) return;
    if (reported.has(rawUrl)) return;
    reported.add(rawUrl);
    try {
      chrome.runtime.sendMessage(
        {
          type: "DOM_MEDIA_FOUND",
          url: rawUrl,
          kind: kind || "video",
          mime: mimeHint || (kind === "audio" ? "audio/mpeg" : "video/mp4"),
          frameUrl: location.href
        },
        () => {
          if (chrome.runtime && chrome.runtime.lastError) {
            if (/invalidated/i.test(chrome.runtime.lastError.message || "")) teardown();
          }
        }
      );
    } catch (_) {
      teardown();
    }
  }

  function scanFrame() {
    if (!isAlive()) return;
    for (const v of document.querySelectorAll("video")) {
      const src = v.currentSrc || v.src || v.getAttribute("data-src");
      if (src) reportUrl(src, "video", "video/mp4");
      for (const s of v.querySelectorAll("source")) {
        const ss = s.src || s.getAttribute("src");
        if (ss) reportUrl(ss, "video", s.type || "video/mp4");
      }
    }
    for (const a of document.querySelectorAll("audio")) {
      const src = a.currentSrc || a.src;
      if (src) reportUrl(src, "audio", "audio/mpeg");
      for (const s of a.querySelectorAll("source")) {
        const ss = s.src || s.getAttribute("src");
        if (ss) reportUrl(ss, "audio", s.type || "audio/mpeg");
      }
    }

    try {
      const entries = performance.getEntriesByType("resource");
      for (const e of entries) {
        const name = e.name || "";
        if (!name.startsWith("http") || reported.has(name)) continue;
        if (e.initiatorType === "video" || e.initiatorType === "audio") {
          reportUrl(name, e.initiatorType === "audio" ? "audio" : "video", e.initiatorType === "audio" ? "audio/mpeg" : "video/mp4");
        } else if (MEDIA_URL_RE.test(name) || PHP_STREAM_RE.test(name)) {
          if (e.transferSize === 0 || e.transferSize > 131072 || name.includes(".m3u8") || name.includes(".mpd")) {
            reportUrl(name, "video", name.includes(".m3u8") ? "HLS (.m3u8 -> MP4)" : "video/mp4");
          }
        }
      }
    } catch (_) {}
  }


  window.addEventListener("message", (ev) => {
    if (!isAlive() || ev.source !== window || !ev.data || ev.data.source !== "HP_STREAM_BRIDGE") return;
    try {
      chrome.runtime.sendMessage({
        type: "HLS_PLAYLIST_CAPTURED",
        kind: ev.data.kind,
        url: ev.data.url,
        frameUrl: ev.data.frameUrl || location.href,
        variants: ev.data.variants || [],
        durationSecs: ev.data.durationSecs || 0,
        segCount: ev.data.segCount || 0
      }, () => { void chrome.runtime.lastError; });
    } catch (_) {}
  });

  scanFrame();
  obs = new MutationObserver(() => scanFrame());
  if (document.documentElement) {
    obs.observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: ["src"] });
  }
  pollTimer = setInterval(scanFrame, 2000);
})();
