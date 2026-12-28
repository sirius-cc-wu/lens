// Generated from web/src/viewer/app.ts by npm run web:build — do not edit directly.
"use strict";
(() => {
  // web/src/viewer/app.ts
  var media = window.LensViewerMedia;
  if (media) {
    media.bindPlantUmlDiagrams(document);
    media.renderMath(document);
    media.renderMermaid(document, { idPrefix: "mermaid-svg" });
  }
  function startRevisionPoller(endpoint, sessionToken, initialRevision, useInFlightGuard) {
    let reloading = false;
    let inFlight = false;
    window.setInterval(async () => {
      if (useInFlightGuard) {
        if (reloading || inFlight) return;
        inFlight = true;
      }
      try {
        const tokenParam = sessionToken ? `?token=${encodeURIComponent(sessionToken)}` : "";
        const response = await fetch(`${endpoint}${tokenParam}`, { cache: "no-store" });
        if (!response.ok) return;
        const currentRevision = await response.text();
        if (currentRevision !== initialRevision && !reloading) {
          reloading = true;
          window.location.reload();
        }
      } catch {
        return;
      } finally {
        if (useInFlightGuard) {
          inFlight = false;
        }
      }
    }, 500);
  }
  var documentView = document.querySelector("[data-document-id][data-document-revision]");
  if (documentView) {
    const documentId = documentView.dataset.documentId ?? "";
    startRevisionPoller(
      `/revisions/${encodeURIComponent(documentId)}`,
      documentView.dataset.sessionToken,
      documentView.dataset.documentRevision,
      false
    );
  }
  var sourceView = document.querySelector("[data-source-path][data-source-revision]");
  if (sourceView) {
    const sourcePath = sourceView.dataset.sourcePath ?? "";
    startRevisionPoller(
      `/source-revisions/${encodeURIComponent(sourcePath)}`,
      sourceView.dataset.sessionToken,
      sourceView.dataset.sourceRevision,
      true
    );
  }
  function highlightSourceRange() {
    for (const row of document.querySelectorAll(".source-table tr.source-line-targeted")) {
      row.classList.remove("source-line-targeted");
    }
    const match = window.location.hash.match(/^#L(\d+)-L(\d+)$/);
    if (!match) return;
    const rows = document.querySelectorAll(".source-table tbody tr");
    if (rows.length === 0) return;
    const start = Number.parseInt(match[1], 10);
    const end = Math.min(Number.parseInt(match[2], 10), rows.length);
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 1 || start > end) {
      return;
    }
    for (let line = start; line <= end; line += 1) {
      const row = document.getElementById(`L${line}`);
      if (row) {
        row.classList.add("source-line-targeted");
      }
    }
    const firstRow = document.getElementById(`L${start}`);
    if (firstRow) {
      firstRow.scrollIntoView({ block: "center" });
    }
  }
  highlightSourceRange();
  window.addEventListener("hashchange", highlightSourceRange);
  document.addEventListener("click", (event) => {
    const link = event.target instanceof Element ? event.target.closest("a[href]") : null;
    if (!link) return;
    const href = link.getAttribute("href");
    if (!href || href.startsWith("#") || href.startsWith("javascript:") || href.startsWith("mailto:") || href.startsWith("blob:")) {
      return;
    }
    const activeView = document.querySelector("[data-session-token]");
    const token = activeView ? activeView.dataset.sessionToken : null;
    if (!token) return;
    try {
      const url = new URL(link.href, window.location.href);
      if (url.origin === window.location.origin && !url.searchParams.has("token")) {
        url.searchParams.set("token", token);
        link.href = url.toString();
      }
    } catch {
      return;
    }
  });
})();
