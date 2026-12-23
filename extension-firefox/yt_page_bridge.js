(() => {
  function extractPlayerResponse() {
    try {
      const player = document.getElementById("movie_player");
      if (player && typeof player.getPlayerResponse === "function") {
        const pr = player.getPlayerResponse();
        if (pr && pr.videoDetails && pr.streamingData) return pr;
      }
    } catch (_) {}
    try {
      if (window.ytInitialPlayerResponse && window.ytInitialPlayerResponse.streamingData) {
        return window.ytInitialPlayerResponse;
      }
    } catch (_) {}
    return null;
  }

  function sanitizeFormat(f) {
    return {
      itag: f.itag || 0,
      mimeType: f.mimeType || "",
      width: f.width || 0,
      height: f.height || 0,
      fps: f.fps || 0,
      bitrate: f.bitrate || f.averageBitrate || 0,
      contentLength: parseInt(f.contentLength || "0", 10) || 0,
      qualityLabel: f.qualityLabel || "",
      audioQuality: f.audioQuality || "",
      audioTrack: f.audioTrack?.displayName || "",
      url: typeof f.url === "string" && f.url.startsWith("http") ? f.url : null
    };
  }

  function publishIfReady() {
    const pr = extractPlayerResponse();
    if (!pr || !pr.videoDetails || !pr.streamingData) return false;
    const vid = pr.videoDetails.videoId || "";
    if (!vid) return false;

    // Make sure player response matches the current URL videoId (avoid stale SPA data)
    try {
      const u = new URL(location.href);
      const urlVid = u.searchParams.get("v") || (u.pathname.startsWith("/shorts/") ? u.pathname.split("/")[2] : "");
      if (urlVid && urlVid !== vid) return false;
    } catch (_) {}

    const rawFormats = [
      ...(pr.streamingData.formats || []),
      ...(pr.streamingData.adaptiveFormats || [])
    ].map(sanitizeFormat);

    const thumbnails = (pr.videoDetails.thumbnail?.thumbnails || []).map((t) => ({
      url: t.url || "",
      width: t.width || 0,
      height: t.height || 0
    }));

    const captions = (pr.captions?.playerCaptionsTracklistRenderer?.captionTracks || []).slice(0, 6).map((c) => ({
      lang: c.languageCode || "en",
      name: c.name?.simpleText || c.languageCode || "Subtitles",
      url: c.baseUrl ? (c.baseUrl + "&fmt=vtt") : ""
    })).filter((c) => c.url);

    window.postMessage(
      {
        source: "HP_YT_MAIN",
        videoId: vid,
        payload: {
          title: pr.videoDetails.title || document.title,
          duration: parseInt(pr.videoDetails.lengthSeconds || "0", 10) || 0,
          formats: rawFormats,
          thumbnails,
          captions
        }
      },
      location.origin
    );
    return true;
  }

  // Respond immediately whenever content.js asks
  window.addEventListener("message", (ev) => {
    if (ev.source === window && ev.origin === location.origin && ev.data?.source === "HP_YT_REQ") {
      publishIfReady();
    }
  });

  // Fire on initial load + YouTube SPA navigation events
  window.addEventListener("yt-navigate-finish", () => {
    setTimeout(publishIfReady, 60);
    setTimeout(publishIfReady, 300);
  });
  window.addEventListener("yt-page-data-updated", () => {
    publishIfReady();
  });

  // Poll briefly during first 3 seconds for initial player hydration
  if (!publishIfReady()) {
    let tries = 0;
    const t = setInterval(() => {
      tries++;
      if (publishIfReady() || tries >= 15) clearInterval(t);
    }, 150);
  }
})();
