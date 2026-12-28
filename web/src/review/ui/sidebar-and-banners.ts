import type {
  ReviewBranchBannerOptions,
  ReviewFileHeaderData,
  ReviewFilesResponse,
  ReviewPendingUpdate,
  ReviewSidebarEntry,
} from '../types';

export function encodeReviewPath(relativePath: string): string {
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

export function buildEmptyHeaderNodes(): HTMLElement[] {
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

export function buildEmptyDocument(base: string): HTMLDivElement {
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

export function buildFileHeaderNodes(data: ReviewFileHeaderData): HTMLElement[] {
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

export function setActiveSidebarPath(sidebarList: ParentNode | null, activePath: string): void {
  if (!sidebarList) return;
  for (const link of sidebarList.querySelectorAll<HTMLElement>('.review-file-link')) {
    link.classList.toggle('is-active', link.dataset.filePath === activePath);
  }
}

export function renderSidebarList(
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

export function buildErrorBanner(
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

export function buildBranchBanner(options: ReviewBranchBannerOptions): HTMLDivElement {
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

export function buildUpdateBanner(
  pendingUpdate: ReviewPendingUpdate,
  onApply: () => void,
): HTMLDivElement {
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
