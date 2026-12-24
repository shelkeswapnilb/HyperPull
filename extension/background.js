const HOST_NAME = "io.hyperpull.bridge";
const ENGINE_BASE = "http://127.0.0.1:49217";
const TOKEN_SESSION_KEY = "hp_loopback_token_v5";

function fetchWithTimeout(url, opts = {}, timeoutMs = 4500) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), timeoutMs);
  return fetch(url, { ...opts, signal: ctrl.signal }).finally(() => clearTimeout(timer));
}


let cachedToken = null;
let nativePort = null;
let nextReqId = 1;
const pendingNative = new Map();

function ensureNativePort() {
  if (nativePort) return nativePort;
  try {
    nativePort = chrome.runtime.connectNative(HOST_NAME);
    nativePort.onMessage.addListener((msg) => {
      let id = msg && msg.req_id;
      if (id == null || !pendingNative.has(id)) {
        id = pendingNative.keys().next().value;
      }
      if (id != null && pendingNative.has(id)) {
        const entry = pendingNative.get(id);
        pendingNative.delete(id);
        clearTimeout(entry.timer);
        entry.resolve(msg);
      }
    });
    nativePort.onDisconnect.addListener(() => {
      const errMsg = chrome.runtime.lastError?.message || "Native bridge disconnected";
      nativePort = null;
      for (const [, entry] of pendingNative) {
        clearTimeout(entry.timer);
        entry.resolve({ ok: false, error: errMsg });
      }
      pendingNative.clear();
    });
  } catch (_) {
    nativePort = null;
  }
  return nativePort;
}

function sendViaNativePort(payload) {
  return new Promise((resolve) => {
    const port = ensureNativePort();
    if (!port) {
      resolve({ ok: false, error: "Native bridge offline — make sure HyperPull is running and Extension ID is saved in Settings." });
      return;
    }
    const req_id = nextReqId++;
    const timeoutMs = payload.action === "probe" ? 38000 : 4500;
    const timer = setTimeout(() => {
      if (pendingNative.has(req_id)) {
        pendingNative.delete(req_id);
        try { port.disconnect(); } catch (_) {}
        nativePort = null;
        resolve({ ok: false, error: "Native bridge timed out" });
      }
    }, timeoutMs);

    pendingNative.set(req_id, { resolve, timer });
    try {
      port.postMessage({ ...payload, req_id });
    } catch (e) {
      clearTimeout(timer);
      pendingNative.delete(req_id);
      nativePort = null;
      resolve({ ok: false, error: e.message || "Port post failed" });
    }
  });
}

async function getSessionToken(forceRefresh = false) {
  if (!forceRefresh && cachedToken) return cachedToken;
  if (!forceRefresh && chrome.storage?.session) {
    try {
      const s = await chrome.storage.session.get(TOKEN_SESSION_KEY);
      if (s[TOKEN_SESSION_KEY]) {
        cachedToken = s[TOKEN_SESSION_KEY];
        return cachedToken;
      }
    } catch (_) {}
  }
  const hs = await sendViaNativePort({ action: "handshake" });
  if (hs && hs.ok && hs.token) {
    cachedToken = hs.token;
    if (chrome.storage?.session) {
      chrome.storage.session.set({ [TOKEN_SESSION_KEY]: cachedToken }).catch(() => {});
    }
    return cachedToken;
  }
  return null;
}

async function callEngineFast(path, bodyObj, isProbe = false) {
  const t0 = performance.now();
  let token = await getSessionToken(false);

  if (token) {
    try {
      const fTimeout = isProbe ? 38000 : 4500;
      let res = await fetchWithTimeout(ENGINE_BASE + path, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "Authorization": "Bearer " + token
        },
        body: JSON.stringify(bodyObj)
      }, fTimeout);

      if (res.status === 401) {
        token = await getSessionToken(true);
        if (token) {
          res = await fetchWithTimeout(ENGINE_BASE + path, {
            method: "POST",
            headers: {
              "Content-Type": "application/json",
              "Authorization": "Bearer " + token
            },
            body: JSON.stringify(bodyObj)
          }, fTimeout);
        }
      }

      if (res.ok) {
        const data = await res.json();
        const ms = Math.max(1, Math.round(performance.now() - t0));
        return isProbe
          ? { ok: true, ipc_ms: ms, probe: data }
          : { ok: true, ipc_ms: ms, job: data };
      }
      if (res.status !== 403) {
        return { ok: false, status: res.status, error: await res.text() };
      }
    } catch (_) {}
  }

  return sendViaNativePort({ ...bodyObj, action: isProbe ? "probe" : "download" });
}

let skipCaptureDomains = [];

async function syncHostExclusions() {
  try {
    const token = await getSessionToken(false);
    if (!token) return;
    const res = await fetch(ENGINE_BASE + "/api/v1/host-rules", {
      headers: { "Authorization": "Bearer " + token }
    });
    if (res.ok) {
      const rules = await res.json();
      skipCaptureDomains = rules.filter((r) => r.skip_capture).map((r) => r.domain.toLowerCase());
      chrome.storage.local.set({ hp_skip_domains_v6: skipCaptureDomains }).catch(() => {});
    }
    const sRes = await fetch(ENGINE_BASE + "/api/v1/settings", {
      headers: { "Authorization": "Bearer " + token }
    });
    if (sRes.ok) {
      const st = await sRes.json();
      chrome.storage.local.set({
        hp_smart_mode_v83: {
          enabled: Boolean(st.smart_mode_enabled),
          preset: st.smart_mode_preset || "1080p_mp4",
          dir: st.smart_mode_dir || ""
        }
      }).catch(() => {});
    }
  } catch (_) {}
}

function isHostSkipped(rawUrl) {
  try {
    const h = new URL(rawUrl).hostname.toLowerCase();
    return skipCaptureDomains.some((d) => h === d || h.endsWith("." + d));
  } catch (_) {
    return false;
  }
}

