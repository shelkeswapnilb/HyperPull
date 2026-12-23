document.addEventListener("DOMContentLoaded", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  const listEl = document.getElementById("list");
  const statusEl = document.getElementById("status");
  let mode = "media";
  let probeData = null;
  let pageAssets = [];
  let sniffed = [];
  let exactPageTitle = "";

  function fmtBytes(b) {
    if (!b) return "";
    const u = ["B", "KB", "MB", "GB"];
    const i = Math.min(Math.floor(Math.log(b) / Math.log(1024)), u.length - 1);
    return " • " + (b / Math.pow(1024, i)).toFixed(1) + " " + u[i];
  }

  function setTab(next, btn) {
    mode = next;
    document.querySelectorAll(".tab").forEach((b) => b.classList.remove("active"));
    btn.classList.add("active");
    render();
  }

  document.getElementById("tMedia").onclick = (e) => setTab("media", e.target);
  document.getElementById("tDocs").onclick = (e) => setTab("docs", e.target);
  document.getElementById("tImages").onclick = (e) => setTab("images", e.target);
  document.getElementById("t3D").onclick = (e) => setTab("3d", e.target);
  document.getElementById("tStreams").onclick = (e) => setTab("streams", e.target);

  const PREFS_KEY = "hp_bar_prefs_v6";
  const opSlider = document.getElementById("opSlider");
  const opVal = document.getElementById("opVal");
  const fsHideChk = document.getElementById("fsHideChk");

  chrome.storage.local.get(PREFS_KEY, (data) => {
    const p = data[PREFS_KEY] || {};
    const pct = Math.round((typeof p.idleOpacity === "number" ? p.idleOpacity : 0.85) * 100);
    opSlider.value = String(pct);
    opVal.textContent = pct + "%";
    fsHideChk.checked = p.autoHideFullscreen !== false;
  });

  async function saveBarPrefPatch(patch) {
    const data = await chrome.storage.local.get(PREFS_KEY);
    const next = Object.assign({}, data[PREFS_KEY] || {}, patch);
    await chrome.storage.local.set({ [PREFS_KEY]: next });
  }

  opSlider.oninput = () => {
    const pct = parseInt(opSlider.value, 10) || 85;
    opVal.textContent = pct + "%";
    saveBarPrefPatch({ idleOpacity: pct / 100 });
  };
  fsHideChk.onchange = () => {
    saveBarPrefPatch({ autoHideFullscreen: fsHideChk.checked });
  };
  document.getElementById("toggleSiteBar").onclick = () => {
    if (tab?.id != null) {
      chrome.tabs.sendMessage(tab.id, { type: "TOGGLE_SITE_BAR" }, (r) => {
        if (chrome.runtime.lastError) {
          statusEl.textContent = "Refresh this tab (F5) to toggle the floating bar.";
          statusEl.style.color = "#f59e0b";
          return;
        }
        statusEl.textContent = r?.paused ? "Floating bar hidden for this site." : "Floating bar enabled for this site.";
        statusEl.style.color = "#10b981";
      });
    }
  };

  document.getElementById("resetSitePos").onclick = () => {
    if (tab?.id != null) {
      chrome.tabs.sendMessage(tab.id, { type: "RESET_BAR_POSITION" }, () => {
        if (chrome.runtime.lastError) {
          statusEl.textContent = "Refresh this tab (F5) to reset the bar spot.";
          statusEl.style.color = "#f59e0b";
          return;
        }
        statusEl.textContent = "Reset download bar position for this site.";
        statusEl.style.color = "#10b981";
      });
    }
  };
  document.getElementById("clearAllPos").onclick = async () => {
    await chrome.storage.local.remove("hp_bar_positions_v1");
    statusEl.textContent = "Cleared all saved bar positions across all sites.";
    statusEl.style.color = "#10b981";
  };
  const syncCookiesBtn = document.getElementById("syncSiteCookiesBtn");
  if (syncCookiesBtn) {
    syncCookiesBtn.onclick = () => {
      if (!tab?.url || !tab.url.startsWith("http")) {
        statusEl.textContent = "Open an http/https site first to sync cookies.";
        statusEl.style.color = "#f59e0b";
        return;
      }
      syncCookiesBtn.disabled = true;
      syncCookiesBtn.textContent = "Syncing...";
      chrome.runtime.sendMessage({ type: "SYNC_SITE_COOKIES", url: tab.url }, (r) => {
        syncCookiesBtn.disabled = false;
        syncCookiesBtn.textContent = "🍪 Sync Cookies → Vault";
        if (chrome.runtime.lastError) {
          statusEl.textContent = "Bridge error: " + chrome.runtime.lastError.message;
          statusEl.style.color = "#f87171";
          return;
        }
        if (r && r.ok) {
          statusEl.textContent = `🍪 Encrypted & synced ${r.cookies_saved || 0} cookie(s) for ${r.domains_saved || 1} domain(s) into DPAPI Vault ✓`;
          statusEl.style.color = "#10b981";
        } else {
          statusEl.textContent = "Cookie sync failed: " + (r?.error || "Make sure HyperPull is running");
          statusEl.style.color = "#f87171";
        }
      });
    };
  }
  const sendLgBtn = document.getElementById("sendAllLinksLgBtn");
  if (sendLgBtn) {
    sendLgBtn.onclick = () => {
      if (tab?.id == null) return;
      sendLgBtn.disabled = true;
      sendLgBtn.textContent = "Collecting...";
      chrome.runtime.sendMessage({ type: "SEND_ALL_LINKS_TO_LG", tabId: tab.id }, (r) => {
        sendLgBtn.disabled = false;
        sendLgBtn.textContent = "📥 Page Links → Studio";
        if (chrome.runtime.lastError) {
          statusEl.textContent = "Refresh tab (F5) and retry.";
          statusEl.style.color = "#f59e0b";
          return;
        }
        if (r && r.ok) {
          statusEl.textContent = `📥 Sent ${r.added || 0} page link(s) to HyperPull LinkGrabber Studio ✓`;
          statusEl.style.color = "#10b981";
        } else {
          statusEl.textContent = "LinkGrabber send failed: " + (r?.error || "No links found");
          statusEl.style.color = "#f87171";
        }
      });
    };
  }

  function addRow(label, onPull, assetUrl) {
    const row = document.createElement("div");
    row.className = "item";
    if (assetUrl && /^https?:\/\//i.test(assetUrl)) {
      const chk = document.createElement("input");
      chk.type = "checkbox";
      chk.className = "hp-asset-chk";
      chk.value = assetUrl;
      chk.checked = true;
      chk.style.cssText = "accent-color:#0093A5;flex-shrink:0;cursor:pointer;";
      row.appendChild(chk);
    }
    const span = document.createElement("span");
    span.className = "item-lbl";
    span.textContent = label;
    span.title = assetUrl ? (label + "\n" + assetUrl) : label;
    const btn = document.createElement("button");
    btn.className = "pull";
    btn.textContent = "⬇ Pull";
    btn.onclick = () => onPull(btn);
    row.append(span, btn);
    listEl.appendChild(row);
  }

  function render() {
    listEl.textContent = "";
    if (mode === "media") {
      if (!probeData || !probeData.formats?.length) {
        listEl.innerHTML = '<div style="color:#94a3b8;font-size:12px;padding:12px 4px;">No extractable video/audio formats found on this URL yet (check Images/GIF, 3D Models, or Sniffed tabs).</div>';
        return;
      }
      for (const fmt of probeData.formats) {
        addRow(`${fmt.label}${fmtBytes(fmt.filesize)}`, (btn) => {
          btn.textContent = "...";
          const cat = fmt.kind === "audio" ? "Audio" : fmt.kind === "image" ? "Images" : fmt.kind === "3d" ? "3D Models" : fmt.kind === "document" ? "Documents" : fmt.kind === "video" ? "Video" : "General";
          chrome.runtime.sendMessage(
            {
              type: "TRIGGER_FORMAT_DOWNLOAD",
              url: fmt.direct_url || tab.url,
              filename: fmt.direct_url ? (probeData.title.slice(0, 90) + "." + fmt.ext) : null,
              page_title: exactPageTitle || probeData.title || tab.title,
              format_id: fmt.direct_url ? null : fmt.format_id,
              output_format: fmt.output_format,
              category: cat,
              incognito: tab.incognito
            },
            (r) => {
              btn.textContent = (r && r.ok) ? "✓" : "Err";
              statusEl.textContent = (r && r.ok) ? ("Queued: " + fmt.label) : ("Error: " + (r?.error || "Bridge"));
              statusEl.style.color = (r && r.ok) ? "#10b981" : "#f87171";
            }
          );
        });
      }
    } else if (mode === "docs") {
      const domDocs = pageAssets.filter((a) => a.kind === "document");
      const netDocs = sniffed.filter((s) => s.kind === "document").map((s) => ({ url: s.url, label: `${s.mime}${fmtBytes(s.size)}` }));
      const allDocs = [...netDocs, ...domDocs];
      if (!allDocs.length) {
        listEl.innerHTML = '<div style="color:#94a3b8;font-size:12px;padding:12px 4px;">No PDF, Office (.docx/.xlsx/.pptx), CSV, EPUB, or text document links detected on this page.</div>';
        return;
      }
      addRow(`Pull ALL ${allDocs.length} Documents on Page`, (btn) => {
        btn.textContent = "Queuing...";
        for (const d of allDocs) {
          chrome.runtime.sendMessage({ type: "TRIGGER_FORMAT_DOWNLOAD", url: d.url, page_title: exactPageTitle || tab.title, category: "Documents", incognito: tab.incognito }, () => { void chrome.runtime.lastError; });
        }
        btn.textContent = "All Queued ✓";
        statusEl.textContent = `Queued ${allDocs.length} document(s) -> Downloads\\HyperPull\\Documents`;
        statusEl.style.color = "#10b981";
      });
      for (const d of allDocs) {
        addRow(d.label, (btn) => {
          btn.textContent = "...";
          chrome.runtime.sendMessage({ type: "TRIGGER_FORMAT_DOWNLOAD", url: d.url, page_title: exactPageTitle || tab.title, category: "Documents", incognito: tab.incognito }, (r) => {
            if (chrome.runtime.lastError) return;
            btn.textContent = (r && r.ok) ? "✓" : "Err";
            statusEl.textContent = (r && r.ok) ? "Document queued -> Documents folder!" : ("Error: " + (r?.error || "Bridge"));
            statusEl.style.color = (r && r.ok) ? "#10b981" : "#f87171";
          });
        }, d.url);
      }
    } else if (mode === "images") {
      const imgs = pageAssets.filter((a) => a.kind === "image" || a.kind === "gif");
      const sniffedGifs = sniffed.filter((s) => s.kind === "gif").map((s) => ({ url: s.url, label: s.mime, kind: "gif" }));
      const allImgs = [...sniffedGifs, ...imgs];
      if (!allImgs.length) {
        listEl.innerHTML = '<div style="color:#94a3b8;font-size:12px;padding:12px 4px;">No images or GIFs detected on this page.</div>';
        return;
      }
      addRow(`Pull ALL ${allImgs.length} Images & GIFs on Page`, (btn) => {
        btn.textContent = "Queuing...";
        for (const img of allImgs) {
          chrome.runtime.sendMessage({ type: "TRIGGER_FORMAT_DOWNLOAD", url: img.url, page_title: exactPageTitle || tab.title, category: "Images", incognito: tab.incognito }, () => { void chrome.runtime.lastError; });
        }
        btn.textContent = "All Queued ✓";
        statusEl.textContent = `Queued ${allImgs.length} items into Downloads\\HyperPull\\Images`;
        statusEl.style.color = "#10b981";
      });
      for (const img of allImgs) {
        const shortName = img.url.split("/").pop().split("?")[0].slice(0, 26) || "media";
        addRow(`${img.label} • ${shortName}`, (btn) => {
          btn.textContent = "...";
          chrome.runtime.sendMessage({ type: "TRIGGER_FORMAT_DOWNLOAD", url: img.url, page_title: exactPageTitle || tab.title, category: "Images", incognito: tab.incognito }, (r) => {
            if (chrome.runtime.lastError) return;
            btn.textContent = (r && r.ok) ? "✓" : "Err";
          });
        }, img.url);
      }
    } else if (mode === "3d") {
      const dom3d = pageAssets.filter((a) => a.kind === "3d");
      const net3d = sniffed.filter((s) => s.kind === "3d").map((s) => ({ url: s.url, label: `${s.mime}${fmtBytes(s.size)}` }));
      const all3d = [...net3d, ...dom3d];
      if (!all3d.length) {
        listEl.innerHTML = '<div style="color:#94a3b8;font-size:12px;padding:12px 4px;">No 3D models (.glb/.gltf/.obj/.fbx/.stl/.usdz) detected yet. Interact with any 3D viewer on the page to sniff loaded models.</div>';
        return;
      }
      for (const m of all3d) {
        const shortName = m.url.split("/").pop().split("?")[0].slice(0, 26) || "model";
        addRow(`${m.label} • ${shortName}`, (btn) => {
          btn.textContent = "...";
          chrome.runtime.sendMessage({ type: "TRIGGER_MEDIA_DOWNLOAD", tabId: tab.id, url: m.url, page_title: exactPageTitle || tab.title, category: "3D Models" }, (r) => {
            if (chrome.runtime.lastError) return;
            btn.textContent = (r && r.ok) ? "✓" : "Err";
            statusEl.textContent = (r && r.ok) ? "3D Model queued -> 3D_Models folder!" : ("Error: " + (r?.error || "Bridge"));
            statusEl.style.color = (r && r.ok) ? "#10b981" : "#f87171";
          });
        }, m.url);
      }
    } else {
      if (!sniffed.length) {
        listEl.innerHTML = '<div style="color:#94a3b8;font-size:12px;padding:12px 4px;">Play media or load a 3D viewer to sniff live HLS, DASH, TS, MP4, GIF & 3D assets.</div>';
        return;
      }
      for (const st of sniffed) {
        addRow(`${st.mime}${fmtBytes(st.size)}`, (btn) => {
          btn.textContent = "...";
          chrome.runtime.sendMessage({ type: "TRIGGER_MEDIA_DOWNLOAD", tabId: tab.id, url: st.url, page_title: exactPageTitle || tab.title, category: st.category }, (r) => {
            btn.textContent = (r && r.ok) ? "✓" : "Err";
          });
        });
      }
    }
  }

  if (!tab || !tab.url || !tab.url.startsWith("http")) {
    statusEl.textContent = "Open any http/https page to inspect formats.";
    return;
  }

  // 1. Grab <2ms instant YouTube DOM formats from content script immediately (zero spinner!)
  chrome.tabs.sendMessage(tab.id, { type: "GET_EXACT_TITLE" }, (resp) => {
    if (!chrome.runtime.lastError && resp && resp.title) {
      exactPageTitle = resp.title;
    }
  });

  chrome.tabs.sendMessage(tab.id, { type: "GET_INSTANT_YT_PROBE" }, (instant) => {
    if (!chrome.runtime.lastError && instant && instant.formats?.length) {
      probeData = instant;
      statusEl.textContent = `⚡ ${instant.formats.length} formats ready in <2 ms!`;
      statusEl.style.color = "#10b981";
      render();
    }
  });

  // 2. Also query engine probe in background (instant if cached in Rust RAM!)
  chrome.runtime.sendMessage({ type: "PROBE_URL", url: tab.url }, (res) => {
    if (chrome.runtime.lastError) return;
    if (res && res.ok && res.probe) {
      probeData = res.probe;
      statusEl.textContent = `⚡ ${probeData.formats.length} formats ready (${res.ipc_ms || 1} ms)!`;
      statusEl.style.color = "#10b981";
      render();
    } else if (!probeData) {
      statusEl.textContent = res?.error || "Make sure HyperPull is running and Extension ID is saved in Settings.";
      statusEl.style.color = "#f59e0b";
      render();
    }
  });

  chrome.tabs.sendMessage(tab.id, { type: "SCAN_PAGE_ASSETS" }, (assets) => {
    if (!chrome.runtime.lastError && Array.isArray(assets)) {
      pageAssets = assets;
      if (mode === "images" || mode === "3d" || mode === "docs") render();
    }
  });

  chrome.runtime.sendMessage({ type: "GET_TAB_STREAMS", tabId: tab.id }, (items) => {
    if (chrome.runtime.lastError) return;
    if (Array.isArray(items)) {
      sniffed = items;
      if (mode === "streams" || mode === "3d" || mode === "images" || mode === "docs") render();
    }
  });
});


