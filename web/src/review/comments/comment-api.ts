import type {
  LensReviewPreservationApi,
  ReviewComment,
  ReviewCommentAnchor,
  ReviewCommentsBridge,
} from '../types';

function readErrorFallback(
  preservation: LensReviewPreservationApi | undefined,
  response: Response,
  fallback: string,
): Promise<string> {
  if (!preservation) return Promise.resolve(fallback);
  return preservation.readErrorMessage(response, fallback);
}

export function commentAnchorPath(comment: ReviewComment | null | undefined): string {
  return comment && comment.anchor ? comment.anchor.path || '' : '';
}

export function sectionKeyIdFromAnchor(anchor: ReviewCommentAnchor | null | undefined): string {
  if (!anchor || anchor.kind !== 'section') return '';
  return JSON.stringify([anchor.heading_path || [], Number(anchor.occurrence) || 0]);
}

export function draftKeyForNewSection(path: string, keyId: string): string {
  return `new:section:${path}:${keyId}`;
}

export function draftKeyForNewLines(path: string, startLine: number, endLine: number): string {
  return `new:lines:${path}:${startLine}-${endLine}`;
}

export function draftKeyForNewFile(path: string): string {
  return `new:file:${path}`;
}

export function draftKeyForEdit(commentId: string): string {
  return `edit:${commentId}`;
}

export function formatAnchorSummary(anchor: ReviewCommentAnchor | null | undefined): string {
  if (!anchor) return '';
  if (anchor.kind === 'section') {
    const headings = Array.isArray(anchor.heading_path) ? anchor.heading_path : [];
    if (headings.length === 0) return 'Preamble';
    const suffix = anchor.occurrence > 0 ? ` (#${anchor.occurrence + 1})` : '';
    return `§ ${headings.join(' > ')}${suffix}`;
  }
  if (anchor.kind === 'lines') {
    const start = anchor.start_line;
    const end = anchor.end_line;
    return start === end ? `Line ${start}` : `Lines ${start}–${end}`;
  }
  return 'File comment';
}

export interface CommentMutationDeps {
  getBridge: () => ReviewCommentsBridge | null;
  preservation: LensReviewPreservationApi | undefined;
}

async function requestCommentMutation(
  deps: CommentMutationDeps,
  url: string,
  options: RequestInit,
  fallbackMessage: string,
  refreshSidebar: boolean,
): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return false;
  let response: Response;
  try {
    response = await fetch(url, {
      cache: 'no-store',
      ...options,
    });
  } catch {
    activeBridge.showTransientError(fallbackMessage);
    return false;
  }
  if (!response.ok) {
    const message = await readErrorFallback(deps.preservation, response, fallbackMessage);
    activeBridge.showTransientError(message);
    return false;
  }
  if (refreshSidebar) {
    activeBridge.loadSidebar().catch(() => {
      return;
    });
  }
  return true;
}

export function createDraft(
  deps: CommentMutationDeps,
  anchor: ReviewCommentAnchor | null,
  severity: string,
  body: string,
): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    '/review/comments',
    {
      method: 'POST',
      headers: activeBridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        anchor,
        severity,
        body,
        snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10),
      }),
    },
    'Could not save comment draft.',
    true,
  );
}

export function updateDraft(
  deps: CommentMutationDeps,
  commentId: string,
  body: string,
  severity: string,
): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    `/review/comments/${encodeURIComponent(commentId)}`,
    {
      method: 'PATCH',
      headers: activeBridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ body, severity }),
    },
    'Could not update comment draft.',
    false,
  );
}

export function deleteDraft(deps: CommentMutationDeps, commentId: string): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    `/review/comments/${encodeURIComponent(commentId)}`,
    {
      method: 'DELETE',
      headers: activeBridge.authHeaders(),
    },
    'Could not delete comment draft.',
    true,
  );
}

export function publishDraft(deps: CommentMutationDeps, commentId: string): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    `/review/comments/${encodeURIComponent(commentId)}/publish`,
    {
      method: 'POST',
      headers: activeBridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10),
      }),
    },
    'Could not publish comment.',
    true,
  );
}

export function setCommentResolved(
  deps: CommentMutationDeps,
  commentId: string,
  resolved: boolean,
): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    `/review/comments/${encodeURIComponent(commentId)}/resolve`,
    {
      method: 'POST',
      headers: activeBridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ resolved: Boolean(resolved) }),
    },
    resolved ? 'Could not resolve comment.' : 'Could not reopen comment.',
    true,
  );
}

export function publishAllDraftsRequest(deps: CommentMutationDeps): Promise<boolean> {
  const activeBridge = deps.getBridge();
  if (!activeBridge || activeBridge.getBranchFrozen()) return Promise.resolve(false);
  return requestCommentMutation(
    deps,
    '/review/comments/publish-all',
    {
      method: 'POST',
      headers: activeBridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10),
      }),
    },
    'Could not publish all drafts.',
    true,
  );
}