getSessionToken(false).then(() => syncHostExclusions()).catch(() => {});
setInterval(syncHostExclusions, 60000);

const YT_ITAGS = {
  313: { res: "2160p 4K", codec: "VP9", ext: "mkv", kind: "video" },
  401: { res: "2160p 4K", codec: "AV1", ext: "mp4", kind: "video" },
  315: { res: "2160p60 4K", codec: "VP9", ext: "mkv", kind: "video" },
  271: { res: "1440p 2K", codec: "VP9", ext: "mkv", kind: "video" },
  400: { res: "1440p 2K", codec: "AV1", ext: "mp4", kind: "video" },
  308: { res: "1440p60 2K", codec: "VP9", ext: "mkv", kind: "video" },
  299: { res: "1080p60 HD", codec: "H.264", ext: "mp4", kind: "video" },
  303: { res: "1080p60 HD", codec: "VP9", ext: "mkv", kind: "video" },
  137: { res: "1080p HD", codec: "H.264", ext: "mp4", kind: "video" },
  248: { res: "1080p HD", codec: "VP9", ext: "mkv", kind: "video" },
  399: { res: "1080p HD", codec: "AV1", ext: "mp4", kind: "video" },
  298: { res: "720p60 HD", codec: "H.264", ext: "mp4", kind: "video" },
  302: { res: "720p60 HD", codec: "VP9", ext: "mkv", kind: "video" },
  136: { res: "720p HD", codec: "H.264", ext: "mp4", kind: "video" },
  247: { res: "720p HD", codec: "VP9", ext: "mkv", kind: "video" },
  398: { res: "720p HD", codec: "AV1", ext: "mp4", kind: "video" },
  22:  { res: "720p HD", codec: "H.264+AAC", ext: "mp4", kind: "muxed" },
  135: { res: "480p SD", codec: "H.264", ext: "mp4", kind: "video" },
  244: { res: "480p SD", codec: "VP9", ext: "mkv", kind: "video" },
  397: { res: "480p SD", codec: "AV1", ext: "mp4", kind: "video" },
  134: { res: "360p", codec: "H.264", ext: "mp4", kind: "video" },
  243: { res: "360p", codec: "VP9", ext: "mkv", kind: "video" },
  18:  { res: "360p", codec: "H.264+AAC", ext: "mp4", kind: "muxed" },
  133: { res: "240p", codec: "H.264", ext: "mp4", kind: "video" },
  242: { res: "240p", codec: "VP9", ext: "mkv", kind: "video" },
  160: { res: "144p", codec: "H.264", ext: "mp4", kind: "video" },
  278: { res: "144p", codec: "VP9", ext: "mkv", kind: "video" },
  140: { res: "Audio 128k", codec: "AAC", ext: "m4a", kind: "audio" },
  141: { res: "Audio 256k", codec: "AAC", ext: "m4a", kind: "audio" },
  251: { res: "Audio 160k", codec: "Opus", ext: "webm", kind: "audio" },
  250: { res: "Audio 70k", codec: "Opus", ext: "webm", kind: "audio" },
  249: { res: "Audio 50k", codec: "Opus", ext: "webm", kind: "audio" }
};

const CAPTURE_EXTS = new Set([
  "3gp", "3g2", "asf", "avi", "divx", "f4v", "flv", "h265", "hevc", "m2ts",
  "m3u8", "m4s", "m4v", "mkv", "mov", "mp4", "mpd", "mpe", "mpeg", "mpg",
  "mts", "ogv", "qt", "rm", "rmvb", "ts", "vob", "webm", "wmv",
  "aac", "ac3", "aif", "aiff", "alac", "amr", "ape", "dff", "dsf", "dts",
  "flac", "m4a", "m4b", "mid", "midi", "mka", "mp2", "mp3", "mpa", "oga",
  "ogg", "opus", "ra", "wav", "wma", "wv",
  "ai", "apng", "arw", "avif", "bmp", "cr2", "cr3", "dng", "eps", "gif",
  "gifv", "heic", "heif", "ico", "jfif", "jpeg", "jpg", "jxl", "nef", "orf",
  "png", "psd", "raw", "rw2", "svg", "tif", "tiff", "webp",
  "3ds", "3mf", "abc", "blend", "c4d", "dae", "dds", "exr", "fbx", "glb",
  "gltf", "hdr", "iges", "igs", "ktx", "ktx2", "ma", "max", "mb", "mtl",
  "obj", "ply", "step", "stl", "stp", "usd", "usda", "usdc", "usdz", "vrm",
  "wrl", "x3d",
  "7z", "ace", "arj", "bz2", "cab", "dmg", "gz", "gzip", "img", "iso",
  "lz", "lzh", "lzma", "rar", "sea", "sit", "sitx", "tar", "vhd", "vhdx",
  "xz", "z", "zip", "zst",
  "apk", "appimage", "bin", "deb", "exe", "ipa", "msi", "msu", "nupkg",
  "pkg", "rpm", "run", "vsix", "wasm", "whl",
  "ass", "azw3", "cbr", "cbz", "csv", "doc", "docx", "epub", "json", "mobi",
  "odp", "ods", "odt", "parquet", "pdf", "plj", "pps", "ppt", "pptx", "rtf",
  "srt", "ssa", "torrent", "tsv", "ttml", "vtt", "xls", "xlsx", "xml",
  "txt", "md", "djvu", "tex", "log", "yaml", "yml", "ppsx", "pages", "numbers", "key", "ics", "otf", "ttf", "woff", "woff2"
]);

const MODEL_3D_EXTS = new Set([
  "3ds", "3mf", "abc", "blend", "c4d", "dae", "dds", "exr", "fbx", "glb",
  "gltf", "hdr", "iges", "igs", "ktx", "ktx2", "ma", "max", "mb", "mtl",
  "obj", "ply", "step", "stl", "stp", "usd", "usda", "usdc", "usdz", "vrm",
  "wrl", "x3d"
]);

