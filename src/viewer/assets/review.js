(function () {
  'use strict';

  const media = window.LensViewerMedia;
  const preservation = window.LensReviewPreservation;
  const sse = window.LensReviewSse;
  const ui = window.LensReviewUi;

  function createViewState(shell) {
    const state = {
      snapshotId: shell.dataset.snapshotId || '1',
      headSha: shell.dataset.headSha || '',
      base: shell.dataset.base || '',
      branch: shell.dataset.branch || '',
      branchFrozen: shell.dataset.branchFrozen === 'true',
      pendingBranch: shell.dataset.pendingBranch || '',
      activePath: shell.dataset.activePath || '',
      activeKind: shell.dataset.activeKind || '',
      activeStatus: shell.dataset.activeStatus || '',
    };

    function writeDataset(key, value) {
      if (value) {
        shell.dataset[key] = value;
      } else {
        delete shell.dataset[key];
      }
    }

    return {
      get snapshotId() { return state.snapshotId; },
      get headSha() { return state.headSha; },
      get base() { return state.base; },
      get branch() { return state.branch; },
      get branchFrozen() { return state.branchFrozen; },
      get pendingBranch() { return state.pendingBranch; },
      get activePath() { return state.activePath; },
      get activeKind() { return state.activeKind; },
      get activeStatus() { return state.activeStatus; },
      commitSnapshot(snapshotId, headSha) {
        state.snapshotId = String(snapshotId);
        state.headSha = headSha || state.headSha;
        shell.dataset.snapshotId = state.snapshotId;
        shell.dataset.headSha = state.headSha;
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
        state.pendingBranch = state.branchFrozen ? nextPendingBranch || '' : '';
        shell.dataset.branchFrozen = state.branchFrozen ? 'true' : 'false';
        writeDataset('pendingBranch', state.pendingBranch);
      },
      setActiveKind(kind) {
        state.activeKind = kind || '';
        shell.dataset.activeKind = state.activeKind;
      },
      setActiveStatus(status) {
        state.activeStatus = status || '';
        writeDataset('activeStatus', state.activeStatus);
      },
      setActiveFile(path, kind, status) {
        state.activePath = path || '';
        state.activeKind = kind || '';
        state.activeStatus = status || '';
        shell.dataset.activePath = state.activePath;
        shell.dataset.activeKind = state.activeKind;
        writeDataset('activeStatus', state.activeStatus);
        delete shell.dataset.activeRevision;
      },
      clearActiveFile() {
        state.activePath = '';
        state.activeKind = '';
        state.activeStatus = '';
        delete shell.dataset.activePath;
        delete shell.dataset.activeKind;
        delete shell.dataset.activeStatus;
        delete shell.dataset.activeRevision;
      },
      isActiveMarkdown(path, snapshotId) {
        return (
          state.activePath === path &&
          state.activeKind === 'markdown' &&
          state.snapshotId === String(snapshotId)
        );
      },
      hasActiveMarkdown() {
        return Boolean(state.activePath) && state.activeKind === 'markdown';
      },
    };
  }

  function init() {
    const shell = document.querySelector('.review-shell');
    if (!shell) return;

    const token = shell.dataset.sessionToken || '';
    const viewState = createViewState(shell);
    let pendingUpdate = null;

    const sidebarEl = document.getElementById('review-sidebar') || shell.querySelector('.review-sidebar');
    const sidebarHeader = shell.querySelector('.review-sidebar-header');
    const sidebarList = document.getElementById('review-sidebar-list');
    const backdropEl = document.getElementById('review-drawer-backdrop');
    const closeDrawerBtn = shell.querySelector('[data-mobile-drawer-close]');
    const stickyTopEl = document.getElementById('review-sticky-top');
    const docRoot = document.getElementById('review-document');
    const headerEl = document.getElementById('review-file-header');
    const bannersEl = document.getElementById('review-banners');
    const branchEl = document.getElementById('review-branch');
    const baseEl = document.getElementById('review-base');
    const headEl = document.getElementById('review-head');
    const mobileQuery =
      typeof window.matchMedia === 'function' ? window.matchMedia('(max-width: 768px)') : null;
    let navigationId = 0;
    let activeNavigationController = null;
    let reloadInFlight = false;
    let drawerOpen = false;
    let headerHidden = false;
    let lastScrollY = Math.max(0, window.scrollY);
    let programmaticScrollUntil = 0;
    let unreviewedOnly = false;
    let lastUnreviewedKey = '';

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
        el &&
          typeof el.matches === 'function' &&
          el.matches('input, textarea, select, [contenteditable="true"]'),
      );
    }

    function isStickyHeaderFocused(el) {
      return Boolean(el && stickyTopEl && stickyTopEl.contains(el));
    }

    function shouldKeepHeaderVisible() {
      const active = document.activeElement;
      return (
        !isNarrowViewport() ||
        drawerOpen ||
        hasVisibleBanners() ||
        window.scrollY <= 48 ||
        isEditableElement(active)
      );
    }

    function setHeaderHidden(hidden) {
      const nextHidden = Boolean(hidden) && !shouldKeepHeaderVisible();
      if (nextHidden === headerHidden) return;
      headerHidden = nextHidden;
      if (stickyTopEl) {
        stickyTopEl.classList.toggle('is-header-hidden', headerHidden);
      }
      if (nextHidden && isStickyHeaderFocused(document.activeElement)) {
        if (typeof document.activeElement.blur === 'function') document.activeElement.blur();
      }
    }

    function beginProgrammaticScroll(durationMs) {
      const windowMs = typeof durationMs === 'number' && durationMs > 0 ? durationMs : 450;
      programmaticScrollUntil = Date.now() + windowMs;
      setHeaderHidden(false);
    }

    function syncStickyOffset() {
      if (!stickyTopEl) return;
      const height = stickyTopEl.getBoundingClientRect().height;
      const offset = height > 0 ? Math.ceil(height + 12) : 96;
      document.documentElement.style.setProperty('--review-sticky-offset', `${offset}px`);
    }

    function syncDrawerToggleState() {
      for (const toggle of document.querySelectorAll('[data-mobile-drawer-toggle]')) {
        toggle.setAttribute('aria-expanded', drawerOpen ? 'true' : 'false');
      }
    }

    function setDrawerOpen(open, restoreFocus) {
      const nextOpen = Boolean(open) && isNarrowViewport();
      drawerOpen = nextOpen;
      if (sidebarEl) sidebarEl.classList.toggle('is-open', drawerOpen);
      if (backdropEl) backdropEl.hidden = !drawerOpen;
      syncDrawerToggleState();
      if (drawerOpen) {
        setHeaderHidden(false);
        const target =
          closeDrawerBtn || (sidebarList ? sidebarList.querySelector('.review-file-link.is-active') : null);
        if (target && typeof target.focus === 'function') {
          target.focus({ preventScroll: true });
        }
      } else if (restoreFocus) {
        const toggle = headerEl ? headerEl.querySelector('[data-mobile-drawer-toggle]') : null;
        if (toggle && typeof toggle.focus === 'function') {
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

    function authHeaders(extra) {
      const headers = Object.assign({}, extra || {});
      if (token) headers['X-Lens-Token'] = token;
      return headers;
    }

    function viewJsonUrl(path, snapshotId) {
      return `/review/view/${ui.encodeReviewPath(path)}?snapshot_id=${encodeURIComponent(snapshotId)}&format=json&token=${encodeURIComponent(token)}`;
    }

    async function refreshCommentsSafe() {
      if (!commentsUI) return;
      try {
        await commentsUI.refreshComments();
      } catch (_error) {
        return;
      }
    }

    function commitActiveSnapshot(snapshotId, headSha) {
      viewState.commitSnapshot(snapshotId, headSha);
      pendingUpdate = null;
    }

    function syncBranchFreezeState(frozen, nextPendingBranch) {
      viewState.setBranchFrozen(frozen, nextPendingBranch);
      syncControlStates();
    }

    function resetContextToSnapshot(data, clearActiveView) {
      viewState.setContext(data.branch, data.base);
      commitActiveSnapshot(data.snapshot_id, data.head_sha);
      if (!clearActiveView) return;
      if (commentsUI) commentsUI.resetDraftContext();
      renderEmptyState();
      window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
    }

    function cancelActiveNavigation() {
      if (activeNavigationController) {
        activeNavigationController.abort();
        activeNavigationController = null;
      }
      navigationId += 1;
    }

    function isSectionHiddenByChangedOnly(sectionEl) {
      return Boolean(
        docRoot &&
          docRoot.classList.contains('is-changed-only') &&
          sectionEl.dataset.baseStatus === 'unchanged',
      );
    }

    function visibleUnreviewedSections() {
      if (!docRoot) return [];
      return Array.from(docRoot.querySelectorAll('section.review-section')).filter(
        (sec) => sec.dataset.sectionState !== 'reviewed' && !isSectionHiddenByChangedOnly(sec),
      );
    }

    function syncUnreviewedControls() {
      const metaWrap = document.getElementById('review-file-meta-wrap');
      const hasSections = Boolean(
        viewState.hasActiveMarkdown() && docRoot && docRoot.querySelector('section.review-section'),
      );
      if (!hasSections) {
        if (docRoot) {
          docRoot.classList.remove('is-unreviewed-only');
          const existingNotice = docRoot.querySelector('[data-unreviewed-empty]');
          if (existingNotice) existingNotice.remove();
        }
        if (metaWrap) {
          for (const node of metaWrap.querySelectorAll(
            '[data-unreviewed-only-toggle], [data-next-unreviewed-btn]',
          )) {
            node.remove();
          }
        }
        return;
      }

      docRoot.classList.toggle('is-unreviewed-only', unreviewedOnly);
      const visibleRemaining = visibleUnreviewedSections();

      if (metaWrap) {
        const anchor = metaWrap.querySelector('[data-mark-file-reviewed]') || null;
        let toggleBtn = metaWrap.querySelector('[data-unreviewed-only-toggle]');
        if (!toggleBtn) {
          toggleBtn = document.createElement('button');
          toggleBtn.type = 'button';
          toggleBtn.className = 'review-comment-btn review-unreviewed-only-btn';
          toggleBtn.dataset.unreviewedOnlyToggle = '1';
          toggleBtn.textContent = 'Unreviewed Only';
          toggleBtn.addEventListener('click', () => setUnreviewedOnly(!unreviewedOnly));
          metaWrap.insertBefore(toggleBtn, anchor);
        }
        let nextBtn = metaWrap.querySelector('[data-next-unreviewed-btn]');
        if (!nextBtn) {
          nextBtn = document.createElement('button');
          nextBtn.type = 'button';
          nextBtn.className = 'review-comment-btn review-next-unreviewed-btn';
          nextBtn.dataset.nextUnreviewedBtn = '1';
          nextBtn.textContent = 'Next Unreviewed';
          nextBtn.addEventListener('click', jumpToNextUnreviewed);
          metaWrap.insertBefore(nextBtn, anchor);
        }
        toggleBtn.setAttribute('aria-pressed', unreviewedOnly ? 'true' : 'false');
        nextBtn.disabled = visibleRemaining.length === 0;
      }

      const existingNotice = docRoot.querySelector('[data-unreviewed-empty]');
      if (unreviewedOnly && visibleRemaining.length === 0) {
        const hasHiddenUnreviewed = Boolean(
          docRoot.classList.contains('is-changed-only') &&
            docRoot.querySelector('section.review-section:not([data-section-state="reviewed"])'),
        );
        const message = hasHiddenUnreviewed
          ? 'No changed sections remain unreviewed.'
          : 'All sections in this file are reviewed.';
        if (existingNotice) {
          const textEl = existingNotice.querySelector('p');
          if (textEl && textEl.textContent !== message) {
            textEl.textContent = message;
          }
        } else {
          const unavailableNotice = docRoot.querySelector('.review-base-diff-unavailable');
          const insertBefore = unavailableNotice ? unavailableNotice.nextSibling : docRoot.firstChild;
          docRoot.insertBefore(ui.buildUnreviewedEmptyNotice(message, showAllSections), insertBefore);
        }
      } else if (existingNotice) {
        existingNotice.remove();
      }
    }

    function setUnreviewedOnly(nextValue) {
      unreviewedOnly = Boolean(nextValue);
      lastUnreviewedKey = '';
      syncUnreviewedControls();
      syncStickyOffset();
    }

    function showAllSections() {
      unreviewedOnly = false;
      lastUnreviewedKey = '';
      if (
        docRoot &&
        docRoot.classList.contains('is-changed-only') &&
        diffUI &&
        typeof diffUI.setChangedOnly === 'function'
      ) {
        diffUI.setChangedOnly(false);
        return;
      }
      syncUnreviewedControls();
      syncStickyOffset();
    }

    function jumpToNextUnreviewed() {
      const targets = visibleUnreviewedSections();
      if (targets.length === 0) return;
      const stickyOffset = preservation.readStickyOffset(96);
      const idx = lastUnreviewedKey
        ? targets.findIndex((s) => s.dataset.sectionKey === lastUnreviewedKey)
        : -1;
      const target =
        idx >= 0
          ? targets[(idx + 1) % targets.length]
          : targets.find((s) => s.getBoundingClientRect().top > stickyOffset + 4) || targets[0];
      lastUnreviewedKey = target.dataset.sectionKey || '';
      beginProgrammaticScroll(500);
      const targetTop = Math.max(
        0,
        window.scrollY + target.getBoundingClientRect().top - stickyOffset,
      );
      window.scrollTo({ top: targetTop, behavior: 'auto' });
      if (!target.hasAttribute('tabindex')) {
        target.setAttribute('tabindex', '-1');
      }
      if (typeof target.focus === 'function') {
        target.focus({ preventScroll: true });
      }
    }

    function revealFragmentIfReviewedHidden(root, hash) {
      if (!unreviewedOnly || !root || !hash || /^#L\d+/.test(hash)) return;
      let id;
      try {
        id = decodeURIComponent(hash.slice(1));
      } catch (_error) {
        return;
      }
      if (!id) return;
      const target = document.getElementById(id);
      if (
        target &&
        root.contains(target) &&
        target.closest('section.review-section[data-section-state="reviewed"]')
      ) {
        setUnreviewedOnly(false);
      }
    }

    function syncControlStates(sectionsOverride) {
      ui.syncReviewedButtons(docRoot, sectionsOverride, viewState.branchFrozen);
      syncUnreviewedControls();
      if (commentsUI) commentsUI.syncControlStates(viewState.branchFrozen);
    }

    function applySectionStatuses(sections) {
      if (ui.applySectionStatuses(docRoot, sections, viewState.branchFrozen)) {
        syncControlStates(sections);
      }
    }

    function enhanceDocument(root, hash, preserveScroll, baseComparison) {
      ui.decorateSections(root, {
        frozen: viewState.branchFrozen,
        parseSectionKey: preservation.parseSectionKey,
        onToggle: (sectionEl, key) => {
          if (viewState.branchFrozen) return;
          const currentStatus = sectionEl.dataset.sectionState || 'unreviewed';
          markReviewed(
            { kind: 'section', heading_path: key.heading_path, occurrence: key.occurrence },
            currentStatus !== 'reviewed',
          );
        },
      });
      if (diffUI) {
        diffUI.enhanceDocument(root, baseComparison, {
          kind: viewState.activeKind,
          status: viewState.activeStatus,
        });
      }
      if (media) media.bindPlantUmlDiagrams(root);
      ui.bindPlantUmlToggles(root, (mode) => {
        if (diffUI) diffUI.syncPlantUmlTab(mode);
        syncStickyOffset();
      });
      if (commentsUI) commentsUI.enhanceDocument(root);
      if (media) {
        media.renderMath(root);
        media.renderMermaid(root, { idPrefix: 'review-mermaid-svg' });
      }
      if (lightboxUI) lightboxUI.enhanceDocument(root);
      syncUnreviewedControls();
      syncStickyOffset();
      if (!preserveScroll) {
        const targetHash = hash === undefined ? window.location.hash : hash;
        if (diffUI && targetHash) diffUI.revealFragmentTarget(root, targetHash);
        if (targetHash) revealFragmentIfReviewedHidden(root, targetHash);
        if (targetHash) {
          beginProgrammaticScroll();
        } else {
          setHeaderHidden(false);
          lastScrollY = 0;
        }
        ui.scrollToFragment(root, targetHash, true);
      }
    }

    function bindHeaderActions(sectionsOverride) {
      const btn = document.querySelector('[data-mark-file-reviewed]');
      if (btn) {
        const fileSections = Array.isArray(sectionsOverride)
          ? sectionsOverride
          : ui.sectionStatusesFromDom(docRoot);
        ui.applyButtonState(btn, ui.computeFileButtonState(fileSections, viewState.branchFrozen));
        if (!btn.dataset.bound) {
          btn.dataset.bound = '1';
          btn.addEventListener('click', () => {
            const current = ui.computeFileButtonState(
              ui.sectionStatusesFromDom(docRoot),
              viewState.branchFrozen,
            );
            if (!current.disabled) markReviewed({ kind: 'file' }, !current.allReviewed);
          });
        }
      }
      const metaWrap = document.getElementById('review-file-meta-wrap');
      if (commentsUI && metaWrap && viewState.activePath) {
        commentsUI.decorateHeader(metaWrap, {
          path: viewState.activePath,
          kind: viewState.activeKind,
        });
      }
    }

    async function markReviewed(scope, reviewed) {
      const path = viewState.activePath;
      if (!path || viewState.branchFrozen) return;
      const requestedSnapshotId = viewState.snapshotId;
      const response = await fetch('/review/sections/reviewed', {
        method: 'POST',
        cache: 'no-store',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          path,
          scope,
          snapshot_id: Number.parseInt(requestedSnapshotId, 10),
          reviewed: Boolean(reviewed),
        }),
      });
      if (!response.ok) {
        showTransientError(
          await preservation.readErrorMessage(response, 'Could not update reviewed state.'),
        );
        return;
      }
      const data = await response.json();
      if (viewState.isActiveMarkdown(path, requestedSnapshotId)) {
        applySectionStatuses(data.sections);
      }
      loadSidebar().catch(() => {});
    }

    function showTransientError(message) {
      if (!bannersEl) return;
      const existing = bannersEl.querySelector('[data-banner-kind="error"]');
      if (existing) existing.remove();
      bannersEl.appendChild(ui.buildErrorBanner(message, (banner) => {
        banner.remove();
        syncStickyOffset();
      }));
      setHeaderHidden(false);
      syncStickyOffset();
    }

    function renderBanners(branchError) {
      if (!bannersEl) return;
      bannersEl.replaceChildren();
      if (viewState.branchFrozen && viewState.pendingBranch) {
        bannersEl.appendChild(
          ui.buildBranchBanner({
            activeBranch: viewState.branch,
            pendingBranch: viewState.pendingBranch,
            branchError,
            onSwitch: () => {
              reloadContext().catch(() => renderBanners('Could not switch review context.'));
            },
          }),
        );
      }
      if (pendingUpdate) {
        bannersEl.appendChild(
          ui.buildUpdateBanner(pendingUpdate, () => {
            applyLatestUpdate().catch(() => showTransientError('Could not apply latest update.'));
          }),
        );
      }
      if (hasVisibleBanners()) {
        setHeaderHidden(false);
      }
      syncStickyOffset();
    }

    async function applyLatestUpdate() {
      const filesRes = await fetchFiles(null);
      if (!filesRes.ok) {
        showTransientError('Could not fetch latest snapshot metadata.');
        return;
      }
      const filesData = await filesRes.json();
      const latestId = String(filesData.snapshot_id);
      const activePath = viewState.activePath;
      if (!activePath) {
        commitActiveSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        return;
      }

      const saved = preservation.captureState(docRoot);
      const viewRes = await fetch(viewJsonUrl(activePath, latestId), {
        cache: 'no-store',
        headers: authHeaders(),
      });
      if (viewRes.status === 404) {
        commitActiveSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        renderEmptyState();
        window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
        return;
      }
      if (!viewRes.ok) {
        showTransientError('Could not reload the active file for the latest snapshot.');
        return;
      }
      const viewData = await viewRes.json();
      commitActiveSnapshot(viewData.snapshot_id, filesData.head_sha || viewData.head_sha);
      viewState.setActiveKind(viewData.kind);
      viewState.setActiveStatus(viewData.status || '');
      renderBanners();
      updateHeader(viewData);
      if (lightboxUI) lightboxUI.close();
      if (media) media.revokeMermaidBlobUrls(docRoot);
      docRoot.innerHTML = viewData.html;
      enhanceDocument(
        docRoot,
        window.location.hash,
        viewData.kind !== 'deleted',
        viewData.base_comparison || null,
      );
      await refreshCommentsSafe();
      if (viewData.kind === 'deleted') {
        setHeaderHidden(false);
        lastScrollY = 0;
        window.scrollTo(0, 0);
      } else {
        beginProgrammaticScroll();
        preservation.restoreState(docRoot, saved, (targetRoot, hash) => {
          if (diffUI) diffUI.revealFragmentTarget(targetRoot, hash);
          revealFragmentIfReviewedHidden(targetRoot, hash);
          return ui.highlightSourceTarget(targetRoot, hash);
        });
      }
      applySidebarData(filesData);

      const nextUrl = new URL(window.location.href);
      nextUrl.searchParams.set('snapshot_id', viewState.snapshotId);
      if (token && !nextUrl.searchParams.has('token')) nextUrl.searchParams.set('token', token);
      window.history.replaceState({ reviewPath: activePath }, '', nextUrl.toString());
    }

    async function reloadContext() {
      if (reloadInFlight) return;
      reloadInFlight = true;
      try {
        const response = await fetch('/review/context/reload', {
          method: 'POST',
          cache: 'no-store',
          headers: authHeaders({ 'Content-Type': 'application/json' }),
          body: '{}',
        });
        if (!response.ok) {
          renderBanners(
            await preservation.readErrorMessage(
              response,
              'Base branch is incompatible with the new branch.',
            ),
          );
          return;
        }
        const filesData = await response.json();
        syncBranchFreezeState(false, '');
        resetContextToSnapshot(filesData, true);
        renderBanners();
        applySidebarData(filesData);
        refreshCommentsSafe();
      } finally {
        reloadInFlight = false;
      }
    }

    async function refreshSectionStatusesInPlace() {
      if (!viewState.hasActiveMarkdown() || !docRoot) return;
      const requestedPath = viewState.activePath;
      const requestedSnapshotId = viewState.snapshotId;
      const response = await fetch(viewJsonUrl(requestedPath, requestedSnapshotId), {
        cache: 'no-store',
        headers: authHeaders(),
      });
      if (!response.ok) return;
      const data = await response.json();
      if (data.sections && viewState.isActiveMarkdown(requestedPath, requestedSnapshotId)) {
        applySectionStatuses(data.sections);
      }
    }

    function renderEmptyState() {
      cancelActiveNavigation();
      unreviewedOnly = false;
      lastUnreviewedKey = '';
      viewState.clearActiveFile();
      if (diffUI) diffUI.clearComparison();
      document.title = `Lens Review: ${viewState.base}`;
      if (headerEl) headerEl.replaceChildren(...ui.buildEmptyHeaderNodes());
      syncDrawerToggleState();
      syncStickyOffset();
      if (docRoot) {
        docRoot.classList.remove('is-unreviewed-only');
        if (lightboxUI) lightboxUI.close();
        if (media) media.revokeMermaidBlobUrls(docRoot);
        docRoot.replaceChildren(ui.buildEmptyDocument(viewState.base));
      }
      ui.setActiveSidebarPath(sidebarList, '');
      setHeaderHidden(false);
      lastScrollY = 0;
      window.scrollTo(0, 0);
    }

    function updateHeader(data) {
      if (!headerEl) return;
      headerEl.replaceChildren(...ui.buildFileHeaderNodes(data));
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
        syncBranchFreezeState(false, '');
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
      ui.renderSidebarList(sidebarList, data, viewState.activePath, viewState.snapshotId, token);
    }

    function fetchFiles(snapshotId) {
      const params = new URLSearchParams();
      if (snapshotId) params.set('snapshot_id', snapshotId);
      params.set('token', token);
      return fetch(`/review/files?${params.toString()}`, {
        cache: 'no-store',
        headers: authHeaders(),
      });
    }

    async function loadSidebar() {
      if (!sidebarList) return null;
      if (viewState.branchFrozen) {
        await reconcileFromHead();
        return null;
      }
      const response = await fetchFiles(viewState.snapshotId);
      if (response.status === 409) {
        await reconcileFromHead();
        return null;
      }
      if (!response.ok) return null;
      const data = await response.json();
      applySidebarData(data);
      return data;
    }

    function buildPendingUpdate(data, previous) {
      const existingSame = previous && String(previous.snapshot_id) === String(data.snapshot_id);
      return {
        snapshot_id: data.snapshot_id,
        head_sha: data.head_sha,
        short_head: data.short_head,
        head_changed: Boolean(data.head_sha && data.head_sha !== viewState.headSha),
        changed_file_count:
          (data.specs_and_docs ? data.specs_and_docs.length : 0) +
          (data.code_and_tests ? data.code_and_tests.length : 0),
        updated_section_count: existingSame ? previous.updated_section_count : 0,
      };
    }

    async function finishReconcile(data, refreshSections) {
      if (data) applySidebarData(data);
      if (refreshSections) refreshSectionStatusesInPlace().catch(() => {});
      await refreshCommentsSafe();
    }

    async function reconcileFromHead() {
      try {
        const response = await fetchFiles(null);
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
        pendingUpdate = buildPendingUpdate(data, pendingUpdate);
        if (Boolean(data.branch_frozen) !== wasFrozen) {
          syncBranchFreezeState(data.branch_frozen === true, data.pending_branch);
        }
        renderBanners();
        const pinnedRes = await fetchFiles(viewState.snapshotId);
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
      } catch (_error) {
        return;
      }
    }

    async function navigateToUrl(targetUrl, pushState) {
      if (!docRoot) return;
      cancelActiveNavigation();
      const requestId = navigationId;
      const controller = new AbortController();
      activeNavigationController = controller;
      const fetchUrl = new URL(targetUrl.toString());
      fetchUrl.searchParams.set('format', 'json');
      if (token && !fetchUrl.searchParams.has('token')) fetchUrl.searchParams.set('token', token);

      try {
        const response = await fetch(fetchUrl.toString(), {
          cache: 'no-store',
          signal: controller.signal,
          headers: authHeaders(),
        });
        if (requestId !== navigationId) return;
        if (!response.ok) {
          window.location.assign(targetUrl.toString());
          return;
        }
        const data = await response.json();
        if (requestId !== navigationId) return;
        viewState.commitSnapshot(data.snapshot_id, data.head_sha);
        if (data.path !== viewState.activePath) {
          unreviewedOnly = false;
          lastUnreviewedKey = '';
        }
        if (diffUI && data.path !== viewState.activePath) diffUI.clearComparison();
        viewState.setActiveFile(data.path, data.kind, data.status || '');
        document.title = `Lens Review: ${data.path}`;
        updateHeader(data);
        ui.setActiveSidebarPath(sidebarList, data.path);
        if (lightboxUI) lightboxUI.close();
        if (media) media.revokeMermaidBlobUrls(docRoot);
        docRoot.innerHTML = data.html;
        if (pushState) window.history.pushState({ reviewPath: data.path }, '', targetUrl.toString());
        enhanceDocument(docRoot, targetUrl.hash, false, data.base_comparison || null);
      } catch (error) {
        if (error && error.name === 'AbortError') return;
        if (requestId !== navigationId) return;
        throw error;
      } finally {
        if (activeNavigationController === controller) activeNavigationController = null;
      }
    }

    async function handleStateSynced() {
      if (reloadInFlight) return;
      const data = await loadSidebar();
      if (reloadInFlight || !data) return;
      refreshSectionStatusesInPlace().catch(() => {});
      refreshCommentsSafe();
    }

    function handleSseEvent(type, data) {
      if (type === 'worktree_updated') {
        if (Number(data.snapshot_id) <= Number(viewState.snapshotId)) return;
        data.head_changed = Boolean(data.head_sha && data.head_sha !== viewState.headSha);
        pendingUpdate = data;
        renderBanners();
      } else if (type === 'branch_changed') {
        viewState.setBranch(data.old_branch || viewState.branch);
        syncBranchFreezeState(true, data.new_branch || viewState.pendingBranch);
        renderBanners();
      } else if (type === 'state_synced') {
        handleStateSynced().catch(() => {});
      } else if (type === 'resync') {
        reconcileFromHead();
      }
    }

    if (headerEl) {
      headerEl.addEventListener('click', (event) => {
        if (event.target.closest('[data-mobile-drawer-toggle]')) {
          setDrawerOpen(!drawerOpen, drawerOpen);
        }
      });
    }
    if (closeDrawerBtn) {
      closeDrawerBtn.addEventListener('click', () => setDrawerOpen(false, true));
    }
    if (backdropEl) {
      backdropEl.addEventListener('click', () => setDrawerOpen(false, true));
    }
    document.addEventListener('keydown', (event) => {
      if (event.key === 'Escape' && drawerOpen) {
        if (
          event.defaultPrevented ||
          document.querySelector('[role="dialog"][aria-modal="true"]:not([hidden])')
        ) {
          return;
        }
        event.preventDefault();
        setDrawerOpen(false, true);
      }
    });
    document.addEventListener('focusin', (event) => {
      const target = event.target;
      if (isEditableElement(target) || isStickyHeaderFocused(target)) {
        setHeaderHidden(false);
      }
    });
    window.addEventListener(
      'scroll',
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
      { passive: true },
    );
    if (mobileQuery && typeof mobileQuery.addEventListener === 'function') {
      mobileQuery.addEventListener('change', handleViewportChange);
    }
    window.addEventListener('resize', handleViewportChange, { passive: true });
    if (stickyTopEl && typeof ResizeObserver === 'function') {
      const stickyObserver = new ResizeObserver(() => syncStickyOffset());
      stickyObserver.observe(stickyTopEl);
    }

    document.addEventListener('click', (event) => {
      const targetUrl = ui.resolveReviewLinkClick(event, token);
      if (!targetUrl) return;
      event.preventDefault();
      if (drawerOpen && sidebarEl && sidebarEl.contains(event.target)) {
        setDrawerOpen(false, false);
      }
      navigateToUrl(targetUrl, true).catch(() => window.location.assign(targetUrl.toString()));
    });

    window.addEventListener('popstate', () => {
      const current = new URL(window.location.href);
      if (current.pathname.startsWith('/review/view/')) {
        navigateToUrl(current, false).catch(() => window.location.reload());
      } else {
        renderEmptyState();
      }
    });

    window.addEventListener('hashchange', () => {
      if (docRoot) {
        if (diffUI) diffUI.revealFragmentTarget(docRoot, window.location.hash);
        revealFragmentIfReviewedHidden(docRoot, window.location.hash);
        beginProgrammaticScroll();
        ui.scrollToFragment(docRoot, window.location.hash, false);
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
          syncUnreviewedControls();
          syncStickyOffset();
        },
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
        authHeaders,
        showTransientError,
        loadSidebar,
        beginProgrammaticScroll,
        revealStickyHeader: () => setHeaderHidden(false),
      });
    }
    if (lightboxUI && docRoot) lightboxUI.attach(docRoot);
    syncDrawerToggleState();
    bindHeaderActions();
    renderBanners();
    syncStickyOffset();
    if (docRoot) {
      const initialComparison = diffUI ? diffUI.readEmbeddedComparison() : null;
      enhanceDocument(docRoot, undefined, false, initialComparison);
    }
    refreshCommentsSafe();
    reconcileFromHead();
    if (sse) {
      sse.connect({ token, onEvent: handleSseEvent, onReconnect: reconcileFromHead });
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
