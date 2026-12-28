// Generated from web/src/review/review.ts by npm run web:build — do not edit directly.
"use strict";
(() => {
  // web/src/review/core/review-api.ts
  function createReviewApi(token, encodeReviewPath) {
    function authHeaders(extra) {
      const headers = Object.assign({}, extra || {});
      if (token) headers["X-Lens-Token"] = token;
      return headers;
    }
    function viewJsonUrl(path, snapshotId) {
      return `/review/view/${encodeReviewPath(path)}?snapshot_id=${encodeURIComponent(snapshotId)}&format=json&token=${encodeURIComponent(token)}`;
    }
    function fetchFiles(snapshotId) {
      const params = new URLSearchParams();
      if (snapshotId) params.set("snapshot_id", snapshotId);
      params.set("token", token);
      return fetch(`/review/files?${params.toString()}`, {
        cache: "no-store",
        headers: authHeaders()
      });
    }
    function fetchView(path, snapshotId) {
      return fetch(viewJsonUrl(path, snapshotId), {
        cache: "no-store",
        headers: authHeaders()
      });
    }
    function fetchViewUrl(url, signal) {
      const fetchUrl = new URL(url.toString());
      fetchUrl.searchParams.set("format", "json");
      if (token && !fetchUrl.searchParams.has("token")) fetchUrl.searchParams.set("token", token);
      return fetch(fetchUrl.toString(), {
        cache: "no-store",
        signal,
        headers: authHeaders()
      });
    }
    function postMarkReviewed(path, scope, snapshotId, reviewed) {
      return fetch("/review/sections/reviewed", {
        method: "POST",
        cache: "no-store",
        headers: authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({
          path,
          scope,
          snapshot_id: Number.parseInt(snapshotId, 10),
          reviewed: Boolean(reviewed)
        })
      });
    }
    function postReloadContext() {
      return fetch("/review/context/reload", {
        method: "POST",
        cache: "no-store",
        headers: authHeaders({ "Content-Type": "application/json" }),
        body: "{}"
      });
    }
    return {
      authHeaders,
      fetchFiles,
      fetchView,
      fetchViewUrl,
      postMarkReviewed,
      postReloadContext
    };
  }

  // web/src/review/core/view-state.ts
  function buildPendingUpdate(data, previous, currentHeadSha) {
    const existingSame = Boolean(
      previous && String(previous.snapshot_id) === String(data.snapshot_id)
    );
    return {
      snapshot_id: data.snapshot_id,
      head_sha: data.head_sha,
      short_head: data.short_head,
      head_changed: Boolean(data.head_sha && data.head_sha !== currentHeadSha),
      changed_file_count: (data.specs_and_docs ? data.specs_and_docs.length : 0) + (data.code_and_tests ? data.code_and_tests.length : 0),
      updated_section_count: existingSame && previous ? previous.updated_section_count : 0
    };
  }
  function createViewState(shell) {
    const state = {
      snapshotId: shell.dataset.snapshotId || "1",
      headSha: shell.dataset.headSha || "",
      base: shell.dataset.base || "",
      branch: shell.dataset.branch || "",
      branchFrozen: shell.dataset.branchFrozen === "true",
      pendingBranch: shell.dataset.pendingBranch || "",
      activePath: shell.dataset.activePath || "",
      activeKind: shell.dataset.activeKind || "",
      activeStatus: shell.dataset.activeStatus || "",
      pendingUpdate: null
    };
    function writeDataset(key, value) {
      if (value) {
        shell.dataset[key] = value;
      } else {
        delete shell.dataset[key];
      }
    }
    function commitSnapshot(snapshotId, headSha) {
      state.snapshotId = String(snapshotId);
      state.headSha = headSha || state.headSha;
      shell.dataset.snapshotId = state.snapshotId;
      shell.dataset.headSha = state.headSha;
    }
    return {
      get snapshotId() {
        return state.snapshotId;
      },
      get headSha() {
        return state.headSha;
      },
      get base() {
        return state.base;
      },
      get branch() {
        return state.branch;
      },
      get branchFrozen() {
        return state.branchFrozen;
      },
      get pendingBranch() {
        return state.pendingBranch;
      },
      get activePath() {
        return state.activePath;
      },
      get activeKind() {
        return state.activeKind;
      },
      get activeStatus() {
        return state.activeStatus;
      },
      get pendingUpdate() {
        return state.pendingUpdate;
      },
      commitSnapshot,
      acceptSnapshot(snapshotId, headSha) {
        commitSnapshot(snapshotId, headSha);
        state.pendingUpdate = null;
      },
      setPendingUpdate(next) {
        state.pendingUpdate = next;
      },
      setHeadSha(headSha) {
        state.headSha = headSha || state.headSha;
        shell.dataset.headSha = state.headSha;
      },
      setContext(branch, base) {
        state.branch = branch;
        state.base = base;
        shell.dataset.branch = branch;
        shell.dataset.base = base;
      },
      setBranch(branch) {
        state.branch = branch;
        shell.dataset.branch = branch;
      },
      setBase(base) {
        state.base = base;
        shell.dataset.base = base;
      },
      setBranchFrozen(frozen, nextPendingBranch) {
        state.branchFrozen = Boolean(frozen);
        state.pendingBranch = state.branchFrozen ? nextPendingBranch || "" : "";
        shell.dataset.branchFrozen = state.branchFrozen ? "true" : "false";
        writeDataset("pendingBranch", state.pendingBranch);
      },
      setActiveKind(kind) {
        state.activeKind = kind || "";
        shell.dataset.activeKind = state.activeKind;
      },
      setActiveStatus(status) {
        state.activeStatus = status || "";
        writeDataset("activeStatus", state.activeStatus);
      },
      setActiveFile(path, kind, status) {
        state.activePath = path || "";
        state.activeKind = kind || "";
        state.activeStatus = status || "";
        shell.dataset.activePath = state.activePath;
        shell.dataset.activeKind = state.activeKind;
        writeDataset("activeStatus", state.activeStatus);
        delete shell.dataset.activeRevision;
      },
      clearActiveFile() {
        state.activePath = "";
        state.activeKind = "";
        state.activeStatus = "";
        delete shell.dataset.activePath;
        delete shell.dataset.activeKind;
        delete shell.dataset.activeStatus;
        delete shell.dataset.activeRevision;
      },
      isActiveMarkdown(path, snapshotId) {
        return state.activePath === path && state.activeKind === "markdown" && state.snapshotId === String(snapshotId);
      },
      hasActiveMarkdown() {
        return Boolean(state.activePath) && state.activeKind === "markdown";
      }
    };
  }

  // web/src/review/core/review-navigation.ts
  function createReviewNavigation(deps) {
    const {
      token,
      viewState,
      api,
      sidebarList,
      docRoot,
      headerEl,
      branchEl,
      baseEl,
      headEl,
      media: media2,
      preservation: preservation2,
      ui: ui2,
      commentsUI,
      diffUI,
      lightboxUI,
      unreviewed,
      syncBranchFreezeState,
      applySectionStatuses,
      markReviewed,
      showTransientError,
      renderBanners,
      refreshCommentsSafe,
      syncDrawerToggleState,
      syncStickyOffset,
      setHeaderHidden,
      beginProgrammaticScroll,
      resetLastScrollY
    } = deps;
    let navigationId = 0;
    let activeNavigationController = null;
    function cancelActiveNavigation() {
      if (activeNavigationController) {
        activeNavigationController.abort();
        activeNavigationController = null;
      }
      navigationId += 1;
    }
    function enhanceDocument(root, hash, preserveScroll, baseComparison) {
      ui2.decorateSections(root, {
        frozen: viewState.branchFrozen,
        parseSectionKey: preservation2.parseSectionKey,
        onToggle: (sectionEl, key) => {
          if (viewState.branchFrozen) return;
          const currentStatus = sectionEl.dataset.sectionState || "unreviewed";
          markReviewed(
            { kind: "section", heading_path: key.heading_path, occurrence: key.occurrence },
            currentStatus !== "reviewed"
          );
        }
      });
      if (diffUI) {
        diffUI.enhanceDocument(root, baseComparison, {
          kind: viewState.activeKind,
          status: viewState.activeStatus
        });
      }
      if (media2) media2.bindPlantUmlDiagrams(root);
      ui2.bindPlantUmlToggles(root, (mode) => {
        if (diffUI) diffUI.syncPlantUmlTab(mode);
        syncStickyOffset();
      });
      if (commentsUI) commentsUI.enhanceDocument(root);
      if (media2) {
        media2.renderMath(root);
        media2.renderMermaid(root, { idPrefix: "review-mermaid-svg" });
      }
      if (lightboxUI) lightboxUI.enhanceDocument(root);
      unreviewed.syncControls();
      syncStickyOffset();
      if (!preserveScroll) {
        const targetHash = hash === void 0 ? window.location.hash : hash;
        if (diffUI && targetHash) diffUI.revealFragmentTarget(root, targetHash);
        if (targetHash) unreviewed.revealFragmentIfReviewedHidden(root, targetHash);
        if (targetHash) {
          beginProgrammaticScroll();
        } else {
          setHeaderHidden(false);
          resetLastScrollY();
        }
        ui2.scrollToFragment(root, targetHash, true);
      }
    }
    function bindHeaderActions(sectionsOverride) {
      const btn = document.querySelector("[data-mark-file-reviewed]");
      if (btn) {
        const fileSections = Array.isArray(sectionsOverride) ? sectionsOverride : ui2.sectionStatusesFromDom(docRoot);
        ui2.applyButtonState(btn, ui2.computeFileButtonState(fileSections, viewState.branchFrozen));
        if (!btn.dataset.bound) {
          btn.dataset.bound = "1";
          btn.addEventListener("click", () => {
            const current = ui2.computeFileButtonState(
              ui2.sectionStatusesFromDom(docRoot),
              viewState.branchFrozen
            );
            if (!current.disabled) markReviewed({ kind: "file" }, !current.allReviewed);
          });
        }
      }
      const metaWrap = document.getElementById("review-file-meta-wrap");
      if (commentsUI && metaWrap && viewState.activePath) {
        commentsUI.decorateHeader(metaWrap, {
          path: viewState.activePath,
          kind: viewState.activeKind
        });
      }
    }
    function renderEmptyState() {
      cancelActiveNavigation();
      unreviewed.reset();
      viewState.clearActiveFile();
      if (diffUI) diffUI.clearComparison();
      document.title = `Lens Review: ${viewState.base}`;
      if (headerEl) headerEl.replaceChildren(...ui2.buildEmptyHeaderNodes());
      syncDrawerToggleState();
      syncStickyOffset();
      if (docRoot) {
        docRoot.classList.remove("is-unreviewed-only");
        if (lightboxUI) lightboxUI.close();
        if (media2) media2.revokeMermaidBlobUrls(docRoot);
        docRoot.replaceChildren(ui2.buildEmptyDocument(viewState.base));
      }
      ui2.setActiveSidebarPath(sidebarList, "");
      setHeaderHidden(false);
      resetLastScrollY();
      window.scrollTo(0, 0);
    }
    function resetContextToSnapshot(data, clearActiveView) {
      viewState.setContext(data.branch, data.base);
      viewState.acceptSnapshot(data.snapshot_id, data.head_sha);
      if (!clearActiveView) return;
      if (commentsUI) commentsUI.resetDraftContext();
      renderEmptyState();
      window.history.replaceState({}, "", `/?token=${encodeURIComponent(token)}`);
    }
    function updateHeader(data) {
      if (!headerEl) return;
      headerEl.replaceChildren(...ui2.buildFileHeaderNodes(data));
      syncDrawerToggleState();
      bindHeaderActions(data.sections);
      syncStickyOffset();
    }
    function applySidebarData(data) {
      if (!sidebarList) return;
      const wasFrozen = viewState.branchFrozen;
      const branchChanged = Boolean(data.branch && data.branch !== viewState.branch);
      if (branchChanged) resetContextToSnapshot(data, true);
      if (data.branch_frozen === true) {
        syncBranchFreezeState(true, data.pending_branch);
        viewState.setBranch(data.branch);
        renderBanners();
      } else {
        syncBranchFreezeState(false, "");
        viewState.setBranch(data.branch);
        if (branchChanged || wasFrozen) renderBanners();
      }
      viewState.setBase(data.base);
      if (String(data.snapshot_id) === viewState.snapshotId) {
        viewState.setHeadSha(data.head_sha);
      }
      if (branchEl) branchEl.textContent = data.branch;
      if (baseEl) baseEl.textContent = data.base;
      if (headEl) headEl.textContent = data.short_head;
      ui2.renderSidebarList(sidebarList, data, viewState.activePath, viewState.snapshotId, token);
    }
    async function applyLatestUpdate() {
      const filesRes = await api.fetchFiles(null);
      if (!filesRes.ok) {
        showTransientError("Could not fetch latest snapshot metadata.");
        return;
      }
      const filesData = await filesRes.json();
      const latestId = String(filesData.snapshot_id);
      const activePath = viewState.activePath;
      if (!activePath) {
        viewState.acceptSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        return;
      }
      const saved = preservation2.captureState(docRoot);
      const viewRes = await api.fetchView(activePath, latestId);
      if (viewRes.status === 404) {
        viewState.acceptSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        renderEmptyState();
        window.history.replaceState({}, "", `/?token=${encodeURIComponent(token)}`);
        return;
      }
      if (!viewRes.ok) {
        showTransientError("Could not reload the active file for the latest snapshot.");
        return;
      }
      const viewData = await viewRes.json();
      viewState.acceptSnapshot(viewData.snapshot_id, filesData.head_sha || viewData.head_sha);
      viewState.setActiveKind(viewData.kind);
      viewState.setActiveStatus(viewData.status || "");
      renderBanners();
      updateHeader(viewData);
      if (docRoot) {
        if (lightboxUI) lightboxUI.close();
        if (media2) media2.revokeMermaidBlobUrls(docRoot);
        docRoot.innerHTML = viewData.html;
        enhanceDocument(
          docRoot,
          window.location.hash,
          viewData.kind !== "deleted",
          viewData.base_comparison || null
        );
      }
      await refreshCommentsSafe();
      if (viewData.kind === "deleted") {
        setHeaderHidden(false);
        resetLastScrollY();
        window.scrollTo(0, 0);
      } else {
        beginProgrammaticScroll();
        preservation2.restoreState(docRoot, saved, (targetRoot, hash) => {
          if (diffUI) diffUI.revealFragmentTarget(targetRoot, hash);
          return ui2.highlightSourceTarget(targetRoot, hash);
        });
      }
      applySidebarData(filesData);
      const nextUrl = new URL(window.location.href);
      nextUrl.searchParams.set("snapshot_id", viewState.snapshotId);
      if (token && !nextUrl.searchParams.has("token")) nextUrl.searchParams.set("token", token);
      window.history.replaceState({ reviewPath: activePath }, "", nextUrl.toString());
    }
    async function refreshSectionStatusesInPlace() {
      if (!viewState.hasActiveMarkdown() || !docRoot) return;
      const requestedPath = viewState.activePath;
      const requestedSnapshotId = viewState.snapshotId;
      const response = await api.fetchView(requestedPath, requestedSnapshotId);
      if (!response.ok) return;
      const data = await response.json();
      if (data.sections && viewState.isActiveMarkdown(requestedPath, requestedSnapshotId)) {
        applySectionStatuses(data.sections);
      }
    }
    async function loadSidebar() {
      if (!sidebarList) return null;
      if (viewState.branchFrozen) {
        await reconcileFromHead();
        return null;
      }
      const response = await api.fetchFiles(viewState.snapshotId);
      if (response.status === 409) {
        await reconcileFromHead();
        return null;
      }
      if (!response.ok) return null;
      const data = await response.json();
      applySidebarData(data);
      return data;
    }
    async function finishReconcile(data, refreshSections) {
      if (data) applySidebarData(data);
      if (refreshSections) refreshSectionStatusesInPlace().catch(() => {
      });
      await refreshCommentsSafe();
    }
    async function reconcileFromHead() {
      try {
        const response = await api.fetchFiles(null);
        if (!response.ok) return;
        const data = await response.json();
        const wasFrozen = viewState.branchFrozen;
        if (data.branch && data.branch !== viewState.branch) {
          await finishReconcile(data, false);
          return;
        }
        if (wasFrozen && !data.branch_frozen && String(data.snapshot_id) !== viewState.snapshotId) {
          resetContextToSnapshot(data, true);
          await finishReconcile(data, false);
          return;
        }
        if (String(data.snapshot_id) === viewState.snapshotId) {
          await finishReconcile(data, true);
          return;
        }
        viewState.setPendingUpdate(
          buildPendingUpdate(data, viewState.pendingUpdate, viewState.headSha)
        );
        if (Boolean(data.branch_frozen) !== wasFrozen) {
          syncBranchFreezeState(data.branch_frozen === true, data.pending_branch);
        }
        renderBanners();
        const pinnedRes = await api.fetchFiles(viewState.snapshotId);
        if (pinnedRes.ok) {
          await finishReconcile(await pinnedRes.json(), true);
          return;
        }
        if (pinnedRes.status === 409) {
          resetContextToSnapshot(data, Boolean(viewState.activePath));
          renderBanners();
          await finishReconcile(data, false);
          return;
        }
        await finishReconcile(null, true);
      } catch {
        return;
      }
    }
    async function navigateToUrl(targetUrl, pushState) {
      if (!docRoot) return;
      cancelActiveNavigation();
      const requestId = navigationId;
      const controller = new AbortController();
      activeNavigationController = controller;
      try {
        const response = await api.fetchViewUrl(targetUrl, controller.signal);
        if (requestId !== navigationId) return;
        if (!response.ok) {
          window.location.assign(targetUrl.toString());
          return;
        }
        const data = await response.json();
        if (requestId !== navigationId) return;
        viewState.commitSnapshot(data.snapshot_id, data.head_sha);
        if (data.path !== viewState.activePath) {
          unreviewed.reset();
        }
        if (diffUI && data.path !== viewState.activePath) diffUI.clearComparison();
        viewState.setActiveFile(data.path, data.kind, data.status || "");
        document.title = `Lens Review: ${data.path}`;
        updateHeader(data);
        ui2.setActiveSidebarPath(sidebarList, data.path);
        if (lightboxUI) lightboxUI.close();
        if (media2) media2.revokeMermaidBlobUrls(docRoot);
        docRoot.innerHTML = data.html;
        if (pushState) window.history.pushState({ reviewPath: data.path }, "", targetUrl.toString());
        enhanceDocument(docRoot, targetUrl.hash, false, data.base_comparison || null);
      } catch (error) {
        if (error instanceof DOMException && error.name === "AbortError") return;
        if (error instanceof Error && error.name === "AbortError") return;
        if (requestId !== navigationId) return;
        throw error;
      } finally {
        if (activeNavigationController === controller) activeNavigationController = null;
      }
    }
    return {
      enhanceDocument,
      bindHeaderActions,
      resetContextToSnapshot,
      applyLatestUpdate,
      refreshSectionStatusesInPlace,
      renderEmptyState,
      applySidebarData,
      loadSidebar,
      reconcileFromHead,
      navigateToUrl
    };
  }

  // web/src/review/review.ts
  var media = window.LensViewerMedia;
  var preservation = window.LensReviewPreservation;
  var sse = window.LensReviewSse;
  var ui = window.LensReviewUi;
  function init() {
    const shell = document.querySelector(".review-shell");
    if (!shell || !preservation || !ui) return;
    const activePreservation = preservation;
    const activeUi = ui;
    const token = shell.dataset.sessionToken || "";
    const viewState = createViewState(shell);
    const api = createReviewApi(token, activeUi.encodeReviewPath);
    const sidebarEl = document.getElementById("review-sidebar") || shell.querySelector(".review-sidebar");
    const sidebarHeader = shell.querySelector(".review-sidebar-header");
    const sidebarList = document.getElementById("review-sidebar-list");
    const backdropEl = document.getElementById("review-drawer-backdrop");
    const closeDrawerBtn = shell.querySelector("[data-mobile-drawer-close]");
    const stickyTopEl = document.getElementById("review-sticky-top");
    const docRoot = document.getElementById("review-document");
    const headerEl = document.getElementById("review-file-header");
    const bannersEl = document.getElementById("review-banners");
    const branchEl = document.getElementById("review-branch");
    const baseEl = document.getElementById("review-base");
    const headEl = document.getElementById("review-head");
    const mobileQuery = typeof window.matchMedia === "function" ? window.matchMedia("(max-width: 768px)") : null;
    let reloadInFlight = false;
    let drawerOpen = false;
    let headerHidden = false;
    let lastScrollY = Math.max(0, window.scrollY);
    let programmaticScrollUntil = 0;
    const commentsUI = window.LensReviewComments || null;
    const diffUI = window.LensReviewDiff || null;
    const lightboxUI = window.LensReviewLightbox || null;
    function isNarrowViewport() {
      return mobileQuery ? mobileQuery.matches : window.innerWidth <= 768;
    }
    function hasVisibleBanners() {
      return Boolean(bannersEl && bannersEl.children.length > 0);
    }
    function isEditableElement(el) {
      return Boolean(
        el instanceof Element && typeof el.matches === "function" && el.matches('input, textarea, select, [contenteditable="true"]')
      );
    }
    function isStickyHeaderFocused(el) {
      return Boolean(el instanceof Node && stickyTopEl && stickyTopEl.contains(el));
    }
    function shouldKeepHeaderVisible() {
      const active = document.activeElement;
      return !isNarrowViewport() || drawerOpen || hasVisibleBanners() || window.scrollY <= 48 || isEditableElement(active);
    }
    function setHeaderHidden(hidden) {
      const nextHidden = Boolean(hidden) && !shouldKeepHeaderVisible();
      if (nextHidden === headerHidden) return;
      headerHidden = nextHidden;
      if (stickyTopEl) {
        stickyTopEl.classList.toggle("is-header-hidden", headerHidden);
      }
      if (nextHidden && isStickyHeaderFocused(document.activeElement)) {
        if (document.activeElement instanceof HTMLElement && typeof document.activeElement.blur === "function") {
          document.activeElement.blur();
        }
      }
    }
    function beginProgrammaticScroll(durationMs) {
      const windowMs = typeof durationMs === "number" && durationMs > 0 ? durationMs : 450;
      programmaticScrollUntil = Date.now() + windowMs;
      setHeaderHidden(false);
    }
    function syncStickyOffset() {
      if (!stickyTopEl) return;
      const height = stickyTopEl.getBoundingClientRect().height;
      const offset = height > 0 ? Math.ceil(height + 12) : 96;
      document.documentElement.style.setProperty("--review-sticky-offset", `${offset}px`);
    }
    function syncDrawerToggleState() {
      for (const toggle of document.querySelectorAll("[data-mobile-drawer-toggle]")) {
        toggle.setAttribute("aria-expanded", drawerOpen ? "true" : "false");
      }
    }
    function setDrawerOpen(open, restoreFocus) {
      const nextOpen = Boolean(open) && isNarrowViewport();
      drawerOpen = nextOpen;
      if (sidebarEl) sidebarEl.classList.toggle("is-open", drawerOpen);
      if (backdropEl) backdropEl.hidden = !drawerOpen;
      syncDrawerToggleState();
      if (drawerOpen) {
        setHeaderHidden(false);
        const target = closeDrawerBtn || (sidebarList ? sidebarList.querySelector(".review-file-link.is-active") : null);
        if (target && typeof target.focus === "function") {
          target.focus({ preventScroll: true });
        }
      } else if (restoreFocus) {
        const toggle = headerEl ? headerEl.querySelector("[data-mobile-drawer-toggle]") : null;
        if (toggle && typeof toggle.focus === "function") {
          toggle.focus({ preventScroll: true });
        }
      }
    }
    function handleViewportChange() {
      lastScrollY = Math.max(0, window.scrollY);
      if (!isNarrowViewport()) {
        if (drawerOpen) setDrawerOpen(false, false);
        setHeaderHidden(false);
      }
      syncStickyOffset();
    }
    async function refreshCommentsSafe() {
      if (!commentsUI) return;
      try {
        await commentsUI.refreshComments();
      } catch {
        return;
      }
    }
    const unreviewed = activeUi.createUnreviewedController({
      docRoot,
      hasActiveMarkdown: () => viewState.hasActiveMarkdown(),
      readStickyOffset: () => activePreservation.readStickyOffset(96),
      beginProgrammaticScroll,
      syncStickyOffset,
      clearChangedOnly: diffUI && typeof diffUI.setChangedOnly === "function" ? () => diffUI.setChangedOnly(false) : null
    });
    function syncControlStates(sectionsOverride) {
      activeUi.syncReviewedButtons(docRoot, sectionsOverride, viewState.branchFrozen);
      unreviewed.syncControls();
      if (commentsUI) commentsUI.syncControlStates(viewState.branchFrozen);
    }
    function syncBranchFreezeState(frozen, nextPendingBranch) {
      viewState.setBranchFrozen(frozen, nextPendingBranch);
      syncControlStates();
    }
    function applySectionStatuses(sections) {
      if (activeUi.applySectionStatuses(docRoot, sections, viewState.branchFrozen)) {
        syncControlStates(sections);
      }
    }
    function showTransientError(message) {
      if (!bannersEl) return;
      const existing = bannersEl.querySelector('[data-banner-kind="error"]');
      if (existing) existing.remove();
      bannersEl.appendChild(
        activeUi.buildErrorBanner(message, (banner) => {
          banner.remove();
          syncStickyOffset();
        })
      );
      setHeaderHidden(false);
      syncStickyOffset();
    }
    async function markReviewed(scope, reviewed) {
      const path = viewState.activePath;
      if (!path || viewState.branchFrozen) return;
      const requestedSnapshotId = viewState.snapshotId;
      const response = await api.postMarkReviewed(path, scope, requestedSnapshotId, reviewed);
      if (!response.ok) {
        showTransientError(
          await activePreservation.readErrorMessage(response, "Could not update reviewed state.")
        );
        return;
      }
      const data = await response.json();
      if (viewState.isActiveMarkdown(path, requestedSnapshotId)) {
        applySectionStatuses(data.sections);
      }
      navigation.loadSidebar().catch(() => {
      });
    }
    function renderBanners(branchError) {
      if (!bannersEl) return;
      bannersEl.replaceChildren();
      if (viewState.branchFrozen && viewState.pendingBranch) {
        bannersEl.appendChild(
          activeUi.buildBranchBanner({
            activeBranch: viewState.branch,
            pendingBranch: viewState.pendingBranch,
            branchError,
            onSwitch: () => {
              reloadContext().catch(() => renderBanners("Could not switch review context."));
            }
          })
        );
      }
      if (viewState.pendingUpdate) {
        bannersEl.appendChild(
          activeUi.buildUpdateBanner(viewState.pendingUpdate, () => {
            navigation.applyLatestUpdate().catch(() => showTransientError("Could not apply latest update."));
          })
        );
      }
      if (hasVisibleBanners()) {
        setHeaderHidden(false);
      }
      syncStickyOffset();
    }
    const navigation = createReviewNavigation({
      token,
      viewState,
      api,
      sidebarList,
      docRoot,
      headerEl,
      branchEl,
      baseEl,
      headEl,
      media,
      preservation: activePreservation,
      ui: activeUi,
      commentsUI,
      diffUI,
      lightboxUI,
      unreviewed,
      syncBranchFreezeState,
      applySectionStatuses,
      markReviewed,
      showTransientError,
      renderBanners,
      refreshCommentsSafe,
      syncDrawerToggleState,
      syncStickyOffset,
      setHeaderHidden,
      beginProgrammaticScroll,
      resetLastScrollY: () => {
        lastScrollY = 0;
      }
    });
    async function reloadContext() {
      if (reloadInFlight) return;
      reloadInFlight = true;
      try {
        const response = await api.postReloadContext();
        if (!response.ok) {
          renderBanners(
            await activePreservation.readErrorMessage(
              response,
              "Base branch is incompatible with the new branch."
            )
          );
          return;
        }
        const filesData = await response.json();
        syncBranchFreezeState(false, "");
        navigation.resetContextToSnapshot(filesData, true);
        renderBanners();
        navigation.applySidebarData(filesData);
        refreshCommentsSafe();
      } finally {
        reloadInFlight = false;
      }
    }
    async function handleStateSynced() {
      if (reloadInFlight) return;
      const data = await navigation.loadSidebar();
      if (reloadInFlight || !data) return;
      navigation.refreshSectionStatusesInPlace().catch(() => {
      });
      refreshCommentsSafe();
    }
    function handleSseEvent(...args) {
      const [type, data] = args;
      if (type === "worktree_updated") {
        if (Number(data.snapshot_id) <= Number(viewState.snapshotId)) return;
        viewState.setPendingUpdate({
          ...data,
          head_changed: Boolean(data.head_sha && data.head_sha !== viewState.headSha)
        });
        renderBanners();
      } else if (type === "branch_changed") {
        viewState.setBranch(data.old_branch || viewState.branch);
        syncBranchFreezeState(true, data.new_branch || viewState.pendingBranch);
        renderBanners();
      } else if (type === "state_synced") {
        handleStateSynced().catch(() => {
        });
      } else if (type === "resync") {
        navigation.reconcileFromHead();
      }
    }
    if (headerEl) {
      headerEl.addEventListener("click", (event) => {
        const target = event.target instanceof Element ? event.target : null;
        if (target && target.closest("[data-mobile-drawer-toggle]")) {
          setDrawerOpen(!drawerOpen, drawerOpen);
        }
      });
    }
    if (closeDrawerBtn) {
      closeDrawerBtn.addEventListener("click", () => setDrawerOpen(false, true));
    }
    if (backdropEl) {
      backdropEl.addEventListener("click", () => setDrawerOpen(false, true));
    }
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape" && drawerOpen) {
        if (event.defaultPrevented || document.querySelector('[role="dialog"][aria-modal="true"]:not([hidden])')) {
          return;
        }
        event.preventDefault();
        setDrawerOpen(false, true);
      }
    });
    document.addEventListener("focusin", (event) => {
      const target = event.target;
      if (isEditableElement(target) || isStickyHeaderFocused(target)) {
        setHeaderHidden(false);
      }
    });
    window.addEventListener(
      "scroll",
      () => {
        const currentY = Math.max(0, window.scrollY);
        const delta = currentY - lastScrollY;
        lastScrollY = currentY;
        if (Date.now() < programmaticScrollUntil) return;
        if (shouldKeepHeaderVisible()) {
          setHeaderHidden(false);
          return;
        }
        if (delta > 0 && currentY > 48) {
          setHeaderHidden(true);
        } else if (delta < 0) {
          setHeaderHidden(false);
        }
      },
      { passive: true }
    );
    if (mobileQuery && typeof mobileQuery.addEventListener === "function") {
      mobileQuery.addEventListener("change", handleViewportChange);
    }
    window.addEventListener("resize", handleViewportChange, { passive: true });
    if (stickyTopEl && typeof ResizeObserver === "function") {
      const stickyObserver = new ResizeObserver(() => syncStickyOffset());
      stickyObserver.observe(stickyTopEl);
    }
    document.addEventListener("click", (event) => {
      const targetUrl = activeUi.resolveReviewLinkClick(event, token);
      if (!targetUrl) return;
      event.preventDefault();
      if (drawerOpen && sidebarEl && event.target instanceof Node && sidebarEl.contains(event.target)) {
        setDrawerOpen(false, false);
      }
      navigation.navigateToUrl(targetUrl, true).catch(() => window.location.assign(targetUrl.toString()));
    });
    window.addEventListener("popstate", () => {
      const current = new URL(window.location.href);
      if (current.pathname.startsWith("/review/view/")) {
        navigation.navigateToUrl(current, false).catch(() => window.location.reload());
      } else {
        navigation.renderEmptyState();
      }
    });
    window.addEventListener("hashchange", () => {
      if (docRoot) {
        if (diffUI) diffUI.revealFragmentTarget(docRoot, window.location.hash);
        unreviewed.revealFragmentIfReviewedHidden(docRoot, window.location.hash);
        beginProgrammaticScroll();
        activeUi.scrollToFragment(docRoot, window.location.hash, false);
      }
    });
    if (diffUI) {
      diffUI.attach({
        beginProgrammaticScroll,
        onSourceModeChanged: () => {
          if (commentsUI && docRoot) commentsUI.enhanceDocument(docRoot);
          syncStickyOffset();
        },
        onFilterChanged: () => {
          unreviewed.syncControls();
          syncStickyOffset();
        }
      });
    }
    if (commentsUI) {
      commentsUI.attach({
        token,
        docRoot,
        sidebarHeader,
        headerEl,
        getActivePath: () => viewState.activePath,
        getActiveKind: () => viewState.activeKind,
        getActiveSnapshotId: () => viewState.snapshotId,
        getBranchFrozen: () => viewState.branchFrozen,
        authHeaders: api.authHeaders,
        showTransientError,
        loadSidebar: navigation.loadSidebar,
        beginProgrammaticScroll,
        revealStickyHeader: () => setHeaderHidden(false)
      });
    }
    if (lightboxUI && docRoot) lightboxUI.attach(docRoot);
    syncDrawerToggleState();
    navigation.bindHeaderActions();
    renderBanners();
    syncStickyOffset();
    if (docRoot) {
      const initialComparison = diffUI ? diffUI.readEmbeddedComparison() : null;
      navigation.enhanceDocument(docRoot, void 0, false, initialComparison);
    }
    refreshCommentsSafe();
    navigation.reconcileFromHead();
    if (sse) {
      sse.connect({ token, onEvent: handleSseEvent, onReconnect: navigation.reconcileFromHead });
    }
  }
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