// ================= HYPERPULL v12.0 SANZO WADA POPOVER HANDSHAKE & LIVE MINI-QUEUE =================
(function initWadaPopoverBridge() {
  const connDot = document.getElementById("connDot");
  const connText = document.getElementById("connText");
  const launchBtn = document.getElementById("launchAppBtn");
  const openMainBtn = document.getElementById("openMainBtn");
  const interceptChk = document.getElementById("interceptChk");
  const mqAgg = document.getElementById("mqAggSpeed");
  const mqRows = document.getElementById("mqTopRows");
  const sendSelBtn = document.getElementById("sendSelectedLgBtn");

  if (interceptChk && chrome.storage && chrome.storage.local) {
    chrome.storage.local.get({ hpInterceptEnabled: true }, (st) => {
      interceptChk.checked = st.hpInterceptEnabled !== false;
    });
    interceptChk.addEventListener("change", () => {
      chrome.storage.local.set({ hpInterceptEnabled: interceptChk.checked });
      chrome.runtime.sendMessage({ type: "SET_INTERCEPT_ENABLED", enabled: interceptChk.checked }, () => { void chrome.runtime.lastError; });
    });
  }

  function openDesktopWindow() {
    chrome.runtime.sendMessage({ type: "OPEN_DESKTOP_DASHBOARD" }, () => { void chrome.runtime.lastError; });
  }
  if (launchBtn) launchBtn.addEventListener("click", openDesktopWindow);
  if (openMainBtn) openMainBtn.addEventListener("click", openDesktopWindow);

  if (sendSelBtn) {
    sendSelBtn.addEventListener("click", () => {
      const checked = Array.from(document.querySelectorAll(".hp-asset-chk:checked")).map((c) => c.value);
      if (!checked.length) {
        document.getElementById("sendAllLinksLgBtn")?.click();
        return;
      }
      chrome.runtime.sendMessage({ type: "SEND_ALL_LINKS_TO_LG", urls: checked }, (resp) => {
        if (chrome.runtime.lastError) return;
        const st = document.getElementById("status");
        if (st) st.textContent = (resp && resp.ok) ? `Sent ${checked.length} asset(s) to LinkGrabber ✓` : "Launch HyperPull Desktop first";
      });
    });
  }

  function refreshLiveMiniQueue() {
    chrome.runtime.sendMessage({ type: "GET_DESKTOP_STATUS" }, (resp) => {
      if (chrome.runtime.lastError) return;
      const online = Boolean(resp && resp.connected);
      if (connDot) connDot.classList.toggle("off", !online);
      if (connText) connText.textContent = online ? `Connected · v${resp.version || "12.0.1"}` : "Desktop Offline";
      if (launchBtn) launchBtn.style.display = online ? "none" : "inline-block";

      const jobs = (resp && Array.isArray(resp.jobs)) ? resp.jobs : [];
      const active = jobs.filter((j) => ["Downloading", "Probing", "Extracting", "Muxing"].includes(j.status));
      const totalBps = active.reduce((a, b) => a + (b.speed_bps || 0), 0);
      if (mqAgg) mqAgg.textContent = `${(totalBps / 1048576).toFixed(2)} MB/s`;
      if (mqRows) {
        mqRows.textContent = "";
        if (!active.length) {
          mqRows.innerHTML = `<div class="mono" style="font-size:10.5px;color:#A9BDC8;">${online ? "Idle — ready to intercept downloads" : "Desktop engine not running — click Launch App"}</div>`;
        } else {
          for (const j of active.slice(0, 3)) {
            const pct = j.total_bytes > 0 ? Math.min(100, Math.round((j.downloaded_bytes / j.total_bytes) * 100)) : 20;
            const row = document.createElement("div");
            row.className = "mq-row";
            row.innerHTML = `<div class="mq-row-top"><span class="mq-name"></span><span class="mono" style="color:#78CDD0;">${(j.speed_bps / 1048576).toFixed(1)} MB/s</span></div><div class="mq-bar"><div class="mq-bar-fill" style="width:${pct}%;"></div></div>`;
            row.querySelector(".mq-name").textContent = j.filename || j.url;
            mqRows.appendChild(row);
          }
        }
      }
    });
  }

  refreshLiveMiniQueue();
  setInterval(refreshLiveMiniQueue, 1500);
})();
