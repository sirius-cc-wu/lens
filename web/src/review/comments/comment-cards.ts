import type {
  ReviewComment,
  ReviewCommentSeverity,
  ReviewDraftEditorEntry,
  ReviewDraftEditorInitialConfig,
} from '../types';
import {
  commentAnchorPath,
  createDraft,
  deleteDraft,
  draftKeyForEdit,
  formatAnchorSummary,
  publishDraft,
  setCommentResolved,
  updateDraft,
  type CommentMutationDeps,
} from './comment-api';

interface EditorFormHandlers {
  onClose?: () => void;
}

export interface CommentCardContext extends CommentMutationDeps {
  openDraftEditors: Map<string, ReviewDraftEditorEntry>;
  onRerender: () => void;
  onRefresh: () => Promise<void>;
}

const SEVERITIES: ReadonlyArray<ReviewCommentSeverity> = ['Blocker', 'Question', 'Nit'];

export function buildEditorForm(
  ctx: CommentCardContext,
  draftKey: string,
  initialConfig: ReviewDraftEditorInitialConfig,
  handlers?: EditorFormHandlers,
): HTMLFormElement {
  const existing = ctx.openDraftEditors.get(draftKey);
  const entry: ReviewDraftEditorEntry = existing || {
    draftKey,
    severity: initialConfig.severity || 'Question',
    body: initialConfig.body || '',
    anchor: initialConfig.anchor || null,
    commentId: initialConfig.commentId || null,
    path: initialConfig.path || '',
  };
  ctx.openDraftEditors.set(draftKey, entry);

  const form = document.createElement('form');
  form.className = 'review-comment-form';
  form.dataset.commentForm = draftKey;

  const topRow = document.createElement('div');
  topRow.className = 'review-comment-form-top';

  const label = document.createElement('span');
  label.className = 'review-comment-form-label';
  label.textContent = entry.commentId
    ? 'Edit Draft Comment'
    : `New Comment (${formatAnchorSummary(entry.anchor)})`;
  topRow.appendChild(label);

  const select = document.createElement('select');
  select.className = 'review-severity-select';
  select.dataset.severitySelect = draftKey;
  select.setAttribute('aria-label', 'Comment severity');
  for (const severity of SEVERITIES) {
    const option = document.createElement('option');
    option.value = severity;
    option.textContent = severity;
    if (severity === entry.severity) option.selected = true;
    select.appendChild(option);
  }
  select.addEventListener('change', () => {
    entry.severity = select.value;
  });
  topRow.appendChild(select);
  form.appendChild(topRow);

  const textarea = document.createElement('textarea');
  textarea.className = 'review-comment-textarea';
  textarea.dataset.draftKey = draftKey;
  textarea.rows = 3;
  textarea.placeholder = 'Write a review comment...';
  textarea.value = entry.body;
  textarea.addEventListener('input', () => {
    entry.body = textarea.value;
  });
  form.appendChild(textarea);

  const actions = document.createElement('div');
  actions.className = 'review-comment-form-actions';

  const activeBridge = ctx.getBridge();
  const saveBtn = document.createElement('button');
  saveBtn.type = 'submit';
  saveBtn.className = 'review-comment-btn review-comment-btn-primary';
  saveBtn.dataset.commentWriteControl = '1';
  saveBtn.textContent = 'Save Draft';
  saveBtn.disabled = activeBridge ? activeBridge.getBranchFrozen() : false;
  actions.appendChild(saveBtn);

  const cancelBtn = document.createElement('button');
  cancelBtn.type = 'button';
  cancelBtn.className = 'review-comment-btn';
  cancelBtn.textContent = 'Cancel';
  cancelBtn.addEventListener('click', () => {
    ctx.openDraftEditors.delete(draftKey);
    if (handlers && handlers.onClose) handlers.onClose();
  });
  actions.appendChild(cancelBtn);
  form.appendChild(actions);

  form.addEventListener('submit', async (event: SubmitEvent) => {
    event.preventDefault();
    const bridge = ctx.getBridge();
    if (!bridge || bridge.getBranchFrozen()) return;
    const trimmed = textarea.value.trim();
    if (!trimmed) {
      bridge.showTransientError('Comment body cannot be empty.');
      return;
    }
    saveBtn.disabled = true;
    const ok = entry.commentId
      ? await updateDraft(ctx, entry.commentId, trimmed, select.value)
      : await createDraft(ctx, entry.anchor, select.value, trimmed);
    if (ok) {
      ctx.openDraftEditors.delete(draftKey);
      await ctx.onRefresh();
    } else {
      saveBtn.disabled = bridge.getBranchFrozen();
    }
  });

  return form;
}

function buildCommentMeta(comment: ReviewComment): HTMLDivElement {
  const meta = document.createElement('div');
  meta.className = 'review-comment-meta';

  const severityBadge = document.createElement('span');
  severityBadge.className = `review-severity-badge review-severity-${comment.severity.toLowerCase()}`;
  severityBadge.textContent = comment.severity;
  meta.appendChild(severityBadge);

  const stateBadge = document.createElement('span');
  stateBadge.className = `review-comment-state review-comment-state-${comment.state}`;
  stateBadge.textContent = comment.state;
  meta.appendChild(stateBadge);

  if (comment.resolved) {
    const resolvedBadge = document.createElement('span');
    resolvedBadge.className = 'review-comment-state review-comment-state-resolved';
    resolvedBadge.textContent = 'resolved';
    meta.appendChild(resolvedBadge);
  }

  if (comment.orphaned) {
    const orphanBadge = document.createElement('span');
    orphanBadge.className = 'review-comment-orphaned-badge';
    orphanBadge.textContent = 'orphaned';
    meta.appendChild(orphanBadge);
  }

  const anchorBadge = document.createElement('span');
  anchorBadge.className = 'review-comment-anchor';
  anchorBadge.textContent = formatAnchorSummary(comment.anchor);
  meta.appendChild(anchorBadge);

  if (comment.snapshot_sha) {
    const sha = document.createElement('code');
    sha.className = 'review-comment-sha';
    sha.textContent = comment.snapshot_sha.slice(0, 7);
    meta.appendChild(sha);
  }

  return meta;
}