const IMAGE_GIF_EXTS = new Set([
  "ai", "apng", "arw", "avif", "bmp", "cr2", "cr3", "dng", "eps", "gif",
  "gifv", "heic", "heif", "ico", "jfif", "jpeg", "jpg", "jxl", "nef", "orf",
  "png", "psd", "raw", "rw2", "svg", "tif", "tiff", "webp"
]);

const MEDIA_MIME_PREFIXES = [
  "video/",
  "audio/",
  "model/",
  "application/vnd.apple.mpegurl",
  "application/x-mpegurl",
  "application/dash+xml"
];

const VOLATILE_PARAMS = ["range", "rn", "rbuf", "_", "cb", "rand", "nocache"];

const tabMediaMap = new Map();
const tabYtAudioMap = new Map();
const requestHeadersCache = new Map();
const redirectMap = new Map(); // originalUrl -> resolved final CDN URL
let bypassActive = false;
let interceptEnabled = true;
try {
  chrome.storage.local.get({ hpInterceptEnabled: true }, (st) => {
    if (st && typeof st.hpInterceptEnabled === "boolean") interceptEnabled = st.hpInterceptEnabled;
  });
} catch (_) {}

function buildDedupeKey(rawUrl) {
  try {
    const u = new URL(rawUrl);
    for (const p of VOLATILE_PARAMS) u.searchParams.delete(p);
    return u.toString();
  } catch (_) {
    return rawUrl;
  }
}

function kindPriority(kind) {
  if (kind === "video") return 4;
  if (kind === "audio") return 3;
  if (kind === "3d") return 2;
  if (kind === "document") return 2;
  if (kind === "gif") return 1;
  return 0;
}

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    void chrome.runtime.lastError;
    chrome.contextMenus.create({
      id: "hyperpull-link",
      title: "Download with HyperPull",
      contexts: ["link", "video", "audio", "image", "page"]
    }, () => { void chrome.runtime.lastError; });
    chrome.contextMenus.create({
      id: "hyperpull-all-links",
      title: "Send All Page Links to HyperPull LinkGrabber",
      contexts: ["page", "selection"]
    }, () => { void chrome.runtime.lastError; });
  });
});

async function syncSiteCookiesToVault(targetUrl) {
  const token = await getSessionToken(false);
  if (!token) return { ok: false, error: "HyperPull engine offline or Extension ID not saved" };
  const cookies = await chrome.cookies.getAll({ url: targetUrl });
  if (!cookies || cookies.length === 0) {
    return { ok: false, error: "No browser cookies found for this site" };
  }
  const lines = ["# Netscape HTTP Cookie File"];
  for (const c of cookies) {
    const dom = (c.httpOnly ? "#HttpOnly_" : "") + (c.domain || "");
    const includeSub = (c.domain || "").startsWith(".") ? "TRUE" : "FALSE";
    const path = c.path || "/";
    const secure = c.secure ? "TRUE" : "FALSE";
    const exp = c.expirationDate ? Math.floor(c.expirationDate) : 0;
    lines.push([dom, includeSub, path, secure, exp, c.name, c.value].join("\t"));
  }
  const res = await fetchWithTimeout(ENGINE_BASE + "/api/v1/cookies/import", {
    method: "POST",
    headers: { "Content-Type": "application/json", "Authorization": "Bearer " + token },
    body: JSON.stringify({ cookies_txt: lines.join("\n") })
  }, 5000);
  if (!res.ok) return { ok: false, error: await res.text() };
  return await res.json();
}

async function sendAllPageLinksToLinkGrabber(tabId) {
  const token = await getSessionToken(false);
  if (!token) return { ok: false, error: "HyperPull engine offline" };
  let resp = null;
  try {
    resp = await chrome.tabs.sendMessage(tabId, { type: "COLLECT_ALL_PAGE_LINKS" });
  } catch (e) {
    return { ok: false, error: "Refresh page (F5) first" };
  }
  const urls = Array.isArray(resp?.urls) ? resp.urls : [];
  if (!urls.length) return { ok: false, error: "No downloadable links found on page" };
  const res = await fetchWithTimeout(ENGINE_BASE + "/api/v1/linkgrabber/inbox", {
    method: "POST",
    headers: { "Content-Type": "application/json", "Authorization": "Bearer " + token },
    body: JSON.stringify({ urls })
  }, 5000);
  if (!res.ok) return { ok: false, error: await res.text() };
  return await res.json();
}

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  if (info.menuItemId === "hyperpull-all-links") {
    if (tab?.id != null) {
      const lgRes = await sendAllPageLinksToLinkGrabber(tab.id).catch(() => null);
      if (lgRes && lgRes.ok) {
        chrome.tabs.sendMessage(tab.id, {
          type: "HP_SHOW_TOAST",
          text: `Sent ${lgRes.count || "page"} link(s) to LinkGrabber Studio ✓`
        }).catch(() => {});
      }
    }
    return;
  }
  const targetUrl = info.linkUrl || info.srcUrl || tab?.url;
  if (targetUrl) {
    const forcedCat = info.mediaType === "image" ? "Images" : info.mediaType === "audio" ? "Audio" : null;
    let exactTitle = tab?.title || null;
    if (tab?.id != null) {
      try {
        const resp = await chrome.tabs.sendMessage(tab.id, { type: "GET_EXACT_TITLE" });
        if (resp && resp.title) exactTitle = resp.title;
      } catch (_) {}
    }
    await sendDownloadToEngine({
      url: targetUrl,
      page_title: exactTitle,
      referer: tab?.url || "",
      incognito: tab?.incognito || false,
      category: forcedCat
    });
    if (tab?.id != null) {
      chrome.tabs.sendMessage(tab.id, {
        type: "HP_SHOW_TOAST",
        text: "Sent 1 link to HyperPull → Auto-Sorted Folder ✓"
      }).catch(() => {});
    }
  }
});

