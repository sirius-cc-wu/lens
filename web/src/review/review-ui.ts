import type {
  ReviewButtonState,
  ReviewDecorateSectionsOptions,
  ReviewFileButtonState,
  ReviewSectionStatus,
  ReviewSectionStatusEntry,
  ReviewSectionStatusInput,
} from './types';
import {
  buildBranchBanner,
  buildEmptyDocument,
  buildEmptyHeaderNodes,
  buildErrorBanner,
  buildFileHeaderNodes,
  buildUpdateBanner,
  encodeReviewPath,
  renderSidebarList,
  setActiveSidebarPath,
} from './ui/sidebar-and-banners';
import {
  buildUnreviewedControls,
  buildUnreviewedEmptyNotice,
  createUnreviewedController,
  findNextSectionTarget,
  scrollToSectionTarget,
} from './ui/unreviewed-filter';

function sectionStatusLabel(status: ReviewSectionStatus | undefined): string {
  if (status === 'reviewed') return 'Reviewed';
  if (status === 'updated') return 'Updated';
  return 'Unreviewed';
}

function computeSectionButtonState(
  status: ReviewSectionStatus | undefined,
  frozen?: boolean,
): ReviewButtonState {
  const isReviewed = status === 'reviewed';
  return {
    label: isReviewed ? 'Mark Unreviewed' : 'Mark Reviewed',
    ariaPressed: isReviewed ? 'true' : 'false',
    disabled: Boolean(frozen),
  };
}

function computeFileButtonState(
  sections: ReadonlyArray<ReviewSectionStatusInput> | null | undefined,
  frozen?: boolean,
): ReviewFileButtonState {
  const list = Array.isArray(sections) ? sections : [];
  const total = list.length;
  const allReviewed = total > 0 && list.every((sec) => sec.status === 'reviewed');
  return {
    allReviewed,
    label: allReviewed ? 'Mark File Unreviewed' : 'Mark File Reviewed',
    ariaPressed: allReviewed ? 'true' : 'false',
    disabled: Boolean(frozen) || total === 0,
  };
}

function sectionStatusesFromDom(root: ParentNode | null | undefined): ReviewSectionStatusInput[] {
  if (!root) return [];
  return Array.from(root.querySelectorAll<HTMLElement>('section.review-section')).map((sectionEl) => ({
    status: sectionEl.dataset.sectionState || 'unreviewed',
  }));
}

function applyButtonState(button: HTMLButtonElement, state: ReviewButtonState): void {
  button.textContent = state.label;
  button.setAttribute('aria-pressed', state.ariaPressed);
  button.disabled = state.disabled;
}

function setPlantUmlMode(view: Element, mode: string): void {
  for (const tab of view.querySelectorAll<HTMLElement>('[data-puml-tab]')) {
    const active = tab.dataset.pumlTab === mode;
    tab.classList.toggle('is-active', active);
    tab.setAttribute('aria-selected', active ? 'true' : 'false');
  }
  for (const panel of view.querySelectorAll<HTMLElement>('[data-puml-panel]')) {
    panel.hidden = panel.dataset.pumlPanel !== mode;
  }
}

function bindPlantUmlToggles(root: ParentNode, onModeChange?: (mode: string) => void): void {
  for (const view of root.querySelectorAll<HTMLElement>('[data-puml-view]')) {
    if (view.dataset.pumlBound) continue;
    view.dataset.pumlBound = '1';
    for (const tab of view.querySelectorAll<HTMLElement>('[data-puml-tab]')) {
      tab.addEventListener('click', () => {
        const mode = tab.dataset.pumlTab || '';
        setPlantUmlMode(view, mode);
        if (typeof onModeChange === 'function') onModeChange(mode);
      });
    }
  }
}

