import type {
  ReviewBaseComparison,
  ReviewDiffHunk,
  ReviewRemovedSection,
  ReviewUnavailableComparison,
} from '../types';

interface ComparisonSummary {
  addedCount: number;
  modifiedCount: number;
  removedCount: number;
  activeChangedCount: number;
  totalDiffCount: number;
}

interface AppendHunkOptions {
  commentable?: boolean;
}

export function readEmbeddedComparison(): ReviewBaseComparison | null {
  const el = document.getElementById('review-base-comparison');
  if (!el) return null;
  const raw = (el.textContent || '').trim();
  if (!raw || raw === 'null') return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    return parsed && typeof parsed === 'object' ? (parsed as ReviewBaseComparison) : null;
  } catch {
    return null;
  }
}

export function summarizeComparison(comparison: ReviewBaseComparison | null): ComparisonSummary {
  let addedCount = 0;
  let modifiedCount = 0;
  if (comparison && comparison.kind === 'markdown' && comparison.sections) {
    for (const sec of Object.values(comparison.sections)) {
      if (!sec) continue;
      if (sec.base_status === 'added') addedCount += 1;
      else if (sec.base_status === 'modified') modifiedCount += 1;
    }
  }
  const removedCount =
    comparison && comparison.kind === 'markdown' && Array.isArray(comparison.removed_sections)
      ? comparison.removed_sections.length
      : 0;
  const activeChangedCount = addedCount + modifiedCount;
  return {
    addedCount,
    modifiedCount,
    removedCount,
    activeChangedCount,
    totalDiffCount: activeChangedCount + removedCount,
  };
}

export function clearDiffArtifacts(root: HTMLElement | null): void {
  if (!root) return;
  for (const node of root.querySelectorAll(
    '.review-base-diff-unavailable, .review-removed-sections, .review-base-badge, [data-section-diff-toggle], .review-section-diff-view',
  )) {
    node.remove();
  }
  for (const body of root.querySelectorAll<HTMLElement>('.review-section-body')) {
    body.hidden = false;
  }
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    delete sectionEl.dataset.baseStatus;
    delete sectionEl.dataset.diffMode;
  }
}

export function buildUnavailableNotice(comparison: ReviewUnavailableComparison): HTMLDivElement {
  const notice = document.createElement('div');
  notice.className = 'review-notice review-base-diff-unavailable';
  notice.setAttribute('role', 'status');
  notice.dataset.baseDiffUnavailable = '1';
  if (comparison.reason) notice.dataset.unavailableReason = comparison.reason;

  const title = document.createElement('strong');
  title.className = 'review-base-diff-unavailable-title';
  title.textContent = 'Base diff unavailable';
  notice.appendChild(title);

  if (comparison.message && comparison.message !== 'Base diff unavailable') {
    const detail = document.createElement('p');
    detail.textContent = comparison.message;
    notice.appendChild(detail);
  }
  return notice;
}

export function buildBaseBadge(status: string): HTMLSpanElement {
  const badge = document.createElement('span');
  badge.className = `review-base-badge review-base-badge-${status}`;
  badge.dataset.baseBadge = status;
  badge.textContent = status === 'added' ? 'Added vs base' : 'Changed vs base';
  return badge;
}

function linePrefixForKind(kind: string): string {
  if (kind === 'added') return '+';
  if (kind === 'removed') return '-';
  return ' ';
}

function appendUnifiedHunkRows(
  tbody: HTMLTableSectionElement,
  hunks: ReadonlyArray<ReviewDiffHunk> | undefined,
  options?: AppendHunkOptions,
): Set<number> | null {
  const commentable = Boolean(options && options.commentable);
  const diffLineSet = commentable ? new Set<number>() : null;
  for (const hunk of Array.isArray(hunks) ? hunks : []) {
    const headerRow = document.createElement('tr');
    headerRow.className = 'review-diff-hunk-row';
    const headerCell = document.createElement('td');
    headerCell.colSpan = 3;
    headerCell.className = 'review-diff-hunk-header';
    headerCell.textContent = `@@ -${hunk.old_start},${hunk.old_count} +${hunk.new_start},${hunk.new_count} @@`;
    headerRow.appendChild(headerCell);
    tbody.appendChild(headerRow);

    const lines = Array.isArray(hunk.lines) ? hunk.lines : [];
    for (const line of lines) {
      const kind = line.kind || 'context';
      const tr = document.createElement('tr');
      tr.className = `review-diff-line review-diff-line-${kind}`;

      const oldNum = document.createElement('td');
      oldNum.className = 'review-diff-old-num';
      oldNum.textContent =
        line.old_line !== null && line.old_line !== undefined ? String(line.old_line) : '';

      const newNum = document.createElement('td');
      newNum.className = 'review-diff-new-num';
      const hasNewLine = line.new_line !== null && line.new_line !== undefined;
      if (commentable && kind !== 'removed' && hasNewLine) {
        const lineStr = String(line.new_line);
        const parsedLine = Number.parseInt(lineStr, 10);
        tr.id = `L${lineStr}`;
        tr.dataset.commentableLine = lineStr;
        if (diffLineSet && Number.isFinite(parsedLine) && parsedLine >= 1) {
          diffLineSet.add(parsedLine);
        }
        newNum.className = 'review-diff-new-num line-num';
        const anchor = document.createElement('a');
        anchor.href = `#L${lineStr}`;
        anchor.textContent = lineStr;
        newNum.appendChild(anchor);
      } else if (!commentable) {
        newNum.textContent = hasNewLine ? String(line.new_line) : '';
      }

      const code = document.createElement('td');
      code.className = 'review-diff-code';
      code.textContent = `${linePrefixForKind(kind)}${line.text || ''}`;

      tr.appendChild(oldNum);
      tr.appendChild(newNum);
      tr.appendChild(code);
      tbody.appendChild(tr);
    }
  }
  return diffLineSet;
}