chrome.webRequest.onSendHeaders.addListener(
  (details) => {
    if (details.tabId < 0) return;
    const hdrs = {};
    for (const h of details.requestHeaders || []) {
      hdrs[h.name.toLowerCase()] = h.value || "";
    }
    requestHeadersCache.set(details.requestId, hdrs);
    if (requestHeadersCache.size > 800) {
      requestHeadersCache.delete(requestHeadersCache.keys().next().value);
    }
  },
  { urls: ["http://*/*", "https://*/*"] },
  ["requestHeaders", "extraHeaders"]
);


chrome.webRequest.onBeforeRedirect.addListener(
  (details) => {
    if (details.tabId < 0 || !details.url || !details.redirectUrl) return;
    redirectMap.set(details.url, details.redirectUrl);
    if (redirectMap.size > 1000) {
      redirectMap.delete(redirectMap.keys().next().value);
    }
  },
  { urls: ["http://*/*", "https://*/*"] }
);

function resolveRedirectChain(rawUrl) {
  let cur = rawUrl;
  for (let i = 0; i < 6; i++) {
    const nxt = redirectMap.get(cur);
    if (!nxt || nxt === cur) break;
    cur = nxt;
  }
  return cur;
}

chrome.webRequest.onHeadersReceived.addListener(
  (details) => {
    if (details.tabId < 0 || details.statusCode < 200 || details.statusCode >= 400) return;
    const headers = details.responseHeaders || [];
    const getHdr = (name) => headers.find((h) => h.name.toLowerCase() === name)?.value || "";

    const ct = getHdr("content-type").toLowerCase();
    const cd = getHdr("content-disposition");
    const acceptRanges = getHdr("accept-ranges").toLowerCase();
    const cr = getHdr("content-range");

    let cl = parseInt(getHdr("content-length") || "0", 10);
    if (cr.includes("/")) {
      const totalFromRange = parseInt(cr.split("/").pop(), 10);
      if (totalFromRange > cl) cl = totalFromRange;
    }

    const lowerUrl = details.url.toLowerCase();

    if (lowerUrl.includes("googlevideo.com/videoplayback")) {
      if (lowerUrl.includes("ump=1")) return;
      try {
        const u = new URL(details.url);
        const itag = parseInt(u.searchParams.get("itag") || "0", 10);
        const clen = parseInt(u.searchParams.get("clen") || "0", 10) || cl;
        if (!itag || clen < 32768) return;

        u.searchParams.delete("range");
        u.searchParams.delete("rn");
        u.searchParams.delete("rbuf");
        const cleanUrl = u.toString();

        const mimeParam = (u.searchParams.get("mime") || ct || "").toLowerCase();
        const meta = YT_ITAGS[itag] || {
          res: mimeParam.startsWith("audio/") ? "Audio" : `Video (itag ${itag})`,
          codec: mimeParam.includes("webm") ? "VP9/Opus" : "MP4",
          ext: mimeParam.startsWith("audio/") ? (mimeParam.includes("webm") ? "webm" : "m4a") : "mp4",
          kind: mimeParam.startsWith("audio/") ? "audio" : "video"
        };

        const reqHdrs = requestHeadersCache.get(details.requestId) || {};
        if (!tabMediaMap.has(details.tabId)) tabMediaMap.set(details.tabId, new Map());
        const tabSet = tabMediaMap.get(details.tabId);

        if (meta.kind === "audio") {
          const prevA = tabYtAudioMap.get(details.tabId);
          if (!prevA || meta.ext === "m4a" || clen > prevA.size) {
            tabYtAudioMap.set(details.tabId, { url: cleanUrl, size: clen, ext: meta.ext, headers: reqHdrs });
            for (const entry of tabSet.values()) {
              if (entry.ytVideoOnly && !entry.audio_url) {
                entry.audio_url = cleanUrl;
                entry.size = (entry.video_size || entry.size) + clen;
              }
            }
          }
          tabSet.set(`yt_${itag}`, {
            url: cleanUrl,
            mime: `${meta.res} • ${meta.codec}`,
            raw_mime: mimeParam,
            kind: "audio",
            category: "Audio",
            ext: meta.ext,
            size: clen,
            isManifest: false,
            headers: reqHdrs
          });
        } else {
          const pairedAudio = meta.kind === "video" ? tabYtAudioMap.get(details.tabId) : null;
          tabSet.set(`yt_${itag}`, {
            url: cleanUrl,
            audio_url: pairedAudio ? pairedAudio.url : null,
            ytVideoOnly: meta.kind === "video",
            video_size: clen,
            mime: `${meta.res} • ${meta.codec}`,
            raw_mime: mimeParam,
            kind: "video",
            category: "Video",
            ext: meta.ext,
            size: pairedAudio ? (clen + pairedAudio.size) : clen,
            isManifest: false,
            headers: reqHdrs
          });
        }
        pushTabStreams(details.tabId);
      } catch (_) {}
      return;
    }

    if (details.statusCode >= 300 && details.statusCode < 400) return;

    const ext = extractExtension(lowerUrl);
    const isMediaInitiator = details.type === "media";
    const isHls = ct.includes("mpegurl") || ext === "m3u8" || lowerUrl.includes(".m3u8");
    const isDash = ct.includes("dash+xml") || ext === "mpd" || lowerUrl.includes(".mpd");
    const isMp2tChunk = ct.includes("mp2t") || ext === "ts" || ext === "m4s" || (ext === "m4v" && lowerUrl.includes("seg"));
    const looksLikeHlsSegment =
      isMp2tChunk && (cl === 0 || cl < 20 * 1024 * 1024) &&
      (/(seg|chunk|frag|part|media|hls|index|_[0-9]{2,}|-[0-9]{2,}|\.ts(\?|$)|\.m4s(\?|$))/i.test(lowerUrl) || ct.includes("mp2t"));
    const existingTabSet = tabMediaMap.get(details.tabId);
    const tabHasManifest = existingTabSet ? Array.from(existingTabSet.values()).some((v) => v.isManifest) : false;
    if (looksLikeHlsSegment && (tabHasManifest || (cl > 0 && cl < 12 * 1024 * 1024))) return;
    const isTs = (ext === "ts" || ext === "m2ts") && ct.includes("mp2t") && cl >= 20 * 1024 * 1024;
    const is3D = ct.startsWith("model/") || MODEL_3D_EXTS.has(ext);
    const isGif = (ct.includes("image/gif") || ext === "gif") && cl >= 153600;
    const isOctetVideo =
      (ct.includes("octet-stream") || ct === "") &&
      (isMediaInitiator || cl >= 1048576 || (acceptRanges === "bytes" && cr.includes("/")));
    const isDocMime =
      ct.includes("application/pdf") ||
      ct.includes("application/msword") ||
      ct.includes("openxmlformats-officedocument") ||
      ct.includes("oasis.opendocument") ||
      ct.includes("application/epub") ||
      ct.includes("application/rtf") ||
      ct.includes("text/csv");
    const isAttachment = cd.toLowerCase().includes("attachment") && (isDocMime ? cl >= 1024 : cl >= 262144);
    const isDirectMedia =
      isMediaInitiator ||
      (MEDIA_MIME_PREFIXES.some((p) => ct.startsWith(p)) && (cl === 0 || cl >= 131072));

    if (!isHls && !isDash && !isTs && !is3D && !isDocMime && !isGif && !isOctetVideo && !isAttachment && !isDirectMedia) return;

    if (!tabMediaMap.has(details.tabId)) tabMediaMap.set(details.tabId, new Map());
    const tabSet = tabMediaMap.get(details.tabId);
    const reqHdrs = requestHeadersCache.get(details.requestId) || {};

    const dedupeKey = buildDedupeKey(details.url);
    const prev = tabSet.get(dedupeKey);
    const mergedSize = Math.max(cl || 0, prev?.size || 0);

    const kind = is3D
      ? "3d"
      : isDocMime
      ? "document"
      : isGif
      ? "gif"
      : ct.startsWith("audio/")
      ? "audio"
      : "video";

    const label = is3D
      ? `3D Model (.${ext || "glb"})`
      : isDocMime
      ? `Document (${(ext || (ct.includes("pdf") ? "pdf" : "doc")).toUpperCase()})`
      : isGif
      ? "Animated GIF"
      : isDash
      ? "MPEG-DASH (.mpd)"
      : isHls
      ? "HLS (.m3u8 -> MP4)"
      : isTs
      ? "TS Video (-> MP4)"
      : ct.startsWith("video/")
      ? ct.split(";")[0].replace("video/", "").toUpperCase()
      : ct.startsWith("audio/")
      ? ct.split(";")[0].replace("audio/", "Audio ").toUpperCase()
      : "VIDEO (MP4)";

    const category = is3D ? "3D Models" : isDocMime ? "Documents" : isGif ? "Images" : kind === "audio" ? "Audio" : "Video";
    const resolvedExt = isHls || isDash || isTs
      ? "mp4"
      : (ext && ext !== "php" && ext !== "aspx" && ext.length <= 5 ? ext : (kind === "audio" ? "mp3" : kind === "gif" ? "gif" : "mp4"));

    if (mergedSize > 0) {
      for (const [k, existing] of tabSet.entries()) {
        if (k !== dedupeKey && (existing.size || 0) === 0 && resolveRedirectChain(existing.url) === details.url) {
          tabSet.delete(k);
        }
      }
    }
    if (isHls || isDash) {
      for (const [k, existing] of tabSet.entries()) {
        if (!existing.isManifest && (existing.raw_mime === "video/mp2t" || existing.mime === "MP2T" || existing.mime === "TS Video (-> MP4)")) {
          tabSet.delete(k);
        }
      }
    }
    tabSet.set(dedupeKey, {
      url: details.url,
      mime: label,
      raw_mime: ct.split(";")[0] || "video/mp4",
      kind,
      category,
      ext: resolvedExt,
      size: mergedSize,
      isManifest: isHls || isDash,
      headers: Object.keys(reqHdrs).length ? reqHdrs : (prev?.headers || {})
    });

    pushTabStreams(details.tabId);
  },
  { urls: ["http://*/*", "https://*/*"] },
  ["responseHeaders"]
);

