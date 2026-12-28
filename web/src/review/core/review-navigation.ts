import type {
  LensReviewCommentsApi,
  LensReviewDiffApi,
  LensReviewLightboxApi,
  LensReviewPreservationApi,
  LensReviewUiApi,
  ReviewBaseComparison,
  ReviewFilesResponse,
  ReviewSectionStatusInput,
  ReviewSectionsResponse,
  ReviewUnreviewedController,
  ReviewViewResponse,
} from '../types';
import type { ReviewApiClient } from './review-api';
import { buildPendingUpdate, type ReviewScope, type ReviewViewState } from './view-state';

export interface ReviewNavigationDeps {
  token: string;
  viewState: ReviewViewState;
  api: ReviewApiClient;
  sidebarList: HTMLElement | null;
  docRoot: HTMLElement | null;
  headerEl: HTMLElement | null;
  branchEl: HTMLElement | null;
  baseEl: HTMLElement | null;
  headEl: HTMLElement | null;
  media: LensViewerMediaApi | undefined;
  preservation: LensReviewPreservationApi;
  ui: LensReviewUiApi;
  commentsUI: LensReviewCommentsApi | null;
  diffUI: LensReviewDiffApi | null;
  lightboxUI: LensReviewLightboxApi | null;
  unreviewed: ReviewUnreviewedController;
  syncBranchFreezeState: (frozen: boolean, nextPendingBranch?: string) => void;
  applySectionStatuses: (sections: ReviewSectionsResponse['sections']) => void;
  markReviewed: (scope: ReviewScope, reviewed: boolean) => Promise<void>;
  showTransientError: (message: string) => void;
  renderBanners: (branchError?: string) => void;
  refreshCommentsSafe: () => Promise<void>;
  syncDrawerToggleState: () => void;
  syncStickyOffset: () => void;
  setHeaderHidden: (hidden: boolean) => void;
  beginProgrammaticScroll: (durationMs?: number) => void;
  resetLastScrollY: () => void;
}

export interface ReviewNavigationController {
  enhanceDocument: (
    root: HTMLElement,
    hash: string | undefined,
    preserveScroll: boolean,
    baseComparison: ReviewBaseComparison | null,
  ) => void;
  bindHeaderActions: (sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null) => void;
  resetContextToSnapshot: (data: ReviewFilesResponse, clearActiveView: boolean) => void;
  applyLatestUpdate: () => Promise<void>;
  refreshSectionStatusesInPlace: () => Promise<void>;
  renderEmptyState: () => void;
  applySidebarData: (data: ReviewFilesResponse) => void;
  loadSidebar: () => Promise<ReviewFilesResponse | null>;
  reconcileFromHead: () => Promise<void>;
  navigateToUrl: (targetUrl: URL, pushState: boolean) => Promise<void>;
}

export function createReviewNavigation(deps: ReviewNavigationDeps): ReviewNavigationController {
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
    media,
    preservation,
    ui,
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
    resetLastScrollY,
  } = deps;

  let navigationId = 0;
  let activeNavigationController: AbortController | null = null;

  function cancelActiveNavigation(): void {
    if (activeNavigationController) {
      activeNavigationController.abort();
      activeNavigationController = null;
    }
    navigationId += 1;
  }

  function enhanceDocument(
    root: HTMLElement,
    hash: string | undefined,
    preserveScroll: boolean,
    baseComparison: ReviewBaseComparison | null,
  ): void {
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
        resetLastScrollY();
      }
      ui.scrollToFragment(root, targetHash, true);
    }
  }

  function bindHeaderActions(
    sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null,
  ): void {
    const btn = document.querySelector<HTMLButtonElement>('[data-mark-file-reviewed]');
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

  function renderEmptyState(): void {
    cancelActiveNavigation();
    unreviewed.reset();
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
    resetLastScrollY();
    window.scrollTo(0, 0);
  }

  function resetContextToSnapshot(data: ReviewFilesResponse, clearActiveView: boolean): void {
    viewState.setContext(data.branch, data.base);
    viewState.acceptSnapshot(data.snapshot_id, data.head_sha);
    if (!clearActiveView) return;
    if (commentsUI) commentsUI.resetDraftContext();
    renderEmptyState();
    window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
  }

  function updateHeader(data: ReviewViewResponse): void {
    if (!headerEl) return;
    headerEl.replaceChildren(...ui.buildFileHeaderNodes(data));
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
    ui.renderSidebarList(sidebarList, data, viewState.activePath, viewState.snapshotId, token);
  }

  async function applyLatestUpdate(): Promise<void> {
    const filesRes = await api.fetchFiles(null);
    if (!filesRes.ok) {
      showTransientError('Could not fetch latest snapshot metadata.');
      return;
    }
    const filesData = (await filesRes.json()) as ReviewFilesResponse;
    const latestId = String(filesData.snapshot_id);
    const activePath = viewState.activePath;
    if (!activePath) {
      viewState.acceptSnapshot(latestId, filesData.head_sha);
      renderBanners();
      applySidebarData(filesData);
      return;
    }

    const saved = preservation.captureState(docRoot);
    const viewRes = await api.fetchView(activePath, latestId);
    if (viewRes.status === 404) {
      viewState.acceptSnapshot(latestId, filesData.head_sha);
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
    viewState.acceptSnapshot(viewData.snapshot_id, filesData.head_sha || viewData.head_sha);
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
      resetLastScrollY();
      window.scrollTo(0, 0);
    } else {
      beginProgrammaticScroll();
      preservation.restoreState(docRoot, saved, (targetRoot, hash) => {
        if (diffUI) diffUI.revealFragmentTarget(targetRoot, hash);
        return ui.highlightSourceTarget(targetRoot, hash);
      });
    }
    applySidebarData(filesData);

    const nextUrl = new URL(window.location.href);
    nextUrl.searchParams.set('snapshot_id', viewState.snapshotId);
    if (token && !nextUrl.searchParams.has('token')) nextUrl.searchParams.set('token', token);
    window.history.replaceState({ reviewPath: activePath }, '', nextUrl.toString());
  }

  async function refreshSectionStatusesInPlace(): Promise<void> {
    if (!viewState.hasActiveMarkdown() || !docRoot) return;
    const requestedPath = viewState.activePath;
    const requestedSnapshotId = viewState.snapshotId;
    const response = await api.fetchView(requestedPath, requestedSnapshotId);
    if (!response.ok) return;
    const data = (await response.json()) as ReviewViewResponse;
    if (data.sections && viewState.isActiveMarkdown(requestedPath, requestedSnapshotId)) {
      applySectionStatuses(data.sections);
    }
  }

  async function loadSidebar(): Promise<ReviewFilesResponse | null> {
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
    const data = (await response.json()) as ReviewFilesResponse;
    applySidebarData(data);
    return data;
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
      const response = await api.fetchFiles(null);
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
      viewState.setPendingUpdate(
        buildPendingUpdate(data, viewState.pendingUpdate, viewState.headSha),
      );
      if (Boolean(data.branch_frozen) !== wasFrozen) {
        syncBranchFreezeState(data.branch_frozen === true, data.pending_branch);
      }
      renderBanners();
      const pinnedRes = await api.fetchFiles(viewState.snapshotId);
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

    try {
      const response = await api.fetchViewUrl(targetUrl, controller.signal);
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
      ui.setActiveSidebarPath(sidebarList, data.path);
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
    navigateToUrl,
  };
}
