import type {
  BranchChangedEventPayload,
  ReviewBaseComparison,
  ReviewFilesResponse,
  ReviewPendingUpdate,
  ReviewSectionStatusInput,
  ReviewSectionsResponse,
  ReviewSseEventData,
  ReviewSseEventType,
  ReviewViewResponse,
  WorktreeUpdatedEventPayload,
} from './types';

interface ReviewScope {
  kind: 'section' | 'file';
  heading_path?: string[];
  occurrence?: number;
}

interface ReviewViewState {
  readonly snapshotId: string;
  readonly headSha: string;
  readonly base: string;
  readonly branch: string;
  readonly branchFrozen: boolean;
  readonly pendingBranch: string;
  readonly activePath: string;
  readonly activeKind: string;
  readonly activeStatus: string;
  commitSnapshot(snapshotId: number | string, headSha?: string): void;
  setHeadSha(headSha?: string): void;
  setContext(branch: string, base: string): void;
  setBranch(branch: string): void;
  setBase(base: string): void;
  setBranchFrozen(frozen: boolean, nextPendingBranch?: string): void;
  setActiveKind(kind?: string): void;
  setActiveStatus(status?: string): void;
  setActiveFile(path?: string, kind?: string, status?: string): void;
  clearActiveFile(): void;
  isActiveMarkdown(path: string, snapshotId: number | string): boolean;
  hasActiveMarkdown(): boolean;
}

const media = window.LensViewerMedia;
const preservation = window.LensReviewPreservation;
const sse = window.LensReviewSse;
const ui = window.LensReviewUi;

function createViewState(shell: HTMLElement): ReviewViewState {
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

  function writeDataset(key: string, value: string): void {
    if (value) {
      shell.dataset[key] = value;
    } else {
      delete shell.dataset[key];
    }
  }

  return {
    get snapshotId(): string { return state.snapshotId; },
    get headSha(): string { return state.headSha; },
    get base(): string { return state.base; },
    get branch(): string { return state.branch; },
    get branchFrozen(): boolean { return state.branchFrozen; },
    get pendingBranch(): string { return state.pendingBranch; },
    get activePath(): string { return state.activePath; },
    get activeKind(): string { return state.activeKind; },
    get activeStatus(): string { return state.activeStatus; },
    commitSnapshot(snapshotId: number | string, headSha?: string): void {
      state.snapshotId = String(snapshotId);
      state.headSha = headSha || state.headSha;
      shell.dataset.snapshotId = state.snapshotId;
      shell.dataset.headSha = state.headSha;
    },
    setHeadSha(headSha?: string): void {
      state.headSha = headSha || state.headSha;
      shell.dataset.headSha = state.headSha;
    },
    setContext(branch: string, base: string): void {
      state.branch = branch;
      state.base = base;
      shell.dataset.branch = branch;
      shell.dataset.base = base;
    },
    setBranch(branch: string): void {
      state.branch = branch;
      shell.dataset.branch = branch;
    },
    setBase(base: string): void {
      state.base = base;
      shell.dataset.base = base;
    },
    setBranchFrozen(frozen: boolean, nextPendingBranch?: string): void {
      state.branchFrozen = Boolean(frozen);
      state.pendingBranch = state.branchFrozen ? nextPendingBranch || '' : '';
      shell.dataset.branchFrozen = state.branchFrozen ? 'true' : 'false';
      writeDataset('pendingBranch', state.pendingBranch);
    },
    setActiveKind(kind?: string): void {
      state.activeKind = kind || '';
      shell.dataset.activeKind = state.activeKind;
    },
    setActiveStatus(status?: string): void {
      state.activeStatus = status || '';
      writeDataset('activeStatus', state.activeStatus);
    },
    setActiveFile(path?: string, kind?: string, status?: string): void {
      state.activePath = path || '';
      state.activeKind = kind || '';
      state.activeStatus = status || '';
      shell.dataset.activePath = state.activePath;
      shell.dataset.activeKind = state.activeKind;
      writeDataset('activeStatus', state.activeStatus);
      delete shell.dataset.activeRevision;
    },
    clearActiveFile(): void {
      state.activePath = '';
      state.activeKind = '';
      state.activeStatus = '';
      delete shell.dataset.activePath;
      delete shell.dataset.activeKind;
      delete shell.dataset.activeStatus;
      delete shell.dataset.activeRevision;
    },
    isActiveMarkdown(path: string, snapshotId: number | string): boolean {
      return (
        state.activePath === path &&
        state.activeKind === 'markdown' &&
        state.snapshotId === String(snapshotId)
      );
    },
    hasActiveMarkdown(): boolean {
      return Boolean(state.activePath) && state.activeKind === 'markdown';
    },
  };
}