function pushTabStreams(tabId) {
  const tabSet = tabMediaMap.get(tabId);
  if (!tabSet) return;
  const items = Array.from(tabSet.values())
    .sort((a, b) => {
      const pDiff = kindPriority(b.kind) - kindPriority(a.kind);
      if (pDiff !== 0) return pDiff;
      const mDiff = (b.isManifest ? 1 : 0) - (a.isManifest ? 1 : 0);
      if (mDiff !== 0) return mDiff;
      const hDiff = (b.height || 0) - (a.height || 0);
      if (hDiff !== 0) return hDiff;
      const bDiff = (b.bandwidth || 0) - (a.bandwidth || 0);
      if (bDiff !== 0) return bDiff;
      return (b.size || 0) - (a.size || 0);
    })
    .slice(0, 16)
    .map(({ headers, ...rest }) => rest);

  chrome.tabs.sendMessage(tabId, { type: "MEDIA_DETECTED", items }).catch(() => {});
}

chrome.downloads.onCreated.addListener(async (item) => {
  if (bypassActive || !interceptEnabled || !item.url || !item.url.startsWith("http") || isHostSkipped(item.url) || (item.referrer && isHostSkipped(item.referrer))) return;
  const ext = extractExtension(item.filename || item.url);
  const mLow = (item.mime || "").toLowerCase();
  const isDocDownloadMime =
    mLow.includes("application/pdf") ||
    mLow.includes("application/msword") ||
    mLow.includes("openxmlformats-officedocument") ||
    mLow.includes("oasis.opendocument") ||
    mLow.includes("application/epub") ||
    mLow.includes("application/rtf") ||
    mLow.includes("text/csv");
  if (!CAPTURE_EXTS.has(ext) && !isDocDownloadMime) return;

  chrome.downloads.cancel(item.id, () => {
    void chrome.runtime.lastError;
    chrome.downloads.erase({ id: item.id }, () => { void chrome.runtime.lastError; });
  });

  await sendDownloadToEngine({
    url: item.url,
    filename: item.filename || null,
    referer: item.referrer || "",
    known_size: item.fileSize > 0 ? item.fileSize : null,
    known_mime: item.mime || null,
    incognito: item.incognito || false
  });
});