function highlightSourceTarget(root: ParentNode, hash: string): boolean {
  for (const row of root.querySelectorAll('.source-table tr.source-line-targeted')) {
    row.classList.remove('source-line-targeted');
  }
  if (!hash) return false;
  const match = hash.match(/^#L(\d+)(?:-L(\d+))?$/);
  if (!match) return false;
  const rows = root.querySelectorAll<HTMLElement>(
    '.source-table tbody tr[data-commentable-line], .source-table tbody tr[id^="L"]',
  );
  if (rows.length === 0) return false;

  const pumlView = root.querySelector('[data-puml-view]');
  if (pumlView) setPlantUmlMode(pumlView, 'source');

  let maxLine = 0;
  for (const row of rows) {
    const rawLine = row.dataset.commentableLine || (row.id ? row.id.slice(1) : '');
    const parsed = Number.parseInt(rawLine, 10);
    if (Number.isFinite(parsed) && parsed > maxLine) maxLine = parsed;
  }
  if (maxLine < 1) return false;

  const start = Number.parseInt(match[1], 10);
  const end = match[2]
    ? Math.min(Number.parseInt(match[2], 10), maxLine)
    : Math.min(start, maxLine);
  if (!Number.isFinite(start) || !Number.isFinite(end) || start < 1 || start > end) {
    return false;
  }

  let firstRow: Element | null = null;
  for (let line = start; line <= end; line += 1) {
    const row = root.querySelector(`tr#L${line}`);
    if (row) {
      row.classList.add('source-line-targeted');
      if (!firstRow) firstRow = row;
    }
  }
  if (!firstRow) return false;
  if (typeof firstRow.scrollIntoView === 'function') {
    firstRow.scrollIntoView({ block: 'center' });
  }
  return true;
}

function scrollToFragment(root: ParentNode, hash: string, resetOnMissing?: boolean): void {
  if (!hash) {
    highlightSourceTarget(root, '');
    window.scrollTo(0, 0);
    return;
  }
  if (highlightSourceTarget(root, hash)) return;
  let id: string;
  try {
    id = decodeURIComponent(hash.slice(1));
  } catch {
    if (resetOnMissing) window.scrollTo(0, 0);
    return;
  }
  if (!id) {
    if (resetOnMissing) window.scrollTo(0, 0);
    return;
  }
  const target = document.getElementById(id);
  if (target && typeof target.scrollIntoView === 'function') {
    target.scrollIntoView({ block: 'start' });
  } else if (resetOnMissing) {
    window.scrollTo(0, 0);
  }
}

function syncReviewedButtons(
  docRoot: ParentNode | null,
  sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null,
  frozen?: boolean,
): void {
  const fileSections = Array.isArray(sectionsOverride)
    ? sectionsOverride
    : sectionStatusesFromDom(docRoot);
  const fileState = computeFileButtonState(fileSections, frozen);
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-mark-file-reviewed]')) {
    applyButtonState(btn, fileState);
  }
  for (const btn of document.querySelectorAll<HTMLButtonElement>('[data-mark-section]')) {
    const sectionEl = btn.closest<HTMLElement>('section.review-section');
    const state = sectionEl ? sectionEl.dataset.sectionState : 'unreviewed';
    applyButtonState(btn, computeSectionButtonState(state, frozen));
  }
}

