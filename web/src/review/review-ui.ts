import type {
  ReviewBranchBannerOptions,
  ReviewButtonState,
  ReviewDecorateSectionsOptions,
  ReviewFileButtonState,
  ReviewFileHeaderData,
  ReviewFilesResponse,
  ReviewPendingUpdate,
  ReviewSectionStatus,
  ReviewSectionStatusEntry,
  ReviewSectionStatusInput,
  ReviewSidebarEntry,
  ReviewUnreviewedController,
  ReviewUnreviewedControllerOptions,
  ReviewUnreviewedControls,
} from './types';

function encodeReviewPath(relativePath: string): string {
  return relativePath
    .split('/')
    .map((segment) =>
      encodeURIComponent(segment).replace(/[!'()*]/g, (ch) =>
        '%' + ch.charCodeAt(0).toString(16).toUpperCase(),
      ),
    )
    .join('/');
}

function formatByteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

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
  const total = Array.isArray(sections) ? sections.length : 0;
  const allReviewed =
    Array.isArray(sections) &&
    sections.length > 0 &&
    sections.every((sec) => sec.status === 'reviewed');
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

function buildStatusBadge(status: string): HTMLSpanElement {
  const badge = document.createElement('span');
  badge.className = `review-status review-status-${status}`;
  badge.textContent = status;
  return badge;
}

function buildRenamedFrom(oldPath: string): HTMLSpanElement {
  const from = document.createElement('span');
  from.className = 'review-renamed-from';
  from.textContent = `from ${oldPath}`;
  return from;
}

function appendBreakablePath(target: HTMLElement, pathText: string): void {
  const segments = pathText.split('/');
  segments.forEach((segment, index) => {
    if (index > 0) {
      target.appendChild(document.createTextNode('/'));
      target.appendChild(document.createElement('wbr'));
    }
    if (segment) {
      target.appendChild(document.createTextNode(segment));
    }
  });
}

function renderSidebarGroup(
  titleText: string,
  entries: ReadonlyArray<ReviewSidebarEntry> | undefined,
  activePath: string,
  snapshotId: string,
  token: string,
): HTMLElement | null {
  if (!entries || entries.length === 0) return null;
  const section = document.createElement('section');
  section.className = 'review-group';
  const heading = document.createElement('h2');
  heading.className = 'review-group-title';
  heading.textContent = titleText;
  section.appendChild(heading);

  const list = document.createElement('ul');
  list.className = 'review-file-list';
  for (const entry of entries) {
    const item = document.createElement('li');
    const link = document.createElement('a');
    link.className = 'review-file-link';
    if (entry.path === activePath) link.classList.add('is-active');
    link.dataset.filePath = entry.path;
    link.href = `/review/view/${encodeReviewPath(entry.path)}?snapshot_id=${encodeURIComponent(snapshotId)}&token=${encodeURIComponent(token)}`;

    const row = document.createElement('div');
    row.className = 'review-file-row';
    const name = document.createElement('span');
    name.className = 'review-file-name';
    appendBreakablePath(name, entry.path);
    row.appendChild(name);
    row.appendChild(buildStatusBadge(entry.status));
    link.appendChild(row);
    if (entry.old_path) link.appendChild(buildRenamedFrom(entry.old_path));

    const badges = document.createElement('div');
    badges.className = 'review-file-subbadges';
    if (entry.section_counts && entry.section_counts.total > 0) {
      const counts = entry.section_counts;
      const rev = document.createElement('span');
      rev.className = 'review-count-badge';
      rev.textContent = `${counts.reviewed}/${counts.total} rev`;
      badges.appendChild(rev);
      if (counts.updated > 0) {
        const upd = document.createElement('span');
        upd.className = 'review-count-badge review-count-updated';
        upd.textContent = `${counts.updated} upd`;
        badges.appendChild(upd);
      }
    }
    if (entry.orphaned_count && entry.orphaned_count > 0) {
      const orph = document.createElement('span');
      orph.className = 'review-count-badge review-count-orphaned';
      orph.textContent = `${entry.orphaned_count} orphaned`;
      badges.appendChild(orph);
    }
    if (badges.childNodes.length > 0) link.appendChild(badges);

    item.appendChild(link);
    list.appendChild(item);
  }
  section.appendChild(list);
  return section;
}

function buildSidebarEmpty(base: string): HTMLParagraphElement {
  const empty = document.createElement('p');
  empty.className = 'review-sidebar-empty';
  empty.textContent = `No changed files relative to ${base}`;
  return empty;
}

function buildDrawerToggleButton(): HTMLButtonElement {
  const toggle = document.createElement('button');
  toggle.type = 'button';
  toggle.className = 'review-mobile-drawer-toggle';
  toggle.dataset.mobileDrawerToggle = '1';
  toggle.setAttribute('aria-expanded', 'false');
  toggle.setAttribute('aria-controls', 'review-sidebar');
  toggle.textContent = 'Files';
  return toggle;
}

function buildEmptyHeaderNodes(): HTMLElement[] {
  const heading = document.createElement('div');
  heading.className = 'review-file-heading';
  heading.appendChild(buildDrawerToggleButton());
  const title = document.createElement('h1');
  title.id = 'review-file-title';
  title.textContent = 'Select a file to review';
  heading.appendChild(title);
  const metaWrap = document.createElement('div');
  metaWrap.className = 'review-file-actions';
  metaWrap.id = 'review-file-meta-wrap';
  return [heading, metaWrap];
}

function buildEmptyDocument(base: string): HTMLDivElement {
  const empty = document.createElement('div');
  empty.className = 'review-empty';
  empty.appendChild(
    document.createTextNode('Select a changed file from the sidebar to inspect it relative to '),
  );
  const code = document.createElement('code');
  code.textContent = base;
  empty.appendChild(code);
  empty.appendChild(document.createTextNode('.'));
  return empty;
}

function buildFileHeaderNodes(data: ReviewFileHeaderData): HTMLElement[] {
  const heading = document.createElement('div');
  heading.className = 'review-file-heading';
  heading.appendChild(buildDrawerToggleButton());
  const title = document.createElement('h1');
  title.id = 'review-file-title';
  title.textContent = data.path;
  heading.appendChild(title);
  if (data.status) {
    heading.appendChild(buildStatusBadge(data.status));
    if (data.old_path) heading.appendChild(buildRenamedFrom(data.old_path));
  }
  const metaWrap = document.createElement('div');
  metaWrap.className = 'review-file-actions';
  metaWrap.id = 'review-file-meta-wrap';
  if (
    data.line_count !== null &&
    data.line_count !== undefined &&
    data.byte_size !== null &&
    data.byte_size !== undefined
  ) {
    const meta = document.createElement('span');
    meta.className = 'review-file-meta';
    meta.textContent = `${data.line_count} lines • ${formatByteSize(data.byte_size)}`;
    metaWrap.appendChild(meta);
  }
  if (data.kind === 'markdown') {
    const markBtn = document.createElement('button');
    markBtn.type = 'button';
    markBtn.className = 'review-mark-file-btn';
    markBtn.dataset.markFileReviewed = '1';
    metaWrap.appendChild(markBtn);
  }
  return [heading, metaWrap];
}

function setActiveSidebarPath(sidebarList: ParentNode | null, activePath: string): void {
  if (!sidebarList) return;
  for (const link of sidebarList.querySelectorAll<HTMLElement>('.review-file-link')) {
    link.classList.toggle('is-active', link.dataset.filePath === activePath);
  }
}

function renderSidebarList(
  sidebarList: HTMLElement | null,
  data: ReviewFilesResponse,
  activePath: string,
  snapshotId: string,
  token: string,
): void {
  if (!sidebarList) return;
  const specs = renderSidebarGroup(
    'Specs & Docs',
    data.specs_and_docs,
    activePath,
    snapshotId,
    token,
  );
  const code = renderSidebarGroup(
    'Code & Tests',
    data.code_and_tests,
    activePath,
    snapshotId,
    token,
  );
  sidebarList.replaceChildren();
  if (!specs && !code) {
    sidebarList.appendChild(buildSidebarEmpty(data.base));
    return;
  }
  if (specs) sidebarList.appendChild(specs);
  if (code) sidebarList.appendChild(code);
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

function buildErrorBanner(
  message: string,
  onDismiss: (banner: HTMLDivElement) => void,
): HTMLDivElement {
  const banner = document.createElement('div');
  banner.className = 'review-banner review-banner-error';
  banner.dataset.bannerKind = 'error';
  const text = document.createElement('span');
  text.textContent = message;
  banner.appendChild(text);
  const dismiss = document.createElement('button');
  dismiss.type = 'button';
  dismiss.className = 'review-banner-btn';
  dismiss.textContent = 'Dismiss';
  dismiss.addEventListener('click', () => onDismiss(banner));
  banner.appendChild(dismiss);
  return banner;
}

function buildBranchBanner(options: ReviewBranchBannerOptions): HTMLDivElement {
  const banner = document.createElement('div');
  banner.className = 'review-banner review-banner-branch';
  banner.dataset.bannerKind = 'branch';
  const copy = document.createElement('span');
  copy.textContent = `Branch changed from ${options.activeBranch} to ${options.pendingBranch} — reload to switch context`;
  banner.appendChild(copy);
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-banner-btn review-banner-btn-primary';
  btn.textContent = 'Switch Review Context';
  btn.addEventListener('click', options.onSwitch);
  banner.appendChild(btn);
  if (options.branchError) {
    const err = document.createElement('p');
    err.className = 'review-banner-inline-error';
    err.textContent = options.branchError;
    banner.appendChild(err);
  }
  return banner;
}

function buildUpdateBanner(pendingUpdate: ReviewPendingUpdate, onApply: () => void): HTMLDivElement {
  const banner = document.createElement('div');
  banner.className = 'review-banner review-banner-update';
  banner.dataset.bannerKind = 'update';
  const filesCount = pendingUpdate.changed_file_count;
  const secCount = pendingUpdate.updated_section_count;
  const filesLabel = `${filesCount} ${filesCount === 1 ? 'file' : 'files'}`;
  const secLabel = `${secCount} ${secCount === 1 ? 'section' : 'sections'}`;
  const copy = document.createElement('span');
  if (filesCount === 0 && secCount === 0) {
    copy.textContent = pendingUpdate.head_changed
      ? `New commit ${pendingUpdate.short_head} (base comparison updated)`
      : 'Base comparison updated';
  } else {
    copy.textContent = pendingUpdate.head_changed
      ? `New commit ${pendingUpdate.short_head} (${filesLabel}, ${secLabel} updated)`
      : `Worktree updated (${filesLabel}, ${secLabel} updated)`;
  }
  banner.appendChild(copy);
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-banner-btn review-banner-btn-primary';
  btn.textContent = 'Apply & Stay Here';
  btn.addEventListener('click', onApply);
  banner.appendChild(btn);
  return banner;
}

function findNextSectionTarget(
  root: ParentNode | null,
  predicate: (sectionEl: HTMLElement) => boolean,
  lastKey: string,
  stickyOffset: number,
  preferFirst?: boolean,
): HTMLElement | null {
  if (!root) return null;
  const allSections = Array.from(root.querySelectorAll<HTMLElement>('section.review-section'));
  const targets = allSections.filter(predicate);
  if (targets.length === 0) return null;
  if (lastKey) {
    const lastIdx = allSections.findIndex((sec) => sec.dataset.sectionKey === lastKey);
    if (lastIdx >= 0) {
      for (let idx = lastIdx + 1; idx < allSections.length; idx += 1) {
        if (predicate(allSections[idx])) return allSections[idx];
      }
      return targets[0];
    }
  }
  if (preferFirst || window.scrollY <= 1) return targets[0];
  return targets.find((sec) => sec.getBoundingClientRect().top > stickyOffset - 1) || targets[0];
}

function scrollToSectionTarget(
  target: HTMLElement | null,
  stickyOffset: number,
  beginProgrammaticScroll?: ((durationMs?: number) => void) | null,
): void {
  if (!target) return;
  if (typeof beginProgrammaticScroll === 'function') {
    beginProgrammaticScroll(500);
  }
  const targetTop = Math.max(0, window.scrollY + target.getBoundingClientRect().top - stickyOffset);
  window.scrollTo({ top: targetTop, behavior: 'auto' });
  if (!target.hasAttribute('tabindex')) {
    target.setAttribute('tabindex', '-1');
  }
  if (typeof target.focus === 'function') {
    target.focus({ preventScroll: true });
  }
}

function buildUnreviewedControls(
  onToggle?: () => void,
  onNext?: () => void,
): ReviewUnreviewedControls {
  const toggleBtn = document.createElement('button');
  toggleBtn.type = 'button';
  toggleBtn.className = 'review-comment-btn review-unreviewed-only-btn';
  toggleBtn.dataset.unreviewedOnlyToggle = '1';
  toggleBtn.textContent = 'Unreviewed Only';
  toggleBtn.addEventListener('click', () => {
    if (typeof onToggle === 'function') onToggle();
  });

  const nextBtn = document.createElement('button');
  nextBtn.type = 'button';
  nextBtn.className = 'review-comment-btn review-next-unreviewed-btn';
  nextBtn.dataset.nextUnreviewedBtn = '1';
  nextBtn.textContent = 'Next Unreviewed';
  nextBtn.addEventListener('click', () => {
    if (typeof onNext === 'function') onNext();
  });

  return { toggleBtn, nextBtn };
}

function buildUnreviewedEmptyNotice(message: string, onShowAll?: () => void): HTMLDivElement {
  const notice = document.createElement('div');
  notice.className = 'review-notice review-unreviewed-empty';
  notice.setAttribute('role', 'status');
  notice.dataset.unreviewedEmpty = '1';
  const text = document.createElement('p');
  text.textContent = message;
  notice.appendChild(text);
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-comment-btn';
  btn.dataset.showAllSectionsBtn = '1';
  btn.textContent = 'Show All Sections';
  btn.addEventListener('click', () => {
    if (typeof onShowAll === 'function') onShowAll();
  });
  notice.appendChild(btn);
  return notice;
}

function createUnreviewedController(
  options?: ReviewUnreviewedControllerOptions,
): ReviewUnreviewedController {
  const opts = options || {};
  const docRoot = opts.docRoot || null;
  const hasActiveMarkdown =
    typeof opts.hasActiveMarkdown === 'function' ? opts.hasActiveMarkdown : () => false;
  const readStickyOffset =
    typeof opts.readStickyOffset === 'function' ? opts.readStickyOffset : () => 96;
  const beginProgrammaticScroll =
    typeof opts.beginProgrammaticScroll === 'function' ? opts.beginProgrammaticScroll : null;
  const syncStickyOffset =
    typeof opts.syncStickyOffset === 'function' ? opts.syncStickyOffset : null;
  const clearChangedOnly =
    typeof opts.clearChangedOnly === 'function' ? opts.clearChangedOnly : null;

  let unreviewedOnly = false;
  let lastUnreviewedKey = '';

  function isSectionHiddenByChangedOnly(sectionEl: HTMLElement): boolean {
    return Boolean(
      docRoot &&
        docRoot.classList.contains('is-changed-only') &&
        sectionEl.dataset.baseStatus === 'unchanged',
    );
  }

  function isVisibleUnreviewedSection(sectionEl: HTMLElement): boolean {
    return (
      sectionEl.dataset.sectionState !== 'reviewed' && !isSectionHiddenByChangedOnly(sectionEl)
    );
  }

  function visibleUnreviewedSections(): HTMLElement[] {
    if (!docRoot) return [];
    return Array.from(docRoot.querySelectorAll<HTMLElement>('section.review-section')).filter(
      isVisibleUnreviewedSection,
    );
  }

  function syncControls(): void {
    const metaWrap = document.getElementById('review-file-meta-wrap');
    const hasSections = Boolean(
      hasActiveMarkdown() && docRoot && docRoot.querySelector('section.review-section'),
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

    if (!docRoot) return;
    docRoot.classList.toggle('is-unreviewed-only', unreviewedOnly);
    const visibleRemaining = visibleUnreviewedSections();

    if (metaWrap) {
      const anchor = metaWrap.querySelector('[data-mark-file-reviewed]') || null;
      let toggleBtn = metaWrap.querySelector<HTMLButtonElement>('[data-unreviewed-only-toggle]');
      let nextBtn = metaWrap.querySelector<HTMLButtonElement>('[data-next-unreviewed-btn]');
      if (!toggleBtn || !nextBtn) {
        const built = buildUnreviewedControls(
          () => setUnreviewedOnly(!unreviewedOnly),
          jumpToNextUnreviewed,
        );
        if (!toggleBtn) {
          toggleBtn = built.toggleBtn;
          metaWrap.insertBefore(toggleBtn, anchor);
        }
        if (!nextBtn) {
          nextBtn = built.nextBtn;
          metaWrap.insertBefore(nextBtn, anchor);
        }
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
        docRoot.insertBefore(buildUnreviewedEmptyNotice(message, showAllSections), insertBefore);
      }
    } else if (existingNotice) {
      existingNotice.remove();
    }
  }

  function setUnreviewedOnly(nextValue: boolean): void {
    unreviewedOnly = Boolean(nextValue);
    lastUnreviewedKey = '';
    syncControls();
    if (syncStickyOffset) syncStickyOffset();
  }

  function showAllSections(): void {
    unreviewedOnly = false;
    lastUnreviewedKey = '';
    if (docRoot && docRoot.classList.contains('is-changed-only') && clearChangedOnly) {
      clearChangedOnly();
      return;
    }
    syncControls();
    if (syncStickyOffset) syncStickyOffset();
  }

  function jumpToNextUnreviewed(): void {
    const stickyOffset = readStickyOffset();
    const target = findNextSectionTarget(
      docRoot,
      isVisibleUnreviewedSection,
      lastUnreviewedKey,
      stickyOffset,
    );
    if (!target) return;
    lastUnreviewedKey = target.dataset.sectionKey || '';
    scrollToSectionTarget(target, stickyOffset, beginProgrammaticScroll);
  }

  function revealFragmentIfReviewedHidden(root: ParentNode | null, hash: string): void {
    if (!unreviewedOnly || !root || !hash || /^#L\d+/.test(hash)) return;
    let id: string;
    try {
      id = decodeURIComponent(hash.slice(1));
    } catch {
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

  function reset(): void {
    unreviewedOnly = false;
    lastUnreviewedKey = '';
  }

  return {
    syncControls,
    setUnreviewedOnly,
    showAllSections,
    jumpToNextUnreviewed,
    revealFragmentIfReviewedHidden,
    reset,
  };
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