chrome.tabs.onRemoved.addListener((tabId) => {
  tabMediaMap.delete(tabId);
  tabYtAudioMap.delete(tabId);
});

chrome.tabs.onUpdated.addListener((tabId, changeInfo) => {
  if (changeInfo.url) {
    tabMediaMap.delete(tabId);
    tabYtAudioMap.delete(tabId);
  }
});

chrome.runtime.onMessage.addListener((msg, sender, sendResponse) => {
  if (msg.type === "MODIFIER_STATE") {
    bypassActive = Boolean(msg.bypass);
    sendResponse({ ok: true });
  } else if (msg.type === "HLS_PLAYLIST_CAPTURED") {
    const tabId = sender.tab?.id;
    const isSafeRemoteHttpUrl = (raw) => {
      if (typeof raw !== "string" || raw.length > 4096) return false;
      try {
        const u = new URL(raw);
        if (u.protocol !== "http:" && u.protocol !== "https:") return false;
        const h = u.hostname.toLowerCase();
        if (h === "localhost" || h === "127.0.0.1" || h === "::1" || h === "[::1]" || h.endsWith(".local")) return false;
        return true;
      } catch (_) {
        return false;
      }
    };
    if (tabId == null || tabId < 0 || !isSafeRemoteHttpUrl(msg.url)) return;
    if (!tabMediaMap.has(tabId)) tabMediaMap.set(tabId, new Map());
    const tabSet = tabMediaMap.get(tabId);

    for (const [k, existing] of tabSet.entries()) {
      if (!existing.isManifest && (existing.raw_mime === "video/mp2t" || existing.mime === "MP2T" || existing.mime === "TS Video (-> MP4)")) {
        tabSet.delete(k);
      }
    }

    const fmtDur = (secs) => {
      if (!secs || secs < 1) return "";
      const h = Math.floor(secs / 3600);
      const m = Math.floor((secs % 3600) / 60);
      const s = Math.floor(secs % 60);
      if (h > 0) return `${h}h ${m}m`;
      if (m > 0) return `${m}m ${s}s`;
      return `${s}s`;
    };

    const safeFrameRef = isSafeRemoteHttpUrl(msg.frameUrl) ? msg.frameUrl : (sender.tab?.url || "");
    const refHdrs = { referer: safeFrameRef };
    if (msg.kind === "hls_master" && Array.isArray(msg.variants) && msg.variants.length > 0) {
      tabSet.delete(buildDedupeKey(msg.url));
      const sorted = msg.variants.filter((v) => v && isSafeRemoteHttpUrl(v.url)).slice(0, 12).sort((a, b) => ((b.height || 0) - (a.height || 0)) || ((b.bandwidth || 0) - (a.bandwidth || 0)));
      for (const v of sorted.slice(0, 6)) {
        const resTag = v.height > 0 ? `${v.height}p${v.height >= 720 ? " HD" : ""}` : "Stream";
        const kbps = v.bandwidth > 0 ? `${Math.round(v.bandwidth / 1000)} kbps` : "";
        const metaStr = [resTag, kbps].filter(Boolean).join(" · ");
        for (const outExt of ["mp4", "ts"]) {
          const vKey = `hls_${outExt}_${buildDedupeKey(v.url)}`;
          const prev = tabSet.get(vKey);
          const durStr = prev?.durationSecs ? fmtDur(prev.durationSecs) : "";
          const badgeLbl = `${outExt.toUpperCase()} · ${metaStr}${durStr ? " · " + durStr : ""}`;
          tabSet.set(vKey, {
            url: v.url,
            mime: badgeLbl,
            raw_mime: "application/vnd.apple.mpegurl",
            kind: "video",
            category: "Video",
            ext: outExt,
            output_format: outExt,
            height: v.height || 0,
            bandwidth: v.bandwidth || 0,
            durationSecs: prev?.durationSecs || 0,
            size: prev?.size || 0,
            isManifest: true,
            headers: { ...refHdrs, ...(prev?.headers || {}) }
          });
        }
      }
      pushTabStreams(tabId);
    } else if (msg.kind === "hls_media") {
      const durSecs = msg.durationSecs || 0;
      const durStr = fmtDur(durSecs);
      let updatedVariant = false;
      const targetKey = buildDedupeKey(msg.url);
      for (const entry of tabSet.values()) {
        if (entry.isManifest && (buildDedupeKey(entry.url) === targetKey || entry.durationSecs === 0)) {
          if (durSecs > 0 && (!entry.durationSecs || buildDedupeKey(entry.url) === targetKey)) {
            entry.durationSecs = durSecs;
            if (entry.bandwidth > 0) {
              entry.size = Math.round((entry.bandwidth / 8) * durSecs);
            }
            if (durStr && !entry.mime.includes(durStr)) {
              entry.mime = `${entry.mime} · ${durStr}`;
            }
            if (buildDedupeKey(entry.url) === targetKey) updatedVariant = true;
          }
        }
      }
      if (!updatedVariant) {
        const hasMasterVariants = Array.from(tabSet.values()).some((e) => e.isManifest && (e.height > 0 || e.bandwidth > 0));
        if (!hasMasterVariants) {
          for (const outExt of ["mp4", "ts"]) {
            const mKey = `hls_${outExt}_${targetKey}`;
            tabSet.set(mKey, {
              url: msg.url,
              mime: `${outExt.toUpperCase()} · HLS Stream${durStr ? " · " + durStr : ""}`,
              raw_mime: "application/vnd.apple.mpegurl",
              kind: "video",
              category: "Video",
              ext: outExt,
              output_format: outExt,
              height: 0,
              bandwidth: 0,
              durationSecs: durSecs,
              size: 0,
              isManifest: true,
              headers: refHdrs
            });
          }
        }
      }
      pushTabStreams(tabId);
    } else if (msg.kind === "dash_manifest") {
      const dKey = `dash_${buildDedupeKey(msg.url)}`;
      tabSet.set(dKey, {
        url: msg.url,
        mime: "MP4 · MPEG-DASH Stream",
        raw_mime: "application/dash+xml",
        kind: "video",
        category: "Video",
        ext: "mp4",
        output_format: "mp4",
        size: 0,
        isManifest: true,
        headers: refHdrs
      });
      pushTabStreams(tabId);
    }
    sendResponse({ ok: true });
  } else if (msg.type === "DOM_MEDIA_FOUND") {
    const tabId = sender.tab?.id;
    if (tabId == null || tabId < 0 || !msg.url) return;
    if (!tabMediaMap.has(tabId)) tabMediaMap.set(tabId, new Map());
    const tabSet = tabMediaMap.get(tabId);
    const resolvedDomUrl = resolveRedirectChain(msg.url);
    const key = buildDedupeKey(resolvedDomUrl);
    if (!tabSet.has(key)) {
      const isHls = msg.url.toLowerCase().includes(".m3u8");
      const isDash = msg.url.toLowerCase().includes(".mpd");
      tabSet.set(key, {
        url: resolvedDomUrl,
        mime: isHls ? "HLS (.m3u8 -> MP4)" : isDash ? "MPEG-DASH (.mpd)" : (msg.kind === "audio" ? "AUDIO" : "VIDEO (MP4)"),
        raw_mime: msg.mime || "video/mp4",
        kind: msg.kind || "video",
        category: msg.kind === "audio" ? "Audio" : "Video",
        ext: msg.kind === "audio" ? "mp3" : "mp4",
        size: 0,
        isManifest: isHls || isDash,
        headers: { referer: msg.frameUrl || sender.tab?.url || "" }
      });
      pushTabStreams(tabId);
    }
    sendResponse({ ok: true });
  } else if (msg.type === "GET_TAB_STREAMS") {
    const tabId = msg.tabId ?? sender.tab?.id;
    const map = tabMediaMap.get(tabId);
    const list = map
      ? Array.from(map.values())
          .sort((a, b) => {
            const pDiff = kindPriority(b.kind) - kindPriority(a.kind);
            if (pDiff !== 0) return pDiff;
            const mDiff = (b.isManifest ? 1 : 0) - (a.isManifest ? 1 : 0);
            if (mDiff !== 0) return mDiff;
            const hDiff = (b.height || 0) - (a.height || 0);
            if (hDiff !== 0) return hDiff;
            const bDiff = (b.bandwidth || 0) - (a.bandwidth || 0);
            if (bDiff !== 0) return bDiff;
            return (b.size || 0) - (a.size || 0);
          })
          .map(({ headers, ...rest }) => rest)
      : [];
    sendResponse(list);
  } else if (msg.type === "PROBE_URL") {
    callEngineFast("/api/v1/probe", { url: msg.url }, true).then(sendResponse).catch((e) => sendResponse({ ok: false, error: e?.message || "Probe failed" }));
    return true;
  } else if (msg.type === "TRIGGER_FORMAT_DOWNLOAD") {
    sendDownloadToEngine({
      url: msg.url,
      filename: msg.filename || null,
      page_title: msg.page_title || sender.tab?.title || null,
      referer: msg.referer || sender.tab?.url || "",
      incognito: Boolean(msg.incognito || sender.tab?.incognito),
      format_id: msg.format_id || null,
      output_format: msg.output_format || null,
      category: msg.category || null
    }).then(sendResponse).catch((e) => sendResponse({ ok: false, error: e?.message || "Dispatch failed" }));
    return true;
  } else if (msg.type === "TRIGGER_MEDIA_DOWNLOAD") {
    const tabId = msg.tabId ?? sender.tab?.id;
    const tabSet = tabMediaMap.get(tabId);
    let matched = null;
    if (tabSet) {
      for (const entry of tabSet.values()) {
        if (entry.url === msg.url && (!msg.output_format || entry.ext === msg.output_format)) { matched = entry; break; }
      }
      if (!matched) {
        for (const entry of tabSet.values()) {
          if (entry.url === msg.url) { matched = entry; break; }
        }
      }
    }
    sendDownloadToEngine({
      url: msg.url,
      audio_url: matched?.audio_url || msg.audio_url || null,
      known_size: matched?.size > 0 && !matched?.audio_url && !matched?.isManifest ? matched.size : null,
      known_mime: matched?.raw_mime || null,
      output_format: msg.output_format || matched?.output_format || matched?.ext || null,
      filename: msg.filename || null,
      page_title: msg.page_title || sender.tab?.title || null,
      referer: matched?.headers?.referer || sender.tab?.url || "",
      capturedHeaders: matched?.headers || {},
      incognito: Boolean(sender.tab?.incognito),
      category: msg.category || matched?.category || null
    }).then(sendResponse).catch((e) => sendResponse({ ok: false, error: e?.message || "Dispatch failed" }));
    return true;
  } else if (msg.type === "SYNC_SITE_COOKIES") {
    syncSiteCookiesToVault(msg.url || sender.tab?.url || "")
      .then(sendResponse)
      .catch((e) => sendResponse({ ok: false, error: e?.message || "Cookie sync failed" }));
    return true;
  } else if (msg.type === "GET_DESKTOP_STATUS") {
    getSessionToken().then(async (tok) => {
      if (!tok) { sendResponse({ connected: false, jobs: [] }); return; }
      try {
        const r = await fetch(`${ENGINE_BASE}/api/v1/downloads`, { headers: { Authorization: "Bearer " + tok } });
        if (!r.ok) { sendResponse({ connected: false, jobs: [] }); return; }
        const jobs = await r.json();
        sendResponse({ connected: true, version: "12.1.1", jobs });
      } catch (_) {
        sendResponse({ connected: false, jobs: [] });
      }
    });
    return true;
  } else if (msg.type === "OPEN_DESKTOP_DASHBOARD") {
    getSessionToken().then((tok) => {
      const url = tok ? `${ENGINE_BASE}/?token=${encodeURIComponent(tok)}` : `${ENGINE_BASE}/`;
      chrome.tabs.create({ url });
    });
    return true;
  } else if (msg.type === "SET_INTERCEPT_ENABLED") {
    interceptEnabled = Boolean(msg.enabled);
    chrome.storage.local.set({ hpInterceptEnabled: interceptEnabled });
    sendResponse({ ok: true });
    return true;
  } else if (msg.type === "SEND_ALL_LINKS_TO_LG") {
    if (Array.isArray(msg.urls) && msg.urls.length > 0) {
      getSessionToken(false).then(async (tok) => {
        if (!tok) { sendResponse({ ok: false, error: "HyperPull engine offline" }); return; }
        try {
          const res = await fetchWithTimeout(ENGINE_BASE + "/api/v1/linkgrabber/inbox", {
            method: "POST",
            headers: { "Content-Type": "application/json", "Authorization": "Bearer " + tok },
            body: JSON.stringify({ urls: msg.urls })
          }, 5000);
          if (!res.ok) { sendResponse({ ok: false, error: await res.text() }); return; }
          sendResponse(await res.json());
        } catch (e) {
          sendResponse({ ok: false, error: e?.message || "Send failed" });
        }
      });
      return true;
    }
    const tid = msg.tabId ?? sender.tab?.id;
    if (tid == null) {
      sendResponse({ ok: false, error: "No active tab" });
      return false;
    }
    sendAllPageLinksToLinkGrabber(tid)
      .then(sendResponse)
      .catch((e) => sendResponse({ ok: false, error: e?.message || "Send failed" }));
    return true;
  }
});

