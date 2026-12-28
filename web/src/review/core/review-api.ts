import type { ReviewScope } from './view-state';

export interface ReviewApiClient {
  authHeaders(extra?: Record<string, string>): Record<string, string>;
  viewJsonUrl(path: string, snapshotId: string): string;
  fetchFiles(snapshotId: string | null): Promise<Response>;
  fetchView(path: string, snapshotId: string): Promise<Response>;
  fetchViewUrl(url: URL, signal: AbortSignal): Promise<Response>;
  postMarkReviewed(
    path: string,
    scope: ReviewScope,
    snapshotId: string,
    reviewed: boolean,
  ): Promise<Response>;
  postReloadContext(): Promise<Response>;
}

export function createReviewApi(
  token: string,
  encodeReviewPath: (path: string) => string,
): ReviewApiClient {
  function authHeaders(extra?: Record<string, string>): Record<string, string> {
    const headers: Record<string, string> = Object.assign({}, extra || {});
    if (token) headers['X-Lens-Token'] = token;
    return headers;
  }

  function viewJsonUrl(path: string, snapshotId: string): string {
    return `/review/view/${encodeReviewPath(path)}?snapshot_id=${encodeURIComponent(snapshotId)}&format=json&token=${encodeURIComponent(token)}`;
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

  function fetchView(path: string, snapshotId: string): Promise<Response> {
    return fetch(viewJsonUrl(path, snapshotId), {
      cache: 'no-store',
      headers: authHeaders(),
    });
  }

  function fetchViewUrl(url: URL, signal: AbortSignal): Promise<Response> {
    const fetchUrl = new URL(url.toString());
    fetchUrl.searchParams.set('format', 'json');
    if (token && !fetchUrl.searchParams.has('token')) fetchUrl.searchParams.set('token', token);
    return fetch(fetchUrl.toString(), {
      cache: 'no-store',
      signal,
      headers: authHeaders(),
    });
  }

  function postMarkReviewed(
    path: string,
    scope: ReviewScope,
    snapshotId: string,
    reviewed: boolean,
  ): Promise<Response> {
    return fetch('/review/sections/reviewed', {
      method: 'POST',
      cache: 'no-store',
      headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        path,
        scope,
        snapshot_id: Number.parseInt(snapshotId, 10),
        reviewed: Boolean(reviewed),
      }),
    });
  }

  function postReloadContext(): Promise<Response> {
    return fetch('/review/context/reload', {
      method: 'POST',
      cache: 'no-store',
      headers: authHeaders({ 'Content-Type': 'application/json' }),
      body: '{}',
    });
  }

  return {
    authHeaders,
    viewJsonUrl,
    fetchFiles,
    fetchView,
    fetchViewUrl,
    postMarkReviewed,
    postReloadContext,
  };
}