export function buildUnifiedDiffTable(
  hunks: ReadonlyArray<ReviewDiffHunk> | undefined,
): HTMLDivElement {
  const wrap = document.createElement('div');
  wrap.className = 'review-diff-container';
  const table = document.createElement('table');
  table.className = 'review-diff-table';
  const tbody = document.createElement('tbody');

  if (!Array.isArray(hunks) || hunks.length === 0) {
    const emptyRow = document.createElement('tr');
    const emptyCell = document.createElement('td');
    emptyCell.colSpan = 3;
    emptyCell.className = 'review-diff-empty';
    emptyCell.textContent = 'No textual diff hunks.';
    emptyRow.appendChild(emptyCell);
    tbody.appendChild(emptyRow);
  } else {
    appendUnifiedHunkRows(tbody, hunks, { commentable: false });
  }

  table.appendChild(tbody);
  wrap.appendChild(table);
  return wrap;
}

export function buildRemovedSectionsDisclosure(
  removedSections: ReadonlyArray<ReviewRemovedSection>,
): HTMLDetailsElement {
  const details = document.createElement('details');
  details.className = 'review-removed-sections';
  details.dataset.removedSections = '1';
  details.dataset.detailsKey = 'review-removed-sections';

  const summary = document.createElement('summary');
  summary.className = 'review-removed-sections-summary';
  summary.textContent = `Removed sections from base (${removedSections.length})`;
  details.appendChild(summary);

  const list = document.createElement('div');
  list.className = 'review-removed-sections-list';
  for (const removed of removedSections) {
    const item = document.createElement('article');
    item.className = 'review-removed-section-item';

    const heading = document.createElement('h3');
    heading.className = 'review-removed-section-title';
    const pathParts = Array.isArray(removed.heading_path) ? removed.heading_path : [];
    const baseTitle =
      pathParts.length > 0 ? pathParts.join(' > ') : removed.title || 'Preamble';
    heading.textContent =
      removed.occurrence > 0 ? `${baseTitle} (#${removed.occurrence + 1})` : baseTitle;
    item.appendChild(heading);

    const pre = document.createElement('pre');
    pre.className = 'review-removed-section-markdown';
    pre.textContent = removed.markdown || '';
    item.appendChild(pre);

    list.appendChild(item);
  }
  details.appendChild(list);
  return details;
}

export function removeHeaderControls(metaWrap: Element | null): void {
  if (!metaWrap) return;
  for (const node of metaWrap.querySelectorAll(
    '[data-changed-only-toggle], [data-next-changed-btn], [data-source-view-controls]',
  )) {
    node.remove();
  }
}

export function tagFullSourceRows(
  fullTable: HTMLTableElement,
  changedLineSet: Set<number> | null,
): number {
  let maxLine = 0;
  for (const row of fullTable.querySelectorAll<HTMLTableRowElement>('tbody tr.source-line[id^="L"]')) {
    const lineStr = row.id.slice(1);
    const parsed = Number.parseInt(lineStr, 10);
    if (!Number.isFinite(parsed) || parsed < 1) continue;
    row.dataset.commentableLine = lineStr;
    if (changedLineSet && changedLineSet.has(parsed)) {
      row.dataset.lineChanged = '1';
      row.classList.add('source-line-changed');
    }
    if (parsed > maxLine) maxLine = parsed;
  }
  return maxLine;
}

export function buildSourceDiffTable(hunks: ReadonlyArray<ReviewDiffHunk> | undefined): {
  table: HTMLTableElement;
  diffLineSet: Set<number> | null;
} {
  const table = document.createElement('table');
  table.className = 'source-table review-diff-table review-source-diff-table';
  table.dataset.sourceViewMode = 'diff';
  const tbody = document.createElement('tbody');
  const diffLineSet = appendUnifiedHunkRows(tbody, hunks, { commentable: true });
  table.appendChild(tbody);
  return { table, diffLineSet };
}

export function clearTargetedRows(table: HTMLTableElement | null): void {
  if (!table) return;
  for (const row of table.querySelectorAll('tr.source-line-targeted')) {
    row.classList.remove('source-line-targeted');
  }
}