async function sendDownloadToEngine(opts) {
  const mergedHeaders = { ...(opts.capturedHeaders || {}) };
  if (opts.referer && !mergedHeaders.referer) mergedHeaders.referer = opts.referer;
  if (!mergedHeaders["user-agent"]) mergedHeaders["user-agent"] = navigator.userAgent;

  if (!mergedHeaders.cookie) {
    try {
      let cookies = await chrome.cookies.getAll({ url: opts.url });
      if (cookies.length === 0 && opts.referer && opts.referer.startsWith("http")) {
        try {
          const uHost = new URL(opts.url).hostname.split(".").slice(-2).join(".");
          const rHost = new URL(opts.referer).hostname.split(".").slice(-2).join(".");
          if (uHost === rHost) {
            cookies = await chrome.cookies.getAll({ url: opts.referer });
          }
        } catch (_) {}
      }
      if (cookies.length > 0) {
        mergedHeaders.cookie = cookies.map((c) => `${c.name}=${c.value}`).join("; ");
      }
    } catch (_) {}
  }

  const payload = {
    url: opts.url,
    audio_url: opts.audio_url || null,
    known_size: opts.known_size || null,
    known_mime: opts.known_mime || null,
    filename: opts.filename || null,
    page_title: opts.page_title || null,
    category: opts.category || classifyCategory(opts.filename || opts.url),
    format_id: opts.format_id || null,
    output_format: opts.output_format || null,
    headers: mergedHeaders,
    max_connections: null,
    incognito: Boolean(opts.incognito)
  };
  try {
    const token = await getSessionToken(false);
    if (token) {
      const rcRes = await fetchWithTimeout(ENGINE_BASE + "/api/v1/refresh-capture", {
        headers: { "Authorization": "Bearer " + token }
      }, 350);
      if (rcRes.ok) {
        const rc = await rcRes.json();
        if (rc && rc.armed && rc.job_id) {
          const tinyNoise = opts.known_size > 0 && opts.known_size < 16384;
          if (!tinyNoise) {
            const rf = await callEngineFast(
              "/api/v1/downloads/" + encodeURIComponent(rc.job_id) + "/refresh-url",
              { url: opts.url, headers: mergedHeaders, force_mismatch: false },
              false
            );
            if (rf && rf.ok) return rf;
          }
        }
      }
    }
  } catch (_) {}

  return callEngineFast("/api/v1/downloads", payload, false);
}

