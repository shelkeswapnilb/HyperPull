(() => {
  if (window.__hpStreamBridgeInstalled) return;
  window.__hpStreamBridgeInstalled = true;

  const seenUrls = new Set();
  const postTarget = (location.origin && location.origin !== "null") ? location.origin : "*";

  function resolveUrl(rel, base) {
    try { return new URL(rel, base).href; } catch (_) { return rel; }
  }

  function parseHlsMaster(baseUrl, text) {
    const lines = text.split(/\r?\n/);
    const variants = [];
    let pending = null;
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      if (!line) continue;
      if (line.startsWith("#EXT-X-STREAM-INF:")) {
        const attrs = line.slice(18);
        const bwM = /BANDWIDTH=(\d+)/i.exec(attrs);
        const resM = /RESOLUTION=(\d+)x(\d+)/i.exec(attrs);
        const fpsM = /FRAME-RATE=([\d.]+)/i.exec(attrs);
        pending = {
          bandwidth: bwM ? parseInt(bwM[1], 10) : 0,
          width: resM ? parseInt(resM[1], 10) : 0,
          height: resM ? parseInt(resM[2], 10) : 0,
          fps: fpsM ? Math.round(parseFloat(fpsM[1])) : 0
        };
      } else if (!line.startsWith("#") && pending) {
        const absUrl = resolveUrl(line, baseUrl);
        if (absUrl.startsWith("http")) {
          variants.push({
            url: absUrl,
            bandwidth: pending.bandwidth,
            width: pending.width,
            height: pending.height,
            fps: pending.fps
          });
        }
        pending = null;
      }
    }
    return variants;
  }

  function parseHlsMediaDuration(text) {
    let totalSecs = 0;
    let segCount = 0;
    const re = /#EXTINF:([\d.]+)/gi;
    let m;
    while ((m = re.exec(text)) !== null) {
      const d = parseFloat(m[1]);
      if (isFinite(d) && d > 0) {
        totalSecs += d;
        segCount++;
      }
    }
    return { durationSecs: Math.round(totalSecs), segCount };
  }

  function inspectManifestText(url, text) {
    if (!url || !url.startsWith("http") || !text || text.length < 16 || text.length > 1500000) return;
    const head = text.slice(0, 600).trimStart();
    if (head.startsWith("#EXTM3U")) {
      const isMaster = text.includes("#EXT-X-STREAM-INF:");
      const key = (isMaster ? "M:" : "P:") + url;
      if (seenUrls.has(key)) return;
      seenUrls.add(key);

      if (isMaster) {
        const variants = parseHlsMaster(url, text);
        window.postMessage({
          source: "HP_STREAM_BRIDGE",
          kind: "hls_master",
          url,
          frameUrl: location.href,
          variants
        }, postTarget);
      } else if (text.includes("#EXTINF:")) {
        const info = parseHlsMediaDuration(text);
        if (info.segCount > 0) {
          window.postMessage({
            source: "HP_STREAM_BRIDGE",
            kind: "hls_media",
            url,
            frameUrl: location.href,
            durationSecs: info.durationSecs,
            segCount: info.segCount
          }, postTarget);
        }
      }
    } else if (head.includes("<MPD") && head.includes("urn:mpeg:dash:schema:mpd")) {
      const key = "D:" + url;
      if (seenUrls.has(key)) return;
      seenUrls.add(key);
      window.postMessage({
        source: "HP_STREAM_BRIDGE",
        kind: "dash_manifest",
        url,
        frameUrl: location.href
      }, postTarget);
    }
  }

  const origFetch = window.fetch;
  if (typeof origFetch === "function") {
    window.fetch = function (...args) {
      const p = origFetch.apply(this, args);
      p.then((resp) => {
        try {
          if (!resp || !resp.ok || resp.type === "opaque") return;
          const url = resp.url || (typeof args[0] === "string" ? resolveUrl(args[0], location.href) : (args[0] && args[0].url) || "");
          if (!url || url.includes("googlevideo.com/videoplayback")) return;
          const ct = (resp.headers.get("content-type") || "").toLowerCase();
          const cl = parseInt(resp.headers.get("content-length") || "0", 10);
          if (cl > 1200000) return;
          const looksTextOrManifest =
            ct === "" || ct.includes("mpegurl") || ct.includes("dash+xml") ||
            ct.includes("text/") || ct.includes("octet-stream") || ct.includes("json") ||
            /(\.m3u8|\.m3u|\.mpd|\.txt|master|playlist|index)/i.test(url);
          if (!looksTextOrManifest) return;
          resp.clone().text().then((txt) => inspectManifestText(url, txt)).catch(() => {});
        } catch (_) {}
      }).catch(() => {});
      return p;
    };
  }

  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url) {
    try { this.__hpUrl = resolveUrl(String(url || ""), location.href); } catch (_) { this.__hpUrl = ""; }
    return origOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function () {
    this.addEventListener("load", function () {
      try {
        if (this.status < 200 || this.status >= 400) return;
        const url = this.responseURL || this.__hpUrl || "";
        if (!url || url.includes("googlevideo.com/videoplayback")) return;
        if (this.responseType === "" || this.responseType === "text") {
          inspectManifestText(url, this.responseText || "");
        } else if (this.responseType === "arraybuffer" && this.response && this.response.byteLength > 16 && this.response.byteLength < 1200000) {
          const bytes = new Uint8Array(this.response, 0, Math.min(32, this.response.byteLength));
          const prefix = String.fromCharCode.apply(null, bytes);
          if (prefix.trimStart().startsWith("#EXTM3U") || prefix.includes("<MPD")) {
            const fullText = new TextDecoder("utf-8").decode(this.response);
            inspectManifestText(url, fullText);
          }
        }
      } catch (_) {}
    });
    return origSend.apply(this, arguments);
  };
})();