function init(): void {
  const shell = document.querySelector<HTMLElement>('.review-shell');
  if (!shell || !preservation || !ui) return;

  const activePreservation = preservation;
  const activeUi = ui;
  const token = shell.dataset.sessionToken || '';
  const viewState = createViewState(shell);
  let pendingUpdate: ReviewPendingUpdate | null = null;

  const sidebarEl =
    document.getElementById('review-sidebar') || shell.querySelector<HTMLElement>('.review-sidebar');
  const sidebarHeader = shell.querySelector<HTMLElement>('.review-sidebar-header');
  const sidebarList = document.getElementById('review-sidebar-list');
  const backdropEl = document.getElementById('review-drawer-backdrop');
  const closeDrawerBtn = shell.querySelector<HTMLElement>('[data-mobile-drawer-close]');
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
  let activeNavigationController: AbortController | null = null;
  let reloadInFlight = false;
  let drawerOpen = false;
  let headerHidden = false;
  let lastScrollY = Math.max(0, window.scrollY);
  let programmaticScrollUntil = 0;

  const commentsUI = window.LensReviewComments || null;
  const diffUI = window.LensReviewDiff || null;
  const lightboxUI = window.LensReviewLightbox || null;

  function isNarrowViewport(): boolean {
    return mobileQuery ? mobileQuery.matches : window.innerWidth <= 768;
  }

  function hasVisibleBanners(): boolean {
    return Boolean(bannersEl && bannersEl.children.length > 0);
  }

  function isEditableElement(el: EventTarget | null): boolean {
    return Boolean(
      el instanceof Element &&
        typeof el.matches === 'function' &&
        el.matches('input, textarea, select, [contenteditable="true"]'),
    );
  }

  function isStickyHeaderFocused(el: EventTarget | null): boolean {
    return Boolean(el instanceof Node && stickyTopEl && stickyTopEl.contains(el));
  }

  function shouldKeepHeaderVisible(): boolean {
    const active = document.activeElement;
    return (
      !isNarrowViewport() ||
      drawerOpen ||
      hasVisibleBanners() ||
      window.scrollY <= 48 ||
      isEditableElement(active)
    );
  }

  function setHeaderHidden(hidden: boolean): void {
    const nextHidden = Boolean(hidden) && !shouldKeepHeaderVisible();
    if (nextHidden === headerHidden) return;
    headerHidden = nextHidden;
    if (stickyTopEl) {
      stickyTopEl.classList.toggle('is-header-hidden', headerHidden);
    }
    if (nextHidden && isStickyHeaderFocused(document.activeElement)) {
      if (document.activeElement instanceof HTMLElement && typeof document.activeElement.blur === 'function') {
        document.activeElement.blur();
      }
    }
  }

  function beginProgrammaticScroll(durationMs?: number): void {
    const windowMs = typeof durationMs === 'number' && durationMs > 0 ? durationMs : 450;
    programmaticScrollUntil = Date.now() + windowMs;
    setHeaderHidden(false);
  }

  function syncStickyOffset(): void {
    if (!stickyTopEl) return;
    const height = stickyTopEl.getBoundingClientRect().height;
    const offset = height > 0 ? Math.ceil(height + 12) : 96;
    document.documentElement.style.setProperty('--review-sticky-offset', `${offset}px`);
  }

  function syncDrawerToggleState(): void {
    for (const toggle of document.querySelectorAll('[data-mobile-drawer-toggle]')) {
      toggle.setAttribute('aria-expanded', drawerOpen ? 'true' : 'false');
    }
  }

  function setDrawerOpen(open: boolean, restoreFocus: boolean): void {
    const nextOpen = Boolean(open) && isNarrowViewport();
    drawerOpen = nextOpen;
    if (sidebarEl) sidebarEl.classList.toggle('is-open', drawerOpen);
    if (backdropEl) backdropEl.hidden = !drawerOpen;
    syncDrawerToggleState();
    if (drawerOpen) {
      setHeaderHidden(false);
      const target =
        closeDrawerBtn ||
        (sidebarList ? sidebarList.querySelector<HTMLElement>('.review-file-link.is-active') : null);
      if (target && typeof target.focus === 'function') {
        target.focus({ preventScroll: true });
      }
    } else if (restoreFocus) {
      const toggle = headerEl ? headerEl.querySelector<HTMLElement>('[data-mobile-drawer-toggle]') : null;
      if (toggle && typeof toggle.focus === 'function') {
        toggle.focus({ preventScroll: true });
      }
    }
  }

  function handleViewportChange(): void {
    lastScrollY = Math.max(0, window.scrollY);
    if (!isNarrowViewport()) {
      if (drawerOpen) setDrawerOpen(false, false);
      setHeaderHidden(false);
    }
    syncStickyOffset();
  }

  function authHeaders(extra?: Record<string, string>): Record<string, string> {
    const headers: Record<string, string> = Object.assign({}, extra || {});
    if (token) headers['X-Lens-Token'] = token;
    return headers;
  }

  function viewJsonUrl(path: string, snapshotId: string): string {
    return `/review/view/${activeUi.encodeReviewPath(path)}?snapshot_id=${encodeURIComponent(snapshotId)}&format=json&token=${encodeURIComponent(token)}`;
  }

  async function refreshCommentsSafe(): Promise<void> {
    if (!commentsUI) return;
    try {
      await commentsUI.refreshComments();
    } catch {
      return;
    }
  }

  function commitActiveSnapshot(snapshotId: number | string, headSha?: string): void {
    viewState.commitSnapshot(snapshotId, headSha);
    pendingUpdate = null;
  }

  function syncBranchFreezeState(frozen: boolean, nextPendingBranch?: string): void {
    viewState.setBranchFrozen(frozen, nextPendingBranch);
    syncControlStates();
  }

  function resetContextToSnapshot(data: ReviewFilesResponse, clearActiveView: boolean): void {
    viewState.setContext(data.branch, data.base);
    commitActiveSnapshot(data.snapshot_id, data.head_sha);
    if (!clearActiveView) return;
    if (commentsUI) commentsUI.resetDraftContext();
    renderEmptyState();
    window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
  }

  function cancelActiveNavigation(): void {
    if (activeNavigationController) {
      activeNavigationController.abort();
      activeNavigationController = null;
    }
    navigationId += 1;
  }

  const unreviewed = activeUi.createUnreviewedController({
    docRoot,
    hasActiveMarkdown: () => viewState.hasActiveMarkdown(),
    readStickyOffset: () => activePreservation.readStickyOffset(96),
    beginProgrammaticScroll,
    syncStickyOffset,
    clearChangedOnly:
      diffUI && typeof diffUI.setChangedOnly === 'function'
        ? () => diffUI.setChangedOnly(false)
        : null,
  });

  function syncControlStates(sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null): void {
    activeUi.syncReviewedButtons(docRoot, sectionsOverride, viewState.branchFrozen);
    unreviewed.syncControls();
    if (commentsUI) commentsUI.syncControlStates(viewState.branchFrozen);
  }

  function applySectionStatuses(sections: ReviewSectionsResponse['sections']): void {
    if (activeUi.applySectionStatuses(docRoot, sections, viewState.branchFrozen)) {
      syncControlStates(sections);
    }
  }

  function enhanceDocument(
    root: HTMLElement,
    hash: string | undefined,
    preserveScroll: boolean,
    baseComparison: ReviewBaseComparison | null,
  ): void {
    activeUi.decorateSections(root, {
      frozen: viewState.branchFrozen,
      parseSectionKey: activePreservation.parseSectionKey,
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
    activeUi.bindPlantUmlToggles(root, (mode) => {
      if (diffUI) diffUI.syncPlantUmlTab(mode);
      syncStickyOffset();
    });
    if (commentsUI) commentsUI.enhanceDocument(root);
    if (media) {
      media.renderMath(root);
      media.renderMermaid(root, { idPrefix: 'review-mermaid-svg' });
    }
    if (lightboxUI) lightboxUI.enhanceDocument(root);
    unreviewed.syncControls();
    syncStickyOffset();
    if (!preserveScroll) {
      const targetHash = hash === undefined ? window.location.hash : hash;
      if (diffUI && targetHash) diffUI.revealFragmentTarget(root, targetHash);
      if (targetHash) unreviewed.revealFragmentIfReviewedHidden(root, targetHash);
      if (targetHash) {
        beginProgrammaticScroll();
      } else {
        setHeaderHidden(false);
        lastScrollY = 0;
      }
      activeUi.scrollToFragment(root, targetHash, true);
    }
  }

  function bindHeaderActions(sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null): void {
    const btn = document.querySelector<HTMLButtonElement>('[data-mark-file-reviewed]');
    if (btn) {
      const fileSections = Array.isArray(sectionsOverride)
        ? sectionsOverride
        : activeUi.sectionStatusesFromDom(docRoot);
      activeUi.applyButtonState(
        btn,
        activeUi.computeFileButtonState(fileSections, viewState.branchFrozen),
      );
      if (!btn.dataset.bound) {
        btn.dataset.bound = '1';
        btn.addEventListener('click', () => {
          const current = activeUi.computeFileButtonState(
            activeUi.sectionStatusesFromDom(docRoot),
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

  async function markReviewed(scope: ReviewScope, reviewed: boolean): Promise<void> {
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
        await activePreservation.readErrorMessage(response, 'Could not update reviewed state.'),
      );
      return;
    }
    const data = (await response.json()) as ReviewSectionsResponse;
    if (viewState.isActiveMarkdown(path, requestedSnapshotId)) {
      applySectionStatuses(data.sections);
    }
    loadSidebar().catch(() => {});
  }

  function showTransientError(message: string): void {
    if (!bannersEl) return;
    const existing = bannersEl.querySelector('[data-banner-kind="error"]');
    if (existing) existing.remove();
    bannersEl.appendChild(
      activeUi.buildErrorBanner(message, (banner) => {
        banner.remove();
        syncStickyOffset();
      }),
    );
    setHeaderHidden(false);
    syncStickyOffset();
  }

  function renderBanners(branchError?: string): void {
    if (!bannersEl) return;
    bannersEl.replaceChildren();
    if (viewState.branchFrozen && viewState.pendingBranch) {
      bannersEl.appendChild(
        activeUi.buildBranchBanner({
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
        activeUi.buildUpdateBanner(pendingUpdate, () => {
          applyLatestUpdate().catch(() => showTransientError('Could not apply latest update.'));
        }),
      );
    }
    if (hasVisibleBanners()) {
      setHeaderHidden(false);
    }
    syncStickyOffset();
  }

  async function applyLatestUpdate(): Promise<void> {
    const filesRes = await fetchFiles(null);
    if (!filesRes.ok) {
      showTransientError('Could not fetch latest snapshot metadata.');
      return;
    }
    const filesData = (await filesRes.json()) as ReviewFilesResponse;
    const latestId = String(filesData.snapshot_id);
    const activePath = viewState.activePath;
    if (!activePath) {
      commitActiveSnapshot(latestId, filesData.head_sha);
      renderBanners();
      applySidebarData(filesData);
      return;
    }

    const saved = activePreservation.captureState(docRoot);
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
    const viewData = (await viewRes.json()) as ReviewViewResponse;
    commitActiveSnapshot(viewData.snapshot_id, filesData.head_sha || viewData.head_sha);
    viewState.setActiveKind(viewData.kind);
    viewState.setActiveStatus(viewData.status || '');
    renderBanners();
    updateHeader(viewData);
    if (docRoot) {
      if (lightboxUI) lightboxUI.close();
      if (media) media.revokeMermaidBlobUrls(docRoot);
      docRoot.innerHTML = viewData.html;
      enhanceDocument(
        docRoot,
        window.location.hash,
        viewData.kind !== 'deleted',
        viewData.base_comparison || null,
      );
    }
    await refreshCommentsSafe();
    if (viewData.kind === 'deleted') {
      setHeaderHidden(false);
      lastScrollY = 0;
      window.scrollTo(0, 0);
    } else {
      beginProgrammaticScroll();
      activePreservation.restoreState(docRoot, saved, (targetRoot, hash) => {
        if (diffUI) diffUI.revealFragmentTarget(targetRoot, hash);
        return activeUi.highlightSourceTarget(targetRoot, hash);
      });
    }
    applySidebarData(filesData);

    const nextUrl = new URL(window.location.href);
    nextUrl.searchParams.set('snapshot_id', viewState.snapshotId);
    if (token && !nextUrl.searchParams.has('token')) nextUrl.searchParams.set('token', token);
    window.history.replaceState({ reviewPath: activePath }, '', nextUrl.toString());
  }

  async function reloadContext(): Promise<void> {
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
          await activePreservation.readErrorMessage(
            response,
            'Base branch is incompatible with the new branch.',
          ),
        );
        return;
      }
      const filesData = (await response.json()) as ReviewFilesResponse;
      syncBranchFreezeState(false, '');
      resetContextToSnapshot(filesData, true);
      renderBanners();
      applySidebarData(filesData);
      refreshCommentsSafe();
    } finally {
      reloadInFlight = false;
    }
  }

  async function refreshSectionStatusesInPlace(): Promise<void> {
    if (!viewState.hasActiveMarkdown() || !docRoot) return;
    const requestedPath = viewState.activePath;
    const requestedSnapshotId = viewState.snapshotId;
    const response = await fetch(viewJsonUrl(requestedPath, requestedSnapshotId), {
      cache: 'no-store',
      headers: authHeaders(),
    });
    if (!response.ok) return;
    const data = (await response.json()) as ReviewViewResponse;
    if (data.sections && viewState.isActiveMarkdown(requestedPath, requestedSnapshotId)) {
      applySectionStatuses(data.sections);
    }
  }

  function renderEmptyState(): void {
    cancelActiveNavigation();
    unreviewed.reset();
    viewState.clearActiveFile();
    if (diffUI) diffUI.clearComparison();
    document.title = `Lens Review: ${viewState.base}`;
    if (headerEl) headerEl.replaceChildren(...activeUi.buildEmptyHeaderNodes());
    syncDrawerToggleState();
    syncStickyOffset();
    if (docRoot) {
      docRoot.classList.remove('is-unreviewed-only');
      if (lightboxUI) lightboxUI.close();
      if (media) media.revokeMermaidBlobUrls(docRoot);
      docRoot.replaceChildren(activeUi.buildEmptyDocument(viewState.base));
    }
    activeUi.setActiveSidebarPath(sidebarList, '');
    setHeaderHidden(false);
    lastScrollY = 0;
    window.scrollTo(0, 0);
  }

  function updateHeader(data: ReviewViewResponse): void {
    if (!headerEl) return;
    headerEl.replaceChildren(...activeUi.buildFileHeaderNodes(data));
    syncDrawerToggleState();
    bindHeaderActions(data.sections);
    syncStickyOffset();
  }

  function applySidebarData(data: ReviewFilesResponse): void {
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
    activeUi.renderSidebarList(sidebarList, data, viewState.activePath, viewState.snapshotId, token);
  }

  function fetchFiles(snapshotId: string | null): Promise<Response> {
    const params = new URLSearchParams();
    if (snapshotId) params.set('snapshot_id', snapshotId);
    params.set('token', token);
    return fetch(`/review/files?${params.toString()}`, {
      cache: 'no-store',
      headers: authHeaders(),
    });
  }

  async function loadSidebar(): Promise<ReviewFilesResponse | null> {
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
    const data = (await response.json()) as ReviewFilesResponse;
    applySidebarData(data);
    return data;
  }

  function buildPendingUpdate(
    data: ReviewFilesResponse,
    previous: ReviewPendingUpdate | null,
  ): ReviewPendingUpdate {
    const existingSame = Boolean(previous && String(previous.snapshot_id) === String(data.snapshot_id));
    return {
      snapshot_id: data.snapshot_id,
      head_sha: data.head_sha,
      short_head: data.short_head,
      head_changed: Boolean(data.head_sha && data.head_sha !== viewState.headSha),
      changed_file_count:
        (data.specs_and_docs ? data.specs_and_docs.length : 0) +
        (data.code_and_tests ? data.code_and_tests.length : 0),
      updated_section_count: existingSame && previous ? previous.updated_section_count : 0,
    };
  }

  async function finishReconcile(
    data: ReviewFilesResponse | null,
    refreshSections: boolean,
  ): Promise<void> {
    if (data) applySidebarData(data);
    if (refreshSections) refreshSectionStatusesInPlace().catch(() => {});
    await refreshCommentsSafe();
  }

  async function reconcileFromHead(): Promise<void> {
    try {
      const response = await fetchFiles(null);
      if (!response.ok) return;
      const data = (await response.json()) as ReviewFilesResponse;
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
        await finishReconcile((await pinnedRes.json()) as ReviewFilesResponse, true);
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

  async function navigateToUrl(targetUrl: URL, pushState: boolean): Promise<void> {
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
      const data = (await response.json()) as ReviewViewResponse;
      if (requestId !== navigationId) return;
      viewState.commitSnapshot(data.snapshot_id, data.head_sha);
      if (data.path !== viewState.activePath) {
        unreviewed.reset();
      }
      if (diffUI && data.path !== viewState.activePath) diffUI.clearComparison();
      viewState.setActiveFile(data.path, data.kind, data.status || '');
      document.title = `Lens Review: ${data.path}`;
      updateHeader(data);
      activeUi.setActiveSidebarPath(sidebarList, data.path);
      if (lightboxUI) lightboxUI.close();
      if (media) media.revokeMermaidBlobUrls(docRoot);
      docRoot.innerHTML = data.html;
      if (pushState) window.history.pushState({ reviewPath: data.path }, '', targetUrl.toString());
      enhanceDocument(docRoot, targetUrl.hash, false, data.base_comparison || null);
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') return;
      if (error instanceof Error && error.name === 'AbortError') return;
      if (requestId !== navigationId) return;
      throw error;
    } finally {
      if (activeNavigationController === controller) activeNavigationController = null;
    }
  }

  async function handleStateSynced(): Promise<void> {
    if (reloadInFlight) return;
    const data = await loadSidebar();
    if (reloadInFlight || !data) return;
    refreshSectionStatusesInPlace().catch(() => {});
    refreshCommentsSafe();
  }

  function handleSseEvent(type: ReviewSseEventType, data: ReviewSseEventData): void {
    if (type === 'worktree_updated' && data) {
      const update = data as WorktreeUpdatedEventPayload;
      if (Number(update.snapshot_id) <= Number(viewState.snapshotId)) return;
      pendingUpdate = {
        ...update,
        head_changed: Boolean(update.head_sha && update.head_sha !== viewState.headSha),
      };
      renderBanners();
    } else if (type === 'branch_changed' && data) {
      const branchChange = data as BranchChangedEventPayload;
      viewState.setBranch(branchChange.old_branch || viewState.branch);
      syncBranchFreezeState(true, branchChange.new_branch || viewState.pendingBranch);
      renderBanners();
    } else if (type === 'state_synced') {
      handleStateSynced().catch(() => {});
    } else if (type === 'resync') {
      reconcileFromHead();
    }
  }

  if (headerEl) {
    headerEl.addEventListener('click', (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      if (target && target.closest('[data-mobile-drawer-toggle]')) {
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
  document.addEventListener('keydown', (event: KeyboardEvent) => {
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
  document.addEventListener('focusin', (event: FocusEvent) => {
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

  document.addEventListener('click', (event: MouseEvent) => {
    const targetUrl = activeUi.resolveReviewLinkClick(event, token);
    if (!targetUrl) return;
    event.preventDefault();
    if (drawerOpen && sidebarEl && event.target instanceof Node && sidebarEl.contains(event.target)) {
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

export {};
