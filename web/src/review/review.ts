import { createReviewApi } from './core/review-api';
import { createReviewNavigation } from './core/review-navigation';
import { createViewState, type ReviewScope } from './core/view-state';
import type {
  ReviewFilesResponse,
  ReviewSectionStatusInput,
  ReviewSectionsResponse,
  ReviewSseEventArgs,
} from './types';

const media = window.LensViewerMedia;
const preservation = window.LensReviewPreservation;
const sse = window.LensReviewSse;
const ui = window.LensReviewUi;

function init(): void {
  const shell = document.querySelector<HTMLElement>('.review-shell');
  if (!shell || !preservation || !ui) return;

  const activePreservation = preservation;
  const activeUi = ui;
  const token = shell.dataset.sessionToken || '';
  const viewState = createViewState(shell);
  const api = createReviewApi(token, activeUi.encodeReviewPath);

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

  async function refreshCommentsSafe(): Promise<void> {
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

  function syncBranchFreezeState(frozen: boolean, nextPendingBranch?: string): void {
    viewState.setBranchFrozen(frozen, nextPendingBranch);
    syncControlStates();
  }

  function applySectionStatuses(sections: ReviewSectionsResponse['sections']): void {
    if (activeUi.applySectionStatuses(docRoot, sections, viewState.branchFrozen)) {
      syncControlStates(sections);
    }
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

  async function markReviewed(scope: ReviewScope, reviewed: boolean): Promise<void> {
    const path = viewState.activePath;
    if (!path || viewState.branchFrozen) return;
    const requestedSnapshotId = viewState.snapshotId;
    const response = await api.postMarkReviewed(path, scope, requestedSnapshotId, reviewed);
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
    navigation.loadSidebar().catch(() => {});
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
    if (viewState.pendingUpdate) {
      bannersEl.appendChild(
        activeUi.buildUpdateBanner(viewState.pendingUpdate, () => {
          navigation.applyLatestUpdate().catch(() => showTransientError('Could not apply latest update.'));
        }),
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
    },
  });

  async function reloadContext(): Promise<void> {
    if (reloadInFlight) return;
    reloadInFlight = true;
    try {
      const response = await api.postReloadContext();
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
      navigation.resetContextToSnapshot(filesData, true);
      renderBanners();
      navigation.applySidebarData(filesData);
      refreshCommentsSafe();
    } finally {
      reloadInFlight = false;
    }
  }

  async function handleStateSynced(): Promise<void> {
    if (reloadInFlight) return;
    const data = await navigation.loadSidebar();
    if (reloadInFlight || !data) return;
    navigation.refreshSectionStatusesInPlace().catch(() => {});
    refreshCommentsSafe();
  }

  function handleSseEvent(...args: ReviewSseEventArgs): void {
    const [type, data] = args;
    if (type === 'worktree_updated') {
      if (Number(data.snapshot_id) <= Number(viewState.snapshotId)) return;
      viewState.setPendingUpdate({
        ...data,
        head_changed: Boolean(data.head_sha && data.head_sha !== viewState.headSha),
      });
      renderBanners();
    } else if (type === 'branch_changed') {
      viewState.setBranch(data.old_branch || viewState.branch);
      syncBranchFreezeState(true, data.new_branch || viewState.pendingBranch);
      renderBanners();
    } else if (type === 'state_synced') {
      handleStateSynced().catch(() => {});
    } else if (type === 'resync') {
      navigation.reconcileFromHead();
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
    navigation.navigateToUrl(targetUrl, true).catch(() => window.location.assign(targetUrl.toString()));
  });

  window.addEventListener('popstate', () => {
    const current = new URL(window.location.href);
    if (current.pathname.startsWith('/review/view/')) {
      navigation.navigateToUrl(current, false).catch(() => window.location.reload());
    } else {
      navigation.renderEmptyState();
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
      authHeaders: api.authHeaders,
      showTransientError,
      loadSidebar: navigation.loadSidebar,
      beginProgrammaticScroll,
      revealStickyHeader: () => setHeaderHidden(false),
    });
  }
  if (lightboxUI && docRoot) lightboxUI.attach(docRoot);
  syncDrawerToggleState();
  navigation.bindHeaderActions();
  renderBanners();
  syncStickyOffset();
  if (docRoot) {
    const initialComparison = diffUI ? diffUI.readEmbeddedComparison() : null;
    navigation.enhanceDocument(docRoot, undefined, false, initialComparison);
  }
  refreshCommentsSafe();
  navigation.reconcileFromHead();
  if (sse) {
    sse.connect({ token, onEvent: handleSseEvent, onReconnect: navigation.reconcileFromHead });
  }
}

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', init);
} else {
  init();
}

export {};
