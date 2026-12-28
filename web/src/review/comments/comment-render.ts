import type { ReviewComment, ReviewCommentAnchor, ReviewDraftEditorEntry } from '../types';
import { commentAnchorPath, sectionKeyIdFromAnchor } from './comment-api';
import { buildCommentCard, buildEditorForm, type CommentCardContext } from './comment-cards';

interface LineCommentBucket {
  comments: ReviewComment[];
  editors: ReviewDraftEditorEntry[];
}

export interface CommentRenderContext extends CommentCardContext {
  showResolvedByPath: Set<string>;
}

function clearRenderedCommentNodes(root: ParentNode): void {
  const selector =
    '.review-section-comments, .review-file-comments, .review-orphaned-panel, .review-resolved-panel, .review-line-comments-row';
  for (const node of root.querySelectorAll(selector)) {
    node.remove();
  }
}

function matchingNewDraftEditors(
  openDraftEditors: Map<string, ReviewDraftEditorEntry>,
  activePath: string,
  kind: ReviewCommentAnchor['kind'],
  predicate?: (entry: ReviewDraftEditorEntry) => boolean,
): ReviewDraftEditorEntry[] {
  return Array.from(openDraftEditors.values()).filter(
    (entry) =>
      !entry.commentId &&
      entry.path === activePath &&
      entry.anchor !== null &&
      entry.anchor.kind === kind &&
      (!predicate || predicate(entry)),
  );
}

function renderFileComments(
  ctx: CommentRenderContext,
  root: ParentNode,
  activePath: string,
  activeComments: ReviewComment[],
): void {
  const openNewFileEditors = matchingNewDraftEditors(ctx.openDraftEditors, activePath, 'file');
  const fileComments = activeComments.filter((comment) => comment.anchor.kind === 'file');
  if (fileComments.length === 0 && openNewFileEditors.length === 0) return;

  const container = document.createElement('div');
  container.className = 'review-file-comments';
  for (const comment of fileComments) {
    container.appendChild(buildCommentCard(ctx, comment));
  }
  for (const entry of openNewFileEditors) {
    container.appendChild(buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender }));
  }
  root.insertBefore(container, root.firstChild);
}

function renderSectionComments(
  ctx: CommentRenderContext,
  root: ParentNode,
  activePath: string,
  activeComments: ReviewComment[],
): void {
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    const rawKey = sectionEl.dataset.sectionKey;
    const matching = activeComments.filter(
      (comment) =>
        comment.anchor.kind === 'section' && sectionKeyIdFromAnchor(comment.anchor) === rawKey,
    );
    const matchingEditors = matchingNewDraftEditors(
      ctx.openDraftEditors,
      activePath,
      'section',
      (entry) => sectionKeyIdFromAnchor(entry.anchor) === rawKey,
    );
    if (matching.length === 0 && matchingEditors.length === 0) continue;

    const container = document.createElement('div');
    container.className = 'review-section-comments';
    for (const comment of matching) {
      container.appendChild(buildCommentCard(ctx, comment));
    }
    for (const entry of matchingEditors) {
      container.appendChild(
        buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender }),
      );
    }
    const footer = sectionEl.querySelector('.review-section-footer');
    if (footer && footer.nextSibling) {
      sectionEl.insertBefore(container, footer.nextSibling);
    } else {
      sectionEl.appendChild(container);
    }
  }
}