function extractExtension(str) {
  const clean = str.split("?")[0].split("#")[0];
  const dot = clean.lastIndexOf(".");
  return dot > -1 ? clean.slice(dot + 1).toLowerCase() : "";
}

function classifyCategory(str) {
  const ext = extractExtension(str);
  if (MODEL_3D_EXTS.has(ext)) return "3D Models";
  if (IMAGE_GIF_EXTS.has(ext)) return "Images";
  if (["mp4", "mkv", "webm", "mov", "avi", "m3u8", "mpd", "ts", "m2ts", "mts", "flv", "3gp", "ogv", "m4v"].includes(ext)) return "Video";
  if (["mp3", "flac", "wav", "aac", "m4a", "opus", "ogg", "wma", "aif", "aiff", "alac", "oga", "mid", "midi"].includes(ext)) return "Audio";
  if (["zip", "7z", "rar", "tar", "gz", "zst", "xz", "bz2", "cab"].includes(ext)) return "Archives";
  if (["exe", "msi", "apk", "dmg", "deb", "rpm", "iso", "appimage", "whl", "vsix"].includes(ext)) return "Software";
  if (["pdf", "doc", "docx", "ppt", "pptx", "pps", "ppsx", "xls", "xlsx", "odt", "ods", "odp", "rtf", "txt", "md", "csv", "tsv", "epub", "mobi", "azw3", "djvu", "cbz", "cbr", "tex", "json", "xml", "yaml", "yml", "parquet", "srt", "vtt", "ass", "ssa", "ttml", "pages", "numbers", "key", "ics", "log"].includes(ext)) return "Documents";
  return "General";
}