function decorateSections(root: ParentNode, options: ReviewDecorateSectionsOptions): void {
  const frozen = Boolean(options.frozen);
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    if (sectionEl.dataset.sectionBarBound) continue;
    sectionEl.dataset.sectionBarBound = '1';
    const state = sectionEl.dataset.sectionState || 'unreviewed';
    const level = Number.parseInt(sectionEl.dataset.headingLevel || '0', 10);
    const key = options.parseSectionKey(sectionEl);
    if (!key) continue;

    const bodyWrap = document.createElement('div');
    bodyWrap.className = 'review-section-body';
    while (sectionEl.firstChild) {
      bodyWrap.appendChild(sectionEl.firstChild);
    }

    const bar = document.createElement('div');
    bar.className = 'review-section-bar';
    if (level === 0) {
      const label = document.createElement('span');
      label.className = 'review-section-label';
      label.textContent = 'Preamble';
      bar.appendChild(label);
    }

    const pill = document.createElement('span');
    pill.className = `review-section-status review-section-status-${state}`;
    pill.dataset.sectionStatusPill = '1';
    pill.textContent = sectionStatusLabel(state);
    bar.appendChild(pill);

    const topActions = document.createElement('div');
    topActions.className = 'review-section-bar-actions';
    topActions.dataset.sectionTopActions = '1';
    bar.appendChild(topActions);

    const footer = document.createElement('div');
    footer.className = 'review-section-footer';
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'review-mark-btn';
    button.dataset.markSection = '1';
    applyButtonState(button, computeSectionButtonState(state, frozen));
    button.addEventListener('click', () => options.onToggle(sectionEl, key));
    footer.appendChild(button);

    const footerActions = document.createElement('div');
    footerActions.className = 'review-section-footer-actions';
    footerActions.dataset.sectionFooterActions = '1';
    footer.appendChild(footerActions);

    sectionEl.appendChild(bar);
    sectionEl.appendChild(bodyWrap);
    sectionEl.appendChild(footer);
  }
}

function applySectionStatuses(
  root: ParentNode | null,
  sections: ReadonlyArray<ReviewSectionStatusEntry> | null | undefined,
  frozen?: boolean,
): boolean {
  if (!root || !Array.isArray(sections)) return false;
  const byKey = new Map(sections.map((sec) => [sec.key_id, sec.status]));
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    const sectionKey = sectionEl.dataset.sectionKey;
    const status = sectionKey ? byKey.get(sectionKey) : undefined;
    if (!status) continue;
    sectionEl.dataset.sectionState = status;
    const pill = sectionEl.querySelector<HTMLElement>('[data-section-status-pill]');
    if (pill) {
      pill.className = `review-section-status review-section-status-${status}`;
      pill.textContent = sectionStatusLabel(status);
    }
    const button = sectionEl.querySelector<HTMLButtonElement>('[data-mark-section]');
    if (button) {
      applyButtonState(button, computeSectionButtonState(status, frozen));
    }
  }
  return true;
}

function resolveReviewLinkClick(event: MouseEvent, token: string): URL | null {
  if (
    event.defaultPrevented ||
    event.button !== 0 ||
    event.metaKey ||
    event.ctrlKey ||
    event.shiftKey ||
    event.altKey
  ) {
    return null;
  }
  const target = event.target instanceof Element ? event.target : null;
  const link = target ? target.closest<HTMLAnchorElement>('a[href]') : null;
  if (!link || link.target === '_blank') return null;
  let targetUrl: URL;
  try {
    targetUrl = new URL(link.href, window.location.href);
  } catch {
    return null;
  }
  if (
    targetUrl.origin !== window.location.origin ||
    !targetUrl.pathname.startsWith('/review/view/')
  ) {
    return null;
  }
  if (token && !targetUrl.searchParams.has('token')) {
    targetUrl.searchParams.set('token', token);
  }
  return targetUrl;
}

window.LensReviewUi = {
  encodeReviewPath,
  computeFileButtonState,
  sectionStatusesFromDom,
  applyButtonState,
  setPlantUmlMode,
  bindPlantUmlToggles,
  highlightSourceTarget,
  scrollToFragment,
  buildEmptyHeaderNodes,
  buildEmptyDocument,
  buildFileHeaderNodes,
  setActiveSidebarPath,
  renderSidebarList,
  syncReviewedButtons,
  decorateSections,
  applySectionStatuses,
  resolveReviewLinkClick,
  buildErrorBanner,
  buildBranchBanner,
  buildUpdateBanner,
  findNextSectionTarget,
  scrollToSectionTarget,
  buildUnreviewedControls,
  buildUnreviewedEmptyNotice,
  createUnreviewedController,
};

export {};
