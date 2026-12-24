(() => {
  let extDead = false;
  let navPollTimer = null;

  function isExtAlive() {
    if (extDead) return false;
    try {
      return Boolean(chrome && chrome.runtime && chrome.runtime.id);
    } catch (_) {
      extDead = true;
      return false;
    }
  }

  function cleanupDeadContext() {
    extDead = true;
    if (navPollTimer !== null) {
      clearInterval(navPollTimer);
      navPollTimer = null;
    }
  }

  function safeNotify(payload, onReply) {
    if (!isExtAlive()) {
      cleanupDeadContext();
      return;
    }
    try {
      chrome.runtime.sendMessage(payload, (resp) => {
        if (chrome.runtime && chrome.runtime.lastError) {
          const msg = chrome.runtime.lastError.message || "";
          if (/invalidated/i.test(msg)) cleanupDeadContext();
          return;
        }
        if (typeof onReply === "function") onReply(resp);
      });
    } catch (_) {
      cleanupDeadContext();
    }
  }

  const onAltDown = (e) => {
    if (e.key !== "Alt") return;
    if (!isExtAlive()) {
      window.removeEventListener("keydown", onAltDown);
      cleanupDeadContext();
      return;
    }
    safeNotify({ type: "MODIFIER_STATE", bypass: true });
  };
  const onAltUp = (e) => {
    if (e.key !== "Alt") return;
    if (!isExtAlive()) {
      window.removeEventListener("keyup", onAltUp);
      cleanupDeadContext();
      return;
    }
    safeNotify({ type: "MODIFIER_STATE", bypass: false });
  };
  window.addEventListener("keydown", onAltDown);
  window.addEventListener("keyup", onAltUp);

  const VIDEO_SITE_REGEX = /(youtube\.com\/(watch|shorts)|youtu\.be\/|vimeo\.com\/|twitch\.tv\/|dailymotion\.com\/|reddit\.com\/r\/|tiktok\.com\/|instagram\.com\/(reel|p)\/|x\.com\/.*\/status\/|soundcloud\.com\/)/i;
  const POS_STORAGE_KEY = "hp_bar_positions_v1";
  const SALT_STORAGE_KEY = "hp_pos_salt_v1";
  const PREFS_STORAGE_KEY = "hp_bar_prefs_v6";
  const SKIP_DOMAINS_KEY = "hp_skip_domains_v6";
  const SMART_MODE_KEY = "hp_smart_mode_v83";
  let smartModeCfg = { enabled: false, preset: "1080p_mp4", dir: "" };

  let idleOpacity = 0.85;
  let autoHideFullscreen = true;
  let siteBarPaused = false;
  let isHovered = false;

  let wrapper = null;
  let dropdownOpen = false;
  let activeTab = "all";
  let probing = false;
  let probeData = null;
  let probeError = "";
  let sniffedStreams = [];
  let dismissedForUrl = "";

  // Drag & position persistence state
  let siteKeyHash = null;
  let savedPos = null;       // { xPct: number, yPct: number } (0..1 relative to viewport)
  let isDragging = false;
  let dragMoved = false;
  let dragStartX = 0;
  let dragStartY = 0;
  let barStartLeft = 0;
  let barStartTop = 0;

  // ============================================================================
  // Privacy-Safe Salted SHA-256 Site Key (Never writes plaintext domains!)
  // ============================================================================
  async function getSiteKeyHash() {
    if (siteKeyHash) return siteKeyHash;
    const host = (location.hostname || "local").toLowerCase();
    try {
      const store = await chrome.storage.local.get(SALT_STORAGE_KEY);
      let salt = store[SALT_STORAGE_KEY];
      if (!salt) {
        const rnd = new Uint8Array(16);
        crypto.getRandomValues(rnd);
        salt = Array.from(rnd, (b) => b.toString(16).padStart(2, "0")).join("");
        await chrome.storage.local.set({ [SALT_STORAGE_KEY]: salt });
      }
      const enc = new TextEncoder().encode(salt + ":" + host);
      const buf = await crypto.subtle.digest("SHA-256", enc);
      siteKeyHash = Array.from(new Uint8Array(buf).slice(0, 12), (b) => b.toString(16).padStart(2, "0")).join("");
      return siteKeyHash;
    } catch (_) {
      // Fallback non-crypto hash if subtle crypto unavailable on plain http://
      let h = 2166136261;
      for (let i = 0; i < host.length; i++) {
        h ^= host.charCodeAt(i);
        h = Math.imul(h, 16777619);
      }
      siteKeyHash = "h_" + (h >>> 0).toString(16);
      return siteKeyHash;
    }
  }


  function isInFullscreen() {
    return Boolean(document.fullscreenElement || document.webkitFullscreenElement);
  }

  function applyVisibilityAndOpacity() {
    if (!wrapper) return;
    if (siteBarPaused || (autoHideFullscreen && isInFullscreen())) {
      wrapper.style.display = "none";
      return;
    }
    wrapper.style.display = "block";
    wrapper.style.transition = isDragging ? "none" : "opacity 0.18s ease";
    wrapper.style.opacity = (isHovered || dropdownOpen || isDragging) ? "1" : String(idleOpacity);
  }

  async function loadBarPrefs() {
    try {
      const host = (location.hostname || "").toLowerCase();
      const key = await getSiteKeyHash();
      const data = await chrome.storage.local.get([PREFS_STORAGE_KEY, SKIP_DOMAINS_KEY, SMART_MODE_KEY]);
      if (data[SMART_MODE_KEY]) smartModeCfg = data[SMART_MODE_KEY];
      const prefs = data[PREFS_STORAGE_KEY] || {};
      if (typeof prefs.idleOpacity === "number") idleOpacity = Math.min(1, Math.max(0.25, prefs.idleOpacity));
      if (typeof prefs.autoHideFullscreen === "boolean") autoHideFullscreen = prefs.autoHideFullscreen;
      const pausedMap = prefs.pausedSites || {};
      const backendSkips = Array.isArray(data[SKIP_DOMAINS_KEY]) ? data[SKIP_DOMAINS_KEY] : [];
      const skippedByRule = backendSkips.some((d) => host === d || host.endsWith("." + d));
      siteBarPaused = Boolean(pausedMap[key]) || skippedByRule;
      applyVisibilityAndOpacity();
    } catch (_) {}
  }

  document.addEventListener("fullscreenchange", applyVisibilityAndOpacity);
  document.addEventListener("webkitfullscreenchange", applyVisibilityAndOpacity);

  async function loadSavedPosition() {
    try {
      const key = await getSiteKeyHash();
      const data = await chrome.storage.local.get(POS_STORAGE_KEY);
      const map = data[POS_STORAGE_KEY] || {};
      // Priority: 1. Exact site-specific position  2. Global last-used position across any tab
      const chosen = (map.sites && map.sites[key]) || map.global || null;
      if (chosen && typeof chosen.xPct === "number" && typeof chosen.yPct === "number") {
        savedPos = {
          xPct: Math.min(1, Math.max(0, chosen.xPct)),
          yPct: Math.min(1, Math.max(0, chosen.yPct))
        };
      } else {
        savedPos = null;
      }
      applyPosition();
    } catch (_) {}
  }

  async function saveCurrentPosition(xPx, yPx) {
    const barW = wrapper ? Math.max(wrapper.offsetWidth, 180) : 240;
    const barH = wrapper ? Math.max(wrapper.offsetHeight, 34) : 36;
    const maxW = Math.max(1, window.innerWidth - barW);
    const maxH = Math.max(1, window.innerHeight - barH);

    const pos = {
      xPct: Math.min(1, Math.max(0, xPx / maxW)),
      yPct: Math.min(1, Math.max(0, yPx / maxH))
    };
    savedPos = pos;

    // In incognito, keep position for current session without writing new site hashes to disk
    if (chrome.extension && chrome.extension.inIncognitoContext) return;

    try {
      const key = await getSiteKeyHash();
      const data = await chrome.storage.local.get(POS_STORAGE_KEY);
      const map = data[POS_STORAGE_KEY] || {};
      if (!map.sites || typeof map.sites !== "object") map.sites = {};
      map.sites[key] = pos;
      map.global = pos;

      // Cap stored site entries to 500 to keep storage compact
      const keys = Object.keys(map.sites);
      if (keys.length > 500) {
        delete map.sites[keys[0]];
      }
      await chrome.storage.local.set({ [POS_STORAGE_KEY]: map });
    } catch (_) {}
  }

  async function resetCurrentSitePosition() {
    savedPos = null;
    try {
      const key = await getSiteKeyHash();
      const data = await chrome.storage.local.get(POS_STORAGE_KEY);
      const map = data[POS_STORAGE_KEY] || {};
      if (map.sites && map.sites[key]) {
        delete map.sites[key];
      }
      await chrome.storage.local.set({ [POS_STORAGE_KEY]: map });
    } catch (_) {}
    applyPosition();
    applyVisibilityAndOpacity();
  }

  // Real-time Cross-Tab Sync: dragging in one tab updates other open tabs instantly!
  chrome.storage.onChanged.addListener(async (changes, area) => {
    if (area !== "local") return;
    if (changes[PREFS_STORAGE_KEY] || changes[SKIP_DOMAINS_KEY] || changes[SMART_MODE_KEY]) { loadBarPrefs(); }
    if (!changes[POS_STORAGE_KEY] || isDragging) return;
    const map = changes[POS_STORAGE_KEY].newValue || {};
    const key = await getSiteKeyHash();
    const chosen = (map.sites && map.sites[key]) || map.global || null;
    if (chosen && typeof chosen.xPct === "number" && typeof chosen.yPct === "number") {
      savedPos = {
        xPct: Math.min(1, Math.max(0, chosen.xPct)),
        yPct: Math.min(1, Math.max(0, chosen.yPct))
      };
    } else {
      savedPos = null;
    }
    applyPosition();
  });

  // ============================================================================
  // Message Listeners (Media Sniffer + Page Asset Scanner + Position Reset)
  // ============================================================================
  function showWadaPageToast(text) {
    try {
      const existing = document.getElementById("hp-wada-ctx-toast");
      if (existing) existing.remove();
      const toast = document.createElement("div");
      toast.id = "hp-wada-ctx-toast";
      Object.assign(toast.style, {
        position: "fixed",
        right: "16px",
        bottom: "16px",
        zIndex: "2147483647",
        background: "#051230",
        color: "#F8F2C8",
        border: "1px solid #2D3F4B",
        borderLeft: "3px solid #437742",
        borderRadius: "6px",
        padding: "8px 12px",
        fontFamily: "Inter, Segoe UI, system-ui, sans-serif",
        fontSize: "12px",
        fontWeight: "600"
      });
      toast.textContent = text || "Sent to HyperPull ✓";
      document.documentElement.appendChild(toast);
      setTimeout(() => { toast.remove(); }, 2100);
    } catch (_) {}
  }

  chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
    if (!msg || !isExtAlive()) return;
    if (msg.type === "HP_SHOW_TOAST") {
      showWadaPageToast(msg.text);
      return;
    }
    if (msg.type === "MEDIA_DETECTED") {
      const incoming = msg.items || [];
      const prevSig = sniffedStreams.map((x) => x.url + "|" + (x.size || 0)).join(",");
      const nextSig = incoming.map((x) => x.url + "|" + (x.size || 0)).join(",");
      sniffedStreams = incoming;
      if (!wrapper) {
        renderWidget();
      } else if (!dropdownOpen && prevSig !== nextSig) {
        renderWidget();
      }
    } else if (msg.type === "GET_EXACT_TITLE") {
      sendResponse({ title: getExactPageTitle() });
    } else if (msg.type === "GET_INSTANT_YT_PROBE") {
      sendResponse(probeData || null);
    } else if (msg.type === "TOGGLE_SITE_BAR") {
      (async () => {
        const key = await getSiteKeyHash();
        const data = await chrome.storage.local.get(PREFS_STORAGE_KEY);
        const prefs = data[PREFS_STORAGE_KEY] || {};
        if (!prefs.pausedSites) prefs.pausedSites = {};
        const nextPaused = !Boolean(prefs.pausedSites[key]);
        if (nextPaused) prefs.pausedSites[key] = true;
        else delete prefs.pausedSites[key];
        await chrome.storage.local.set({ [PREFS_STORAGE_KEY]: prefs });
        siteBarPaused = nextPaused;
        applyVisibilityAndOpacity();
        sendResponse({ ok: true, paused: nextPaused });
      })();
      return true;
    } else if (msg.type === "RESET_BAR_POSITION") {
      resetCurrentSitePosition().then(() => sendResponse({ ok: true }));
      return true;
    } else if (msg.type === "SCAN_PAGE_ASSETS") {
      const assets = [];
      const seen = new Set();
      const MODEL_RE = /\.(glb|gltf|obj|fbx|stl|ply|dae|3ds|blend|usdz|usd|step|stp|3mf|vrm|hdr|exr)(\?|$)/i;
      const DOC_RE = /\.(pdf|docx?|xlsx?|pptx?|ppsx?|odt|ods|odp|rtf|txt|md|csv|tsv|epub|mobi|azw3|djvu|cbz|cbr|tex)(\?|$)/i;

      for (const el of document.querySelectorAll("a[href], embed[src], object[data], iframe[src]")) {
        const raw = el.getAttribute("href") || el.getAttribute("src") || el.getAttribute("data") || "";
        if (!raw) continue;
        let abs = raw;
        try { abs = new URL(raw, location.href).href; } catch (_) { continue; }
        if (!abs.startsWith("http") || seen.has(abs)) continue;
        const isPdfTag = (el.getAttribute("type") || "").toLowerCase().includes("pdf");
        if (!DOC_RE.test(abs) && !isPdfTag) continue;
        seen.add(abs);
        const ext = guessExt(abs, "pdf");
        const txtLbl = (el.innerText || el.getAttribute("title") || "").replace(/\s+/g, " ").trim().slice(0, 36);
        const fallbackNm = abs.split("/").pop().split("?")[0].slice(0, 36) || `document.${ext}`;
        assets.push({ kind: "document", url: abs, label: `${ext.toUpperCase()} • ${txtLbl || fallbackNm}`, ext });
      }

      for (const el of document.querySelectorAll("model-viewer[src], a-asset-item[src], a[href]")) {
        const raw = el.getAttribute("src") || el.href || "";
        if (!raw || !raw.startsWith("http") || seen.has(raw)) continue;
        if (el.tagName.toLowerCase() === "a" && !MODEL_RE.test(raw)) continue;
        seen.add(raw);
        const ext = guessExt(raw, "glb");
        assets.push({ kind: "3d", url: raw, label: `3D Model (.${ext.toUpperCase()})`, ext });
      }

      for (const img of document.querySelectorAll("img")) {
        let bestSrc = img.currentSrc || img.src || "";
        if (img.srcset) {
          const cands = img.srcset.split(",").map((s) => s.trim().split(/\s+/)).filter((p) => p[0] && p[0].startsWith("http"));
          if (cands.length > 0) bestSrc = cands[cands.length - 1][0];
        }
        if (!bestSrc || !bestSrc.startsWith("http") || seen.has(bestSrc)) continue;
        const w = img.naturalWidth || img.width || 0;
        const h = img.naturalHeight || img.height || 0;
        const isGif = /\.gif(\?|$)/i.test(bestSrc);
        if (!isGif && w < 100 && h < 100) continue;
        seen.add(bestSrc);
        assets.push({
          kind: isGif ? "gif" : "image",
          url: bestSrc,
          label: isGif ? `GIF ${w}x${h}` : `Image ${w}x${h}`,
          ext: guessExt(bestSrc, isGif ? "gif" : "jpg")
        });
      }

      for (const media of document.querySelectorAll("video, audio, source")) {
        const src = media.currentSrc || media.src;
        if (!src || !src.startsWith("http") || seen.has(src)) continue;
        seen.add(src);
        const k = media.tagName.toLowerCase() === "audio" ? "audio" : "video";
        assets.push({ kind: k, url: src, label: `Page ${k.toUpperCase()}`, ext: guessExt(src, k === "audio" ? "mp3" : "mp4") });
      }

      sendResponse(assets.slice(0, 80));
    } else if (msg.type === "COLLECT_ALL_PAGE_LINKS") {
      const urls = [];
      const seen = new Set();
      const pushUrl = (raw) => {
        if (!raw) return;
        let abs = raw;
        try { abs = new URL(raw, location.href).href; } catch (_) { return; }
        if ((abs.startsWith("http://") || abs.startsWith("https://") || abs.startsWith("ftp://") || abs.startsWith("magnet:?")) && !seen.has(abs)) {
          seen.add(abs);
          urls.push(abs);
        }
      };
      for (const a of document.querySelectorAll("a[href]")) pushUrl(a.getAttribute("href"));
      for (const m of document.querySelectorAll("video, audio, source")) pushUrl(m.currentSrc || m.getAttribute("src"));
      for (const img of document.querySelectorAll("img")) {
        const w = img.naturalWidth || img.width || 0;
        const h = img.naturalHeight || img.height || 0;
        if (w >= 120 || h >= 120) pushUrl(img.currentSrc || img.src);
      }
      sendResponse({ ok: true, urls: urls.slice(0, 300) });
    }
  });


  // ============================================================================
  // Exact On-Page Title Extractor (Matches Website Heading — Zero SEO Junk!)
  // ============================================================================
  function normAlnum(s) {
    return (s || "").toLowerCase().replace(/[^a-z0-9]/g, "");
  }

  function getSiteBrandTokens() {
    const tokens = new Set();
    const host = (location.hostname || "").toLowerCase().replace(/^(www\.|m\.|mobile\.|en\.)/, "");
    const parts = host.split(".");
    if (parts.length >= 2 && parts[parts.length - 2].length >= 3) {
      const core = parts[parts.length - 2];
      tokens.add(core);
      tokens.add(core.replace(/[^a-z0-9]/g, ""));
    }
    const ogSite = document.querySelector('meta[property="og:site_name"]')?.getAttribute("content")?.trim();
    if (ogSite && ogSite.length >= 2) {
      tokens.add(ogSite.toLowerCase());
      const flat = normAlnum(ogSite);
      if (flat.length >= 2) tokens.add(flat);
    }
    return { tokens, ogSite: ogSite || "" };
  }

  function cleanSeoTitle(raw) {
    let t = (raw || "").replace(/\s+/g, " ").trim();
    t = t.replace(/^\(\d+\)\s*/, "").trim();
    if (!t) return "";

    const { tokens } = getSiteBrandTokens();
    const seoWords = new Set([
      "watch", "free", "online", "hd", "4k", "full", "video", "videos",
      "movie", "movies", "stream", "streaming", "download", "official", "site", "clip", "clips"
    ]);
    const tldRe = /\.(com|net|org|tv|io|cc|co|me|to|gg|xyz|info)$/i;
    const sepRe = /\s+(?:-|\||::|—|–|•|»)\s+/g;

    for (let pass = 0; pass < 3; pass++) {
      let lastMatch = null;
      let m;
      sepRe.lastIndex = 0;
      while ((m = sepRe.exec(t)) !== null) lastMatch = m;
      if (!lastMatch) break;

      const left = t.slice(0, lastMatch.index).trim();
      const right = t.slice(lastMatch.index + lastMatch[0].length).trim();
      if (left.length < 3) break;

      const rLow = right.toLowerCase();
      const rFlat = normAlnum(right);
      let isBrand = false;
      for (const bt of tokens) {
        if (bt && (rLow === bt || rFlat === bt || (bt.length >= 4 && rFlat.includes(bt) && rFlat.length <= bt.length + 6))) {
          isBrand = true;
          break;
        }
      }
      const rWords = rLow.split(/\s+/).filter(Boolean);
      const isGenericSeo =
        tldRe.test(rLow) ||
        ["youtube", "vimeo", "twitch", "reddit", "dailymotion", "tiktok"].includes(rLow) ||
        (rWords.length > 0 && rWords.length <= 4 && rWords.every((w) => seoWords.has(w)));

      if (isBrand || isGenericSeo) {
        t = left;
      } else {
        break;
      }
    }
    return t.trim();
  }

  function extractJsonLdTitle() {
    try {
      const scripts = document.querySelectorAll('script[type="application/ld+json"]');
      for (const sc of scripts) {
        const txt = (sc.textContent || "").trim();
        if (!txt || txt.length > 150000) continue;
        const parsed = JSON.parse(txt);
        const nodes = Array.isArray(parsed) ? parsed : (Array.isArray(parsed["@graph"]) ? parsed["@graph"] : [parsed]);
        for (const node of nodes) {
          if (!node || typeof node !== "object") continue;
          const typ = String(node["@type"] || "").toLowerCase();
          if ((typ.includes("video") || typ.includes("audio") || typ.includes("media")) && typeof node.name === "string") {
            const name = node.name.replace(/\s+/g, " ").trim();
            if (name.length >= 3 && name.length <= 180) return name;
          }
        }
      }
    } catch (_) {}
    return "";
  }

  function getExactPageTitle() {
    if (probeData && probeData.title && probeData.url === location.href) {
      const cleaned = cleanSeoTitle(probeData.title);
      if (cleaned) return cleaned;
    }

    const { tokens } = getSiteBrandTokens();
    const ogTitle = document.querySelector('meta[property="og:title"]')?.getAttribute("content")?.trim()
      || document.querySelector('meta[name="twitter:title"]')?.getAttribute("content")?.trim()
      || "";
    const docTitle = (document.title || "").replace(/\s+/g, " ").trim();
    const refNorm = normAlnum(docTitle || ogTitle);

    const selectors = [
      "ytd-watch-metadata h1 yt-formatted-string",
      "h1.ytd-watch-metadata",
      "h1[itemprop='name']",
      "h1.entry-title",
      "h1.video-title",
      "h1.title",
      "main h1",
      "article h1",
      "h1",
      "[itemprop='name']"
    ];
    const seenEl = new Set();
    let bestUnverifiedH1 = "";

    for (const sel of selectors) {
      for (const el of document.querySelectorAll(sel)) {
        if (seenEl.has(el)) continue;
        seenEl.add(el);
        if (el.closest("nav, footer, .navbar, .menu")) continue;
        const rect = el.getBoundingClientRect();
        if (rect.width === 0 || rect.height === 0) continue;

        const txt = (el.innerText || el.textContent || "").replace(/\s+/g, " ").trim();
        if (txt.length < 3 || txt.length > 180 || /^\d+$/.test(txt)) continue;
        const flat = normAlnum(txt);
        if (!flat) continue;

        let isSiteLogo = false;
        for (const bt of tokens) {
          if (bt && flat === bt) { isSiteLogo = true; break; }
        }
        if (isSiteLogo) continue;

        if (refNorm && flat.length >= 4 && refNorm.includes(flat)) {
          return txt;
        }
        if (!bestUnverifiedH1 && el.tagName === "H1") {
          bestUnverifiedH1 = txt;
        }
      }
    }

    if (bestUnverifiedH1) return bestUnverifiedH1;

    const ldTitle = extractJsonLdTitle();
    if (ldTitle) return cleanSeoTitle(ldTitle);

    if (ogTitle) {
      const cleanedOg = cleanSeoTitle(ogTitle);
      if (cleanedOg) return cleanedOg;
    }

    return cleanSeoTitle(docTitle) || "Video";
  }


  function safeSendMessage(payload, timeoutMs, onDone) {
    let settled = false;
    const finish = (res) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      onDone(res);
    };
    const timer = setTimeout(() => {
      finish({ ok: false, error: "Engine timed out — check HyperPull is running" });
    }, timeoutMs || 7000);

    try {
      if (!chrome?.runtime?.id) {
        finish({ ok: false, error: "Extension reloaded — refresh page (F5)" });
        return;
      }
      chrome.runtime.sendMessage(payload, (resp) => {
        if (chrome.runtime.lastError) {
          const m = chrome.runtime.lastError.message || "Extension bridge closed";
          const friendly = /invalidated|closed|receiving end/i.test(m)
            ? "Extension updated — refresh page (F5)"
            : m;
          finish({ ok: false, error: friendly });
          return;
        }
        finish(resp || { ok: false, error: "No response from extension bridge" });
      });
    } catch (e) {
      const m = (e && e.message) ? e.message : "Bridge error";
      const friendly = /invalidated/i.test(m) ? "Extension updated — refresh page (F5)" : m;
      finish({ ok: false, error: friendly });
    }
  }

  function guessExt(url, fb) {
    const clean = url.split("?")[0].split("#")[0];
    const dot = clean.lastIndexOf(".");
    const ext = dot > -1 ? clean.slice(dot + 1).toLowerCase() : "";
    return (ext && ext.length <= 5) ? ext : fb;
  }

  function fmtBytes(b) {
    if (!b) return "";
    const u = ["B", "KB", "MB", "GB"];
    const i = Math.min(Math.floor(Math.log(b) / Math.log(1024)), u.length - 1);
    return " • " + (b / Math.pow(1024, i)).toFixed(1) + " " + u[i];
  }

  function findPrimaryVideo() {
    const vids = Array.from(document.querySelectorAll("video"));
    let best = null, bestArea = 0;
    for (const v of vids) {
      const r = v.getBoundingClientRect();
      const area = r.width * r.height;
      if (r.width >= 220 && r.height >= 120 && area > bestArea) {
        best = v; bestArea = area;
      }
    }
    return best;
  }

  function clampCoords(left, top) {
    const barEl = wrapper?.firstElementChild;
    const w = barEl ? Math.max(barEl.offsetWidth, 160) : 230;
    const h = barEl ? Math.max(barEl.offsetHeight, 32) : 36;
    const maxLeft = Math.max(6, window.innerWidth - w - 6);
    const maxTop = Math.max(6, window.innerHeight - h - 6);
    return {
      left: Math.min(maxLeft, Math.max(6, left)),
      top: Math.min(maxTop, Math.max(6, top))
    };
  }

  function applyPosition() {
    if (!wrapper || isDragging) return;
    if (savedPos) {
      const barEl = wrapper.firstElementChild;
      const w = barEl ? Math.max(barEl.offsetWidth, 160) : 230;
      const h = barEl ? Math.max(barEl.offsetHeight, 32) : 36;
      const rawLeft = savedPos.xPct * Math.max(1, window.innerWidth - w);
      const rawTop = savedPos.yPct * Math.max(1, window.innerHeight - h);
      const clamped = clampCoords(rawLeft, rawTop);
      wrapper.style.left = `${Math.round(clamped.left)}px`;
      wrapper.style.top = `${Math.round(clamped.top)}px`;
      wrapper.style.right = "auto";
      wrapper.style.bottom = "auto";
      positionDropdownMenu();
      return;
    }

    // Default position when user hasn't dragged it yet: anchor neatly to primary video top-left
    const vid = findPrimaryVideo();
    if (vid) {
      const r = vid.getBoundingClientRect();
      const clamped = clampCoords(r.left + 12, r.top + 10);
      wrapper.style.top = `${Math.round(clamped.top)}px`;
      wrapper.style.left = `${Math.round(clamped.left)}px`;
      wrapper.style.bottom = "auto";
      wrapper.style.right = "auto";
    } else {
      const clamped = clampCoords(window.innerWidth - 260, window.innerHeight - 62);
      wrapper.style.top = `${Math.round(clamped.top)}px`;
      wrapper.style.left = `${Math.round(clamped.left)}px`;
      wrapper.style.bottom = "auto";
      wrapper.style.right = "auto";
    }
    positionDropdownMenu();
  }

  function positionDropdownMenu() {
    const menu = wrapper?.querySelector("#hp-dropdown-menu");
    if (!menu || !wrapper) return;
    const rect = wrapper.getBoundingClientRect();
    const spaceBelow = window.innerHeight - rect.bottom;
    const spaceRight = window.innerWidth - rect.left;

    // Flip UP if near bottom edge of screen
    if (spaceBelow < 320 && rect.top > spaceBelow) {
      menu.style.top = "auto";
      menu.style.bottom = "calc(100% + 6px)";
    } else {
      menu.style.bottom = "auto";
      menu.style.top = "calc(100% + 6px)";
    }

    // Align RIGHT if near right edge of screen
    if (spaceRight < 370) {
      menu.style.left = "auto";
      menu.style.right = "0px";
    } else {
      menu.style.right = "auto";
      menu.style.left = "0px";
    }
  }

  function startPointerDrag(e) {
    if (e.button !== 0 && e.pointerType === "mouse") return;
    if (e.target && e.target.getAttribute && e.target.getAttribute("data-hp-close") === "1") return;

    isDragging = true;
    dragMoved = false;
    dragStartX = e.clientX;
    dragStartY = e.clientY;
    const rect = wrapper.getBoundingClientRect();
    barStartLeft = rect.left;
    barStartTop = rect.top;

    if (wrapper.style.transition) wrapper.style.transition = "none";

    const onMove = (ev) => {
      if (!isDragging) return;
      const dx = ev.clientX - dragStartX;
      const dy = ev.clientY - dragStartY;
      if (!dragMoved && Math.hypot(dx, dy) > 4) {
        dragMoved = true;
        wrapper.style.cursor = "grabbing";
        // Close dropdown while moving so dragging feels crisp
        if (dropdownOpen) {
          const m = wrapper.querySelector("#hp-dropdown-menu");
          if (m) m.style.display = "none";
        }
      }
      if (dragMoved) {
        ev.preventDefault();
        const clamped = clampCoords(barStartLeft + dx, barStartTop + dy);
        wrapper.style.left = `${Math.round(clamped.left)}px`;
        wrapper.style.top = `${Math.round(clamped.top)}px`;
        wrapper.style.right = "auto";
        wrapper.style.bottom = "auto";
      }
    };

    const onUp = () => {
      window.removeEventListener("pointermove", onMove, true);
      window.removeEventListener("pointerup", onUp, true);
      window.removeEventListener("pointercancel", onUp, true);
      if (!isDragging) return;
      isDragging = false;
      wrapper.style.cursor = "default";

      if (dragMoved) {
        const finalRect = wrapper.getBoundingClientRect();
        saveCurrentPosition(finalRect.left, finalRect.top);
        if (dropdownOpen) {
          const m = wrapper.querySelector("#hp-dropdown-menu");
          if (m) {
            m.style.display = "flex";
            positionDropdownMenu();
          }
        }
      }
    };

    window.addEventListener("pointermove", onMove, true);
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onUp, true);
  }


  function shortYtCodec(mimeType) {
    const m = /codecs="([^"]+)"/i.exec(mimeType || "");
    const raw = (m ? m[1] : "").toLowerCase();
    if (raw.includes("av01")) return "AV1";
    if (raw.includes("vp09") || raw.includes("vp9")) return "VP9";
    if (raw.includes("avc1")) return "H.264";
    if (raw.includes("hev1") || raw.includes("hvc1")) return "H.265";
    if (raw.includes("opus")) return "Opus";
    if (raw.includes("mp4a")) return "AAC";
    return mimeType.includes("webm") ? "WebM" : "MP4";
  }

  function buildInstantYoutubeProbe(rawPayload) {
    const title = rawPayload.title || document.title.replace(/ - YouTube$/i, "");
    const rawFmts = Array.isArray(rawPayload.formats) ? rawPayload.formats : [];
    const videos = [];
    const audios = [];

    // Find best audio size to show accurate combined size for video-only tracks
    let bestM4aSize = 0;
    let bestAudioSize = 0;
    for (const f of rawFmts) {
      if ((f.mimeType || "").startsWith("audio/")) {
        if (f.mimeType.includes("mp4") && f.contentLength > bestM4aSize) bestM4aSize = f.contentLength;
        if (f.contentLength > bestAudioSize) bestAudioSize = f.contentLength;
      }
    }

    const seenKeys = new Set();
    for (const f of rawFmts) {
      const mt = (f.mimeType || "").toLowerCase();
      if (!f.itag || !mt) continue;
      if (seenKeys.has(f.itag)) continue;
      seenKeys.add(f.itag);

      const isVideo = mt.startsWith("video/");
      const isAudio = mt.startsWith("audio/");
      const codec = shortYtCodec(mt);

      if (isVideo) {
        const hasAudioInStream = mt.includes(",") || f.itag === 18 || f.itag === 22;
        const baseExt = mt.includes("webm") ? "webm" : "mp4";
        const outExt = hasAudioInStream ? baseExt : (baseExt === "mp4" ? "mp4" : "mkv");
        const fpsStr = f.fps > 30 ? ` ${f.fps}fps` : "";
        const resLbl = f.height > 0 ? `${f.height}p${fpsStr}` : (f.qualityLabel || `itag ${f.itag}`);
        const fid = hasAudioInStream
          ? String(f.itag)
          : (baseExt === "mp4"
              ? `${f.itag}+bestaudio[ext=m4a]/${f.itag}+bestaudio/${f.itag}`
              : `${f.itag}+bestaudio/${f.itag}`);
        const estSize = f.contentLength > 0
          ? (hasAudioInStream ? f.contentLength : f.contentLength + (baseExt === "mp4" ? (bestM4aSize || bestAudioSize) : bestAudioSize))
          : 0;

        videos.push({
          h: f.height || 0,
          fps: f.fps || 0,
          br: f.bitrate || 0,
          fmt: {
            format_id: fid,
            kind: "video",
            label: `${resLbl} • ${codec}${hasAudioInStream ? "" : " + Audio"} (${outExt.toUpperCase()})`,
            ext: outExt,
            resolution: f.width && f.height ? `${f.width}x${f.height}` : resLbl,
            fps: f.fps || null,
            vcodec: codec,
            acodec: hasAudioInStream ? "Included" : "Auto Audio",
            filesize: estSize,
            direct_url: hasAudioInStream && f.url ? f.url : null,
            output_format: outExt
          }
        });
      } else if (isAudio) {
        const kbps = Math.round((f.bitrate || 0) / 1000);
        const ext = mt.includes("webm") ? "webm" : "m4a";
        const trackTag = f.audioTrack ? ` [${f.audioTrack}]` : "";
        audios.push({
          br: f.bitrate || 0,
          fmt: {
            format_id: String(f.itag),
            kind: "audio",
            label: `Audio ${kbps > 0 ? kbps + "kbps" : ""}${trackTag} • ${codec} (${ext.toUpperCase()})`,
            ext,
            resolution: kbps > 0 ? `${kbps} kbps` : "Audio",
            fps: null,
            vcodec: "none",
            acodec: codec,
            filesize: f.contentLength || 0,
            direct_url: f.url || null,
            output_format: "auto"
          }
        });
      }
    }

    videos.sort((a, b) => (b.h - a.h) || (b.fps - a.fps) || (b.br - a.br));
    audios.sort((a, b) => b.br - a.br);

    const formats = [
      {
        format_id: "bestvideo+bestaudio/best",
        kind: "video",
        label: "Best Available Video + Audio (Auto)",
        ext: "mkv",
        resolution: "Max Native",
        fps: null,
        vcodec: "Best",
        acodec: "Best",
        filesize: videos[0]?.fmt?.filesize || 0,
        direct_url: null,
        output_format: "mkv"
      },
      ...videos.map((v) => v.fmt),
      ...audios.map((a) => a.fmt),
      { format_id: "bestaudio/best", kind: "audio", label: "Extract Best Audio -> MP3 (320k)", ext: "mp3", resolution: "Best Audio", fps: null, vcodec: "none", acodec: "MP3", filesize: 0, direct_url: null, output_format: "mp3" },
      { format_id: "bestaudio/best", kind: "audio", label: "Extract Best Audio -> FLAC (Lossless)", ext: "flac", resolution: "Best Audio", fps: null, vcodec: "none", acodec: "FLAC", filesize: 0, direct_url: null, output_format: "flac" },
      { format_id: "bestaudio/best", kind: "audio", label: "Extract Best Audio -> WAV (PCM)", ext: "wav", resolution: "Best Audio", fps: null, vcodec: "none", acodec: "WAV", filesize: 0, direct_url: null, output_format: "wav" }
    ];

    // Thumbnails (highest res first)
    const thumbs = [...(rawPayload.thumbnails || [])].sort((a, b) => (b.width * b.height) - (a.width * a.height));
    const seenDims = new Set();
    for (const t of thumbs.slice(0, 5)) {
      const k = `${t.width}x${t.height}`;
      if (!t.url || seenDims.has(k)) continue;
      seenDims.add(k);
      const ext = guessExt(t.url, "jpg");
      formats.push({
        format_id: "direct_image",
        kind: "image",
        label: `Thumbnail ${k} (${ext.toUpperCase()})`,
        ext,
        resolution: k,
        fps: null,
        vcodec: "Image",
        acodec: "none",
        filesize: 0,
        direct_url: t.url,
        output_format: ext
      });
    }

    // Subtitles / Captions
    for (const c of (rawPayload.captions || [])) {
      formats.push({
        format_id: `sub_${c.lang}`,
        kind: "subtitle",
        label: `Subtitles [${c.name}] (VTT)`,
        ext: "vtt",
        resolution: c.lang.toUpperCase(),
        fps: null,
        vcodec: "Text",
        acodec: "none",
        filesize: 0,
        direct_url: c.url,
        output_format: "vtt"
      });
    }

    return {
      url: location.href,
      title,
      duration_secs: rawPayload.duration || null,
      source_kind: "INSTANT_YT",
      formats
    };
  }

  // Receive instant <2ms YouTube player formats from MAIN world yt_page_bridge.js!
  window.addEventListener("message", (ev) => {
    if (ev.source !== window || ev.origin !== location.origin || ev.data?.source !== "HP_YT_MAIN") return;
    if (ev.data.payload && Array.isArray(ev.data.payload.formats) && ev.data.payload.formats.length > 0) {
      const instant = buildInstantYoutubeProbe(ev.data.payload);
      // Only overwrite if we don't already have a completed probe for this exact URL
      if (!probeData || probeData.url !== location.href || probeData.source_kind === "INSTANT_YT") {
        probeData = instant;
        probing = false;
        probeError = "";
        renderWidget();
      }
    }
  });

  function triggerLiveProbe(silent = false) {
    if (probing) return;
    probing = true;
    probeError = "";
    if (!silent) renderWidget();

    const targetHref = location.href;
    safeSendMessage({ type: "PROBE_URL", url: targetHref }, 40000, (res) => {
      probing = false;
      if (location.href !== targetHref) return;
      if (res && res.ok && res.probe) {
        probeData = res.probe;
      } else if (!silent) {
        probeError = res?.error || "Make sure HyperPull is running and your Extension ID is saved in HyperPull Settings.";
      }
      if (!silent || dropdownOpen) renderWidget();
    });
  }

  let prewarmedUrl = "";
  function scheduleBackgroundPrewarm() {
    const targetUrl = location.href;
    if (!VIDEO_SITE_REGEX.test(targetUrl) || prewarmedUrl === targetUrl) return;
    prewarmedUrl = targetUrl;
    // Immediately ask MAIN-world bridge for <2ms instant YouTube formats
    window.postMessage({ source: "HP_YT_REQ" }, location.origin);
    // Silently pre-warm Rust STREAM_PAIR_CACHE in background (never blocks UI or shows spinner!)
    setTimeout(() => {
      if (location.href !== targetUrl || !isExtAlive()) return;
      safeNotify({ type: "PROBE_URL", url: targetUrl }, (res) => {
        if (location.href !== targetUrl) return;
        if (res && res.ok && res.probe && !probeData) {
          probeData = res.probe;
          if (dropdownOpen) renderWidget();
        }
      });
    }, 400);
  }

  function renderWidget() {
    if (dismissedForUrl === location.href) return;
    const isVideoSite = VIDEO_SITE_REGEX.test(location.href);
    const hasVid = Boolean(findPrimaryVideo());

    if (!isVideoSite && !hasVid && sniffedStreams.length === 0) {
      if (wrapper) { wrapper.remove(); wrapper = null; }
      return;
    }

    if (!wrapper) {
      wrapper = document.createElement("div");
      wrapper.id = "hyperpull-player-bar";
      Object.assign(wrapper.style, {
        position: "fixed",
        zIndex: "2147483647",
        fontFamily: "Inter, Segoe UI, system-ui, sans-serif",
        fontSize: "12.5px",
        userSelect: "none",
        touchAction: "none"
      });
      wrapper.onmouseenter = () => { isHovered = true; applyVisibilityAndOpacity(); };
      wrapper.onmouseleave = () => { isHovered = false; applyVisibilityAndOpacity(); };
      document.documentElement.appendChild(wrapper);
    }

    wrapper.textContent = "";

    const bar = document.createElement("div");
    Object.assign(bar.style, {
      display: "inline-flex",
      alignItems: "center",
      gap: "7px",
      background: "#051230",
      color: "#F8F2C8",
      border: "1px solid #2D3F4B",
      borderLeft: "3px solid #0093A5",
      borderRadius: "6px",
      padding: "5px 10px 5px 7px",
      cursor: "grab"
    });
    bar.onpointerdown = startPointerDrag;

    // Tactile Drag Grip (double-click to reset site position)
    const grip = document.createElement("span");
    grip.textContent = "⋮⋮";
    grip.title = "Drag anywhere to move (saved for this site & synced across tabs). Double-click to reset.";
    grip.style.cssText = "color:rgba(188,228,229,0.75);font-size:13px;letter-spacing:-2px;padding:0 4px;cursor:grab;line-height:1.45;";
    grip.ondblclick = (e) => {
      e.stopPropagation();
      resetCurrentSitePosition();
    };

    const dlLabel = document.createElement("span");
    dlLabel.textContent = "⚡ HyperPull v12.1.0 ▾";
    dlLabel.style.cssText = "font-weight:700;font-size:12px;cursor:pointer;";
    dlLabel.onclick = (e) => {
      if (dragMoved) {
        e.stopPropagation();
        dragMoved = false;
        return;
      }
      dropdownOpen = !dropdownOpen;
      // ZERO-WAIT (<2ms): Only auto-probe if zero direct streams were sniffed yet!
      if (dropdownOpen && !probeData && !probing && sniffedStreams.length === 0) {
        triggerLiveProbe(false);
      } else {
        renderWidget();
      }
    };

    const closeBtn = document.createElement("button");
    closeBtn.textContent = "×";
    closeBtn.setAttribute("data-hp-close", "1");
    closeBtn.title = "Hide on this page";
    closeBtn.style.cssText = "background:none;border:none;color:rgba(188,228,229,0.75);cursor:pointer;font-size:15px;padding:2px 4px;line-height:1.45;";
    closeBtn.onclick = (e) => {
      e.stopPropagation();
      dismissedForUrl = location.href;
      dropdownOpen = false;
      if (wrapper) { wrapper.remove(); wrapper = null; }
    };

    bar.append(grip, dlLabel, closeBtn);
    wrapper.appendChild(bar);

    if (dropdownOpen) {
      const menu = document.createElement("div");
      menu.id = "hp-dropdown-menu";
      Object.assign(menu.style, {
        position: "absolute",
        top: "calc(100% + 6px)",
        left: "0px",
        background: "#051230",
        color: "#F8F2C8",
        border: "1px solid #2D3F4B",
        borderRadius: "6px",
        padding: "8px",
        width: "360px",
        maxHeight: "400px",
        overflowY: "auto",
        scrollbarWidth: "thin",
        scrollbarColor: "#2D3F4B #051230",
        display: "flex",
        flexDirection: "column",
        gap: "8px"
      });


      // 0. SMART MODE 1-CLICK PULL (when enabled in HyperPull Settings)
      if (smartModeCfg && smartModeCfg.enabled && isVideoSite) {
        const smBtn = document.createElement("button");
        const nicePreset = (smartModeCfg.preset || "1080p_mp4").replace("_", " ").toUpperCase();
        smBtn.textContent = `⚡ Smart Pull (${nicePreset})`;
        smBtn.style.cssText = "width:100%;padding:8px 10px;border-radius:8px;border:1px solid #0093A5;background:#0093A5;color:#F8F2C8;white-space:nowrap;line-height:1.45;cursor:pointer;font-size:12px;font-weight:700;text-align:center;";
        smBtn.onclick = () => {
          const t0 = performance.now();
          smBtn.textContent = "Dispatching Smart Pull...";
          const pMap = {
            "1080p_mp4": { fid: "bestvideo[height<=1080][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=1080]+bestaudio/best", out: "mp4", cat: "Video" },
            "720p_mp4": { fid: "bestvideo[height<=720][ext=mp4]+bestaudio[ext=m4a]/bestvideo[height<=720]+bestaudio/best", out: "mp4", cat: "Video" },
            "best_mp4": { fid: "bestvideo[ext=mp4]+bestaudio[ext=m4a]/bestvideo+bestaudio/best", out: "mp4", cat: "Video" },
            "audio_mp3": { fid: "bestaudio/best", out: "mp3", cat: "Audio" },
            "audio_flac": { fid: "bestaudio/best", out: "flac", cat: "Audio" },
            "best_mkv": { fid: "bestvideo+bestaudio/best", out: "mkv", cat: "Video" }
          };
          const chosen = pMap[smartModeCfg.preset] || pMap["1080p_mp4"];
          safeSendMessage(
            {
              type: "TRIGGER_FORMAT_DOWNLOAD",
              url: location.href,
              page_title: getExactPageTitle(),
              format_id: chosen.fid,
              output_format: chosen.out,
              category: chosen.cat
            },
            7000,
            (r) => {
              const ms = Math.max(1, Math.round(performance.now() - t0));
              if (r && r.ok) {
                smBtn.textContent = `⚡ Smart Pull Started (${ms} ms) ✓`;
                smBtn.style.background = "#437742";
              } else {
                smBtn.textContent = "Error: " + (r?.error || "Bridge");
                smBtn.style.background = "#D96629";
              }
            }
          );
        };
        menu.appendChild(smBtn);
      }

      // 1. INSTANT SNIFFED STREAMS FIRST (0ms — bypasses yt-dlp completely, 16-lane native Rust!)
      if (sniffedStreams.length > 0) {
        const sep = document.createElement("div");
        sep.textContent = "⚡ Instant Ready (0ms • Native 16-Lane)";
        sep.style.cssText = "font-size:10px;text-transform:uppercase;letter-spacing:0.06em;color:#00978D;font-weight:700;padding:2px 4px;";
        menu.appendChild(sep);
        const pageTitleClean = getExactPageTitle().slice(0, 62);
        for (const st of sniffedStreams.slice(0, 10)) {
          const sBtn = document.createElement("button");
          sBtn.style.cssText = "display:flex;justify-content:space-between;align-items:center;gap:8px;width:100%;padding:8px 10px;border-radius:5px;border:1px solid #437742;background:#0A1C3D;color:#F8F2C8;line-height:1.45;cursor:pointer;font-size:12px;font-weight:600;text-align:left;";
          const lSpan = document.createElement("span");
          lSpan.textContent = `⬇ ${pageTitleClean}`;
          lSpan.style.cssText = "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;";
          const rSpan = document.createElement("span");
          rSpan.textContent = `${st.mime}${fmtBytes(st.size)}`;
          rSpan.style.cssText = "font-family:Consolas,monospace;font-variant-numeric:tabular-nums;font-size:10px;padding:2px 7px;border-radius:4px;background:#437742;color:#F8F2C8;white-space:nowrap;flex-shrink:0;";
          sBtn.append(lSpan, rSpan);
          sBtn.onclick = () => {
            const t0 = performance.now();
            lSpan.textContent = "Dispatching...";
            safeSendMessage(
              { type: "TRIGGER_MEDIA_DOWNLOAD", url: st.url, audio_url: st.audio_url || null, output_format: st.output_format || st.ext || null, page_title: getExactPageTitle(), filename: null, category: st.category },
              7000,
              (r) => {
                const ms = Math.max(1, Math.round(performance.now() - t0));
                if (r && r.ok) {
                  lSpan.textContent = `Started in ${ms} ms ✓`;
                  sBtn.style.background = "#437742";
                } else {
                  lSpan.textContent = "Error: " + (r?.error || "Check Extension ID");
                  sBtn.style.background = "#D96629";
                }
              }
            );
          };
          menu.appendChild(sBtn);
        }

        if (!probeData && !probing) {
          const deepBtn = document.createElement("button");
          deepBtn.textContent = "🔍 Load All Other Resolutions / Subtitles / Audio";
          deepBtn.style.cssText = "margin-top:4px;width:100%;padding:6px 8px;border-radius:8px;border:1px solid #2D3F4B;background:#12354E;color:#F8F2C8;line-height:1.45;white-space:nowrap;cursor:pointer;font-size:11px;font-weight:600;";
          deepBtn.onclick = () => triggerLiveProbe(false);
          menu.appendChild(deepBtn);
        }
      }

      if (probing) {
        const ld = document.createElement("div");
        ld.textContent = "⏳ Loading all resolutions, codecs, audio & subtitles...";
        ld.style.cssText = "padding:10px 8px;color:rgba(188,228,229,0.75);line-height:1.45;font-size:11.5px;text-align:center;";
        menu.appendChild(ld);
      } else if (probeError && sniffedStreams.length === 0) {
        const err = document.createElement("div");
        err.textContent = probeError;
        err.style.cssText = "padding:8px 12px;color:#F8F2C8;font-size:11.5px;line-height:1.45;background:#0A1C3D;border:1px solid #D96629;border-left:3px solid #D96629;border-radius:4px;";
        const retry = document.createElement("button");
        retry.textContent = "↻ Retry Format Scan";
        retry.style.cssText = "margin-top:6px;width:100%;padding:6px;border-radius:8px;border:none;background:#0093A5;color:#F8F2C8;white-space:nowrap;line-height:1.45;cursor:pointer;font-weight:600;";
        retry.onclick = () => triggerLiveProbe(false);
        menu.append(err, retry);
      } else if (probeData && probeData.formats && probeData.formats.length > 0) {
        const tabs = document.createElement("div");
        tabs.style.cssText = "display:flex;gap:4px;flex-wrap:wrap;padding-bottom:6px;border-bottom:1px solid #2D3F4B;";
        for (const k of ["all", "video", "audio", "image", "3d", "subtitle"]) {
          const cnt = k === "all" ? probeData.formats.length : probeData.formats.filter((x) => x.kind === k).length;
          if (k !== "all" && cnt === 0) continue;
          const tb = document.createElement("button");
          tb.textContent = `${k.toUpperCase()} (${cnt})`;
          tb.style.cssText = `padding:3px 7px;border-radius:6px;border:none;cursor:pointer;font-size:10px;font-weight:700;background:${activeTab === k ? "#0093A5" : "#12354E"};color:${activeTab === k ? "#F8F2C8" : "rgba(188,228,229,0.75)"};white-space:nowrap;line-height:1.45;`;
          tb.onclick = () => { activeTab = k; renderWidget(); };
          tabs.appendChild(tb);
        }
        menu.appendChild(tabs);

        const filtered = probeData.formats.filter((x) => activeTab === "all" || x.kind === activeTab);
        for (const fmt of filtered) {
          const itemBtn = document.createElement("button");
          itemBtn.style.cssText = "display:flex;justify-content:space-between;align-items:center;gap:8px;width:100%;padding:7px 9px;border-radius:8px;border:1px solid #2D3F4B;background:#12354E;color:#F8F2C8;cursor:pointer;font-size:11.5px;text-align:left;";
          const left = document.createElement("span");
          left.textContent = `⬇ ${fmt.label}${fmtBytes(fmt.filesize)}`;
          left.style.cssText = "overflow:hidden;text-overflow:ellipsis;white-space:nowrap;";
          const right = document.createElement("span");
          right.textContent = fmt.ext.toUpperCase();
          right.style.cssText = "font-size:10px;font-weight:700;padding:2px 6px;border-radius:99px;background:#051230;border:1px solid #2D3F4B;color:#BCE4E5;flex-shrink:0;";
          itemBtn.append(left, right);
          itemBtn.onmouseenter = () => { itemBtn.style.borderColor = "#0093A5"; itemBtn.style.background = "#19425F"; };
          itemBtn.onmouseleave = () => { itemBtn.style.borderColor = "#2D3F4B"; itemBtn.style.background = "#12354E"; };
          itemBtn.onclick = () => {
            const t0 = performance.now();
            left.textContent = "Dispatching...";
            const cat = fmt.kind === "audio" ? "Audio" : fmt.kind === "image" ? "Images" : fmt.kind === "3d" ? "3D Models" : fmt.kind === "video" ? "Video" : "General";
            safeSendMessage(
              {
                type: "TRIGGER_FORMAT_DOWNLOAD",
                url: fmt.direct_url || location.href,
                filename: fmt.direct_url ? (probeData.title.slice(0, 90) + "." + fmt.ext) : null,
                page_title: (probeData && probeData.title) ? cleanSeoTitle(probeData.title) : getExactPageTitle(),
                format_id: fmt.direct_url ? null : fmt.format_id,
                output_format: fmt.output_format,
                category: cat
              },
              7000,
              (r) => {
                const ms = Math.max(1, Math.round(performance.now() - t0));
                if (r && r.ok) {
                  left.textContent = `Started in ${ms} ms ✓`;
                  itemBtn.style.background = "#437742";
                } else {
                  left.textContent = "Error: " + (r?.error || "Bridge");
                  itemBtn.style.background = "#D96629";
                }
              }
            );
          };
          menu.appendChild(itemBtn);
        }
      }



      const muteRow = document.createElement("div");
      muteRow.style.cssText = "display:flex;justify-content:space-between;align-items:center;padding-top:6px;margin-top:4px;border-top:1px solid #2D3F4B;";
      const hostTag = document.createElement("span");
      hostTag.textContent = (location.hostname || "this site").slice(0, 28);
      hostTag.style.cssText = "font-family:Consolas,monospace;font-size:10px;color:#A9BDC8;";
      const ignoreBtn = document.createElement("button");
      ignoreBtn.textContent = "Ignore this domain";
      ignoreBtn.style.cssText = "background:transparent;border:1px solid #2D3F4B;border-radius:4px;color:#D96629;font-size:10.5px;font-weight:600;padding:3px 7px;cursor:pointer;";
      ignoreBtn.onclick = async (ev) => {
        ev.stopPropagation();
        try {
          const key = await getSiteKeyHash();
          const data = await chrome.storage.local.get(PREFS_STORAGE_KEY);
          const prefs = data[PREFS_STORAGE_KEY] || {};
          if (!prefs.pausedSites) prefs.pausedSites = {};
          prefs.pausedSites[key] = true;
          await chrome.storage.local.set({ [PREFS_STORAGE_KEY]: prefs });
          siteBarPaused = true;
          dropdownOpen = false;
          applyVisibilityAndOpacity();
          showWadaPageToast("Muted floating pill on " + (location.hostname || "this domain"));
        } catch (_) {}
      };
      muteRow.append(hostTag, ignoreBtn);
      menu.appendChild(muteRow);

      wrapper.appendChild(menu);
    }

    applyPosition();
  }

  window.addEventListener("scroll", applyPosition, { passive: true });
  window.addEventListener("resize", applyPosition, { passive: true });

  let lastHref = location.href;
  navPollTimer = setInterval(() => {
    if (!isExtAlive()) {
      cleanupDeadContext();
      return;
    }
    if (location.href !== lastHref) {
      lastHref = location.href;
      sniffedStreams = [];
      probeData = null;
      probeError = "";
      dismissedForUrl = "";
      dropdownOpen = false;
      scheduleBackgroundPrewarm();
    }
    if (!wrapper) renderWidget();
    else if (!isDragging && !savedPos) applyPosition();
  }, 1200);

  safeNotify({ type: "GET_TAB_STREAMS" }, (items) => {
    if (Array.isArray(items) && items.length > 0) {
      sniffedStreams = items;
      renderWidget();
    }
  });
  Promise.all([loadSavedPosition(), loadBarPrefs()]).then(() => { renderWidget(); scheduleBackgroundPrewarm(); });
})();
