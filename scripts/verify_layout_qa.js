/**
 * HyperPull v12.1.0 — Programmatic Geometric Anti-Clipping & WCAG Contrast QA Suite
 * Usage:
 *   1. Loaded automatically by installer/installer-preview.html (Ctrl+Shift+D stress harness)
 *   2. Paste into DevTools on HyperPull Dashboard (127.0.0.1:49217) or run inside Playwright/CI:
 *      const report = window.runHyperPullLayoutAudit(document.body);
 */
(function (root) {
  function parseRgb(str) {
    const m = /rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i.exec(str || "");
    return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
  }

  function relLum(rgb) {
    const lin = rgb.map((v) => {
      const c = v / 255;
      return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
  }

  function contrastRatio(rgbA, rgbB) {
    const l1 = Math.max(relLum(rgbA), relLum(rgbB));
    const l2 = Math.min(relLum(rgbA), relLum(rgbB));
    return (l1 + 0.05) / (l2 + 0.05);
  }

  function resolveOpaqueBg(el) {
    let cur = el;
    while (cur && cur.nodeType === 1) {
      const bg = getComputedStyle(cur).backgroundColor;
      if (bg && bg !== "rgba(0, 0, 0, 0)" && bg !== "transparent") {
        const parsed = parseRgb(bg);
        if (parsed) return parsed;
      }
      cur = cur.parentElement;
    }
    return [5, 18, 48]; // Sanzo Wada Deep Indigo fallback
  }

  function runHyperPullLayoutAudit(container) {
    const scope = container || document.body;
    const issues = [];
    const selector = "h1, h2, h3, button, label, .hdr-sub, .sec-cap, .path-box, .prog-meta, .dep-card";
    const nodes = Array.from(scope.querySelectorAll(selector)).filter((el) => {
      const r = el.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== "hidden";
    });

    // 1. Horizontal & Vertical Overflow + Ascender/Descender Clearance
    for (const el of nodes) {
      const cs = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      const fs = parseFloat(cs.fontSize) || 12;
      const allowEllipsis = el.classList.contains("path-box");

      if (!allowEllipsis && el.scrollWidth > el.clientWidth + 2) {
        issues.push(`Horizontal overflow (${el.scrollWidth}px > ${el.clientWidth}px): "${el.textContent.trim().slice(0, 32)}"`);
      }
      if (el.scrollHeight > el.clientHeight + 2 && cs.overflowY !== "auto" && cs.overflowY !== "scroll") {
        issues.push(`Vertical overflow (${el.scrollHeight}px > ${el.clientHeight}px): "${el.textContent.trim().slice(0, 32)}"`);
      }
      if (r.height < fs * 1.32) {
        issues.push(`Ascender/descender risk (${r.height.toFixed(1)}px < ${(fs * 1.32).toFixed(1)}px): "${el.textContent.trim().slice(0, 32)}"`);
      }
    }

    // 2. Sibling Button Collision Check (rectA.right > rectB.left on same row)
    const buttons = Array.from(scope.querySelectorAll("button")).filter((b) => {
      const r = b.getBoundingClientRect();
      return r.width > 0 && r.height > 0 && getComputedStyle(b).visibility !== "hidden";
    });
    for (let i = 0; i < buttons.length; i++) {
      const a = buttons[i].getBoundingClientRect();
      for (let j = i + 1; j < buttons.length; j++) {
        const b = buttons[j].getBoundingClientRect();
        const sameRow = Math.abs(a.top - b.top) < Math.min(a.height, b.height) * 0.5;
        const overlapX = a.left < b.right - 1 && b.left < a.right - 1;
        if (sameRow && overlapX) {
          issues.push(`Button collision: "${buttons[i].textContent.trim()}" vs "${buttons[j].textContent.trim()}"`);
        }
      }
    }

    // 3. WCAG 2.1 Contrast Audit across Visible Text & Buttons
    let minContrast = 99;
    for (const el of nodes) {
      const cs = getComputedStyle(el);
      const fg = parseRgb(cs.color);
      const bg = resolveOpaqueBg(el);
      if (!fg || !bg) continue;
      const ratio = contrastRatio(fg, bg);
      if (ratio < minContrast) minContrast = ratio;
      const fs = parseFloat(cs.fontSize) || 12;
      const isBold = parseInt(cs.fontWeight, 10) >= 600;
      const threshold = (fs >= 18 || (isBold && fs >= 13.5)) ? 3.0 : 4.5;
      if (ratio < threshold) {
        issues.push(`Low contrast (${ratio.toFixed(2)}:1 < ${threshold}:1): "${el.textContent.trim().slice(0, 28)}"`);
      }
    }

    const rect = scope.getBoundingClientRect();
    const pass = issues.length === 0;
    return {
      pass,
      checkedNodes: nodes.length,
      minContrast: Number(minContrast.toFixed(2)),
      viewport: `${Math.round(rect.width)}x${Math.round(rect.height)}px`,
      issues,
      summary: pass
        ? `[QA PASS] ${nodes.length} nodes · 0 clips · 0 collisions · min contrast ${minContrast.toFixed(2)}:1 (${Math.round(rect.width)}x${Math.round(rect.height)}px)`
        : `[QA FAIL] ${issues.length} issue(s): ${issues[0]}`
    };
  }

  root.runHyperPullLayoutAudit = runHyperPullLayoutAudit;
})(typeof window !== "undefined" ? window : globalThis);