function buildDraftActions(
  ctx: CommentCardContext,
  comment: ReviewComment,
  editKey: string,
): HTMLDivElement {
  const actions = document.createElement('div');
  actions.className = 'review-comment-actions';
  const activeBridge = ctx.getBridge();
  const frozen = activeBridge ? activeBridge.getBranchFrozen() : false;

  const editBtn = document.createElement('button');
  editBtn.type = 'button';
  editBtn.className = 'review-comment-btn';
  editBtn.dataset.commentWriteControl = '1';
  editBtn.textContent = 'Edit';
  editBtn.disabled = frozen;
  editBtn.addEventListener('click', () => {
    ctx.openDraftEditors.set(editKey, {
      draftKey: editKey,
      commentId: comment.id,
      path: commentAnchorPath(comment),
      anchor: comment.anchor,
      severity: comment.severity,
      body: comment.body,
    });
    ctx.onRerender();
  });
  actions.appendChild(editBtn);

  const deleteBtn = document.createElement('button');
  deleteBtn.type = 'button';
  deleteBtn.className = 'review-comment-btn';
  deleteBtn.dataset.commentWriteControl = '1';
  deleteBtn.textContent = 'Delete';
  deleteBtn.disabled = frozen;
  deleteBtn.addEventListener('click', async () => {
    const bridge = ctx.getBridge();
    if (!bridge || bridge.getBranchFrozen()) return;
    const ok = await deleteDraft(ctx, comment.id);
    if (ok) {
      ctx.openDraftEditors.delete(editKey);
      await ctx.onRefresh();
    }
  });
  actions.appendChild(deleteBtn);

  const publishBtn = document.createElement('button');
  publishBtn.type = 'button';
  publishBtn.className = 'review-comment-btn review-comment-btn-primary';
  publishBtn.dataset.commentWriteControl = '1';
  publishBtn.textContent = 'Publish for Agent';
  publishBtn.disabled = frozen;
  publishBtn.addEventListener('click', async () => {
    const bridge = ctx.getBridge();
    if (!bridge || bridge.getBranchFrozen()) return;
    const ok = await publishDraft(ctx, comment.id);
    if (ok) {
      await ctx.onRefresh();
    }
  });
  actions.appendChild(publishBtn);

  return actions;
}

function buildPublishedActions(ctx: CommentCardContext, comment: ReviewComment): HTMLDivElement {
  const actions = document.createElement('div');
  actions.className = 'review-comment-actions';
  const activeBridge = ctx.getBridge();
  const frozen = activeBridge ? activeBridge.getBranchFrozen() : false;
  const isResolved = Boolean(comment.resolved);

  const toggleBtn = document.createElement('button');
  toggleBtn.type = 'button';
  toggleBtn.className = 'review-comment-btn';
  toggleBtn.dataset.commentWriteControl = '1';
  toggleBtn.dataset.resolveToggle = isResolved ? 'reopen' : 'resolve';
  toggleBtn.textContent = isResolved ? 'Reopen' : 'Resolve';
  toggleBtn.disabled = frozen;
  toggleBtn.addEventListener('click', async () => {
    const bridge = ctx.getBridge();
    if (!bridge || bridge.getBranchFrozen()) return;
    toggleBtn.disabled = true;
    const ok = await setCommentResolved(ctx, comment.id, !isResolved);
    if (ok) {
      await ctx.onRefresh();
    } else {
      toggleBtn.disabled = bridge.getBranchFrozen();
    }
  });
  actions.appendChild(toggleBtn);
  return actions;
}

export function buildCommentCard(ctx: CommentCardContext, comment: ReviewComment): HTMLElement {
  const editKey = draftKeyForEdit(comment.id);
  if (comment.state === 'draft' && ctx.openDraftEditors.has(editKey)) {
    const wrap = document.createElement('div');
    wrap.className = 'review-comment-card review-comment-editing';
    wrap.dataset.commentId = comment.id;
    wrap.appendChild(
      buildEditorForm(
        ctx,
        editKey,
        {
          commentId: comment.id,
          path: commentAnchorPath(comment),
          anchor: comment.anchor,
          severity: comment.severity,
          body: comment.body,
        },
        { onClose: ctx.onRerender },
      ),
    );
    return wrap;
  }

  const card = document.createElement('article');
  card.className = 'review-comment-card';
  if (comment.orphaned) card.classList.add('is-orphaned');
  if (comment.resolved) card.classList.add('is-resolved');
  card.dataset.commentId = comment.id;
  card.dataset.commentState = comment.state;
  card.dataset.commentResolved = comment.resolved ? 'true' : 'false';
  card.dataset.commentSeverity = comment.severity;
  card.appendChild(buildCommentMeta(comment));

  if (comment.snippet && comment.orphaned) {
    const snippet = document.createElement('pre');
    snippet.className = 'review-comment-snippet';
    snippet.textContent = comment.snippet;
    card.appendChild(snippet);
  }

  const body = document.createElement('p');
  body.className = 'review-comment-body';
  body.textContent = comment.body;
  card.appendChild(body);

  if (comment.state === 'draft') {
    card.appendChild(buildDraftActions(ctx, comment, editKey));
  } else if (comment.state === 'published') {
    card.appendChild(buildPublishedActions(ctx, comment));
  }

  return card;
}