function renderLineComments(
  ctx: CommentRenderContext,
  root: ParentNode,
  activePath: string,
  activeComments: ReviewComment[],
): void {
  for (const tbody of root.querySelectorAll('.source-table tbody')) {
    const byEndLine = new Map<number, LineCommentBucket>();
    const bucketFor = (lineNo: number): LineCommentBucket => {
      let bucket = byEndLine.get(lineNo);
      if (!bucket) {
        bucket = { comments: [], editors: [] };
        byEndLine.set(lineNo, bucket);
      }
      return bucket;
    };
    for (const comment of activeComments) {
      if (comment.anchor.kind !== 'lines') continue;
      bucketFor(comment.anchor.end_line).comments.push(comment);
    }
    for (const entry of matchingNewDraftEditors(ctx.openDraftEditors, activePath, 'lines')) {
      if (entry.anchor && entry.anchor.kind === 'lines') {
        bucketFor(entry.anchor.end_line).editors.push(entry);
      }
    }
    const lineNumbers = Array.from(byEndLine.keys()).sort((a, b) => a - b);
    for (const lineNo of lineNumbers) {
      const row = tbody.querySelector<HTMLTableRowElement>(`tr[data-commentable-line="${lineNo}"]`);
      if (!row || !row.parentNode) continue;
      const bucket = byEndLine.get(lineNo);
      if (!bucket) continue;
      const tr = document.createElement('tr');
      tr.className = 'review-line-comments-row';
      const td = document.createElement('td');
      td.colSpan = Math.max(1, row.cells ? row.cells.length : 2);
      for (const comment of bucket.comments) {
        td.appendChild(buildCommentCard(ctx, comment));
      }
      for (const entry of bucket.editors) {
        td.appendChild(buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender }));
      }
      tr.appendChild(td);
      row.parentNode.insertBefore(tr, row.nextSibling);
    }
  }
}

function renderOrphanedComments(
  ctx: CommentRenderContext,
  root: ParentNode,
  orphanedComments: ReviewComment[],
): void {
  if (orphanedComments.length === 0) return;
  const panel = document.createElement('section');
  panel.className = 'review-orphaned-panel';
  const heading = document.createElement('h2');
  heading.className = 'review-orphaned-title';
  heading.textContent = `Orphaned Comments (${orphanedComments.length})`;
  panel.appendChild(heading);
  for (const comment of orphanedComments) {
    panel.appendChild(buildCommentCard(ctx, comment));
  }
  root.appendChild(panel);
}

function renderResolvedComments(
  ctx: CommentRenderContext,
  root: ParentNode,
  activePath: string,
  resolvedComments: ReviewComment[],
): void {
  if (resolvedComments.length === 0) {
    ctx.showResolvedByPath.delete(activePath);
    return;
  }
  const panel = document.createElement('section');
  panel.className = 'review-resolved-panel';
  panel.dataset.resolvedPanel = '1';

  const isOpen = ctx.showResolvedByPath.has(activePath);
  const toggleBtn = document.createElement('button');
  toggleBtn.type = 'button';
  toggleBtn.className = 'review-resolved-toggle';
  toggleBtn.dataset.showResolvedToggle = '1';
  toggleBtn.setAttribute('aria-expanded', isOpen ? 'true' : 'false');
  toggleBtn.textContent = `Show Resolved (${resolvedComments.length})`;

  const list = document.createElement('div');
  list.className = 'review-resolved-list';
  list.dataset.resolvedList = '1';
  list.hidden = !isOpen;
  for (const comment of resolvedComments) {
    list.appendChild(buildCommentCard(ctx, comment));
  }

  toggleBtn.addEventListener('click', () => {
    const nextOpen = !ctx.showResolvedByPath.has(activePath);
    if (nextOpen) {
      ctx.showResolvedByPath.add(activePath);
    } else {
      ctx.showResolvedByPath.delete(activePath);
    }
    toggleBtn.setAttribute('aria-expanded', nextOpen ? 'true' : 'false');
    list.hidden = !nextOpen;
  });

  panel.appendChild(toggleBtn);
  panel.appendChild(list);
  root.appendChild(panel);
}

export function renderActiveComments(
  ctx: CommentRenderContext,
  allComments: ReviewComment[],
  root: ParentNode | null,
): void {
  const bridge = ctx.getBridge();
  if (!root || !bridge) return;
  clearRenderedCommentNodes(root);
  const activePath = bridge.getActivePath();
  if (!activePath) return;

  const pathComments = allComments.filter((comment) => commentAnchorPath(comment) === activePath);
  const unresolvedComments = pathComments.filter((comment) => !comment.resolved);
  const resolvedComments = pathComments.filter((comment) => Boolean(comment.resolved));
  const activeComments = unresolvedComments.filter((comment) => !comment.orphaned);
  const orphanedComments = unresolvedComments.filter((comment) => Boolean(comment.orphaned));

  renderFileComments(ctx, root, activePath, activeComments);
  renderSectionComments(ctx, root, activePath, activeComments);
  renderLineComments(ctx, root, activePath, activeComments);
  renderOrphanedComments(ctx, root, orphanedComments);
  renderResolvedComments(ctx, root, activePath, resolvedComments);
}
