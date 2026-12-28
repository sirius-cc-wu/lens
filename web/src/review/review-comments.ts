import {
  draftKeyForNewFile,
  draftKeyForNewLines,
  draftKeyForNewSection,
  publishAllDraftsRequest,
} from './comments/comment-api';
import { renderActiveComments, type CommentRenderContext } from './comments/comment-render';
import type {
  ReviewComment,
  ReviewCommentAnchor,
  ReviewCommentsBridge,
  ReviewDraftEditorEntry,
  ReviewHeaderMeta,
  SectionKey,
} from './types';

interface LastClickedLine {
  path: string;
  line: number;
}

const preservation = window.LensReviewPreservation;
const exportModal = window.LensReviewExportModal || null;

let bridge: ReviewCommentsBridge | null = null;
let allComments: ReviewComment[] = [];
let lastClickedLine: LastClickedLine | null = null;
const openDraftEditors = new Map<string, ReviewDraftEditorEntry>();
const showResolvedByPath = new Set<string>();

function rerenderActiveComments(): void {
  if (bridge && bridge.docRoot) {
    renderActiveComments(renderCtx, allComments, bridge.docRoot);
  }
}

async function publishAllDrafts(): Promise<void> {
  if (!bridge || bridge.getBranchFrozen()) return;
  const ok = await publishAllDraftsRequest(renderCtx);
  if (ok) {
    await refreshComments();
  }
}

const renderCtx: CommentRenderContext = {
  getBridge: () => bridge,
  preservation,
  openDraftEditors,
  showResolvedByPath,
  onRerender: rerenderActiveComments,
  onRefresh: refreshComments,
};

function openNewDraftEditor(draftKey: string, path: string, anchor: ReviewCommentAnchor): void {
  if (!openDraftEditors.has(draftKey)) {
    openDraftEditors.set(draftKey, {
      draftKey,
      path,
      anchor,
      severity: 'Question',
      body: '',
      commentId: null,
    });
  }
  rerenderActiveComments();
}

function openExportModal(): void {
  if (exportModal) exportModal.open();
}

function mountToolbar(): void {
  const activeBridge = bridge;
  const header = activeBridge ? activeBridge.sidebarHeader : null;
  if (!header || !activeBridge || header.querySelector('.review-global-actions')) return;
  const bar = document.createElement('div');
  bar.className = 'review-global-actions';

  const publishAllBtn = document.createElement('button');
  publishAllBtn.type = 'button';
  publishAllBtn.className = 'review-comment-btn';
  publishAllBtn.dataset.publishAllDrafts = '1';
  publishAllBtn.dataset.commentWriteControl = '1';
  publishAllBtn.textContent = 'Publish All Drafts';
  publishAllBtn.disabled = activeBridge.getBranchFrozen();
  publishAllBtn.addEventListener('click', () => {
    publishAllDrafts().catch(() => {
      activeBridge.showTransientError('Could not publish all drafts.');
    });
  });
  bar.appendChild(publishAllBtn);

  const exportBtn = document.createElement('button');
  exportBtn.type = 'button';
  exportBtn.className = 'review-comment-btn review-comment-btn-primary';
  exportBtn.dataset.openExport = '1';
  exportBtn.textContent = 'Export Review for Agent';
  exportBtn.addEventListener('click', openExportModal);
  bar.appendChild(exportBtn);

  header.appendChild(bar);
}

function decorateHeader(metaWrap: HTMLElement | null, data: ReviewHeaderMeta | null): void {
  const activeBridge = bridge;
  if (!metaWrap || !data || !activeBridge) return;
  if (metaWrap.querySelector('[data-add-file-comment]')) return;
  if (data.kind !== 'source' && data.kind !== 'plantuml') return;

  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-comment-btn';
  btn.dataset.addFileComment = '1';
  btn.dataset.commentWriteControl = '1';
  btn.textContent = 'Add File Comment';
  btn.disabled = activeBridge.getBranchFrozen();
  btn.addEventListener('click', () => {
    const path = activeBridge.getActivePath();
    if (!path) return;
    openNewDraftEditor(draftKeyForNewFile(path), path, { kind: 'file', path });
  });
  metaWrap.appendChild(btn);
}

function findCommentForm(sectionEl: HTMLElement, draftKey: string): HTMLFormElement | null {
  for (const form of sectionEl.querySelectorAll<HTMLFormElement>('form[data-comment-form]')) {
    if (form.dataset.commentForm === draftKey) return form;
  }
  return null;
}

function scrollAndFocusDraftEditor(sectionEl: HTMLElement, draftKey: string): void {
  if (bridge && typeof bridge.revealStickyHeader === 'function') {
    bridge.revealStickyHeader();
  }
  const form = findCommentForm(sectionEl, draftKey);
  if (!form) return;
  const stickyOffset = preservation ? preservation.readStickyOffset(96) : 96;
  const rect = form.getBoundingClientRect();
  if (rect.top < stickyOffset || rect.bottom > window.innerHeight) {
    if (bridge && typeof bridge.beginProgrammaticScroll === 'function') {
      bridge.beginProgrammaticScroll(450);
    }
    const targetTop = Math.max(0, window.scrollY + rect.top - stickyOffset);
    window.scrollTo({ top: targetTop, behavior: 'auto' });
  }
  const textarea = form.querySelector<HTMLTextAreaElement>('textarea');
  if (textarea && typeof textarea.focus === 'function') {
    textarea.focus({ preventScroll: true });
  }
}

function openSectionDraftEditor(
  sectionEl: HTMLElement,
  path: string,
  rawKey: string,
  parsedKey: SectionKey,
): void {
  const draftKey = draftKeyForNewSection(path, rawKey);
  if (!findCommentForm(sectionEl, draftKey)) {
    openNewDraftEditor(draftKey, path, {
      kind: 'section',
      path,
      heading_path: parsedKey.heading_path,
      occurrence: parsedKey.occurrence,
    });
  }
  scrollAndFocusDraftEditor(sectionEl, draftKey);
}

function mountAddCommentButton(
  slot: Element | null,
  position: string,
  sectionEl: HTMLElement,
  path: string,
  rawKey: string,
  parsedKey: SectionKey,
): void {
  if (!slot || slot.querySelector('[data-add-section-comment]')) return;
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-comment-btn';
  btn.dataset.addSectionComment = position;
  btn.dataset.commentWriteControl = '1';
  btn.textContent = 'Add Comment';
  btn.disabled = bridge ? bridge.getBranchFrozen() : false;
  btn.addEventListener('click', () => {
    openSectionDraftEditor(sectionEl, path, rawKey, parsedKey);
  });
  slot.appendChild(btn);
}

function bindSectionButtons(root: ParentNode, path: string): void {
  if (!preservation) return;
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    const rawKey = sectionEl.dataset.sectionKey;
    const parsedKey = preservation.parseSectionKey(sectionEl);
    if (!rawKey || !parsedKey) continue;

    const topSlot = sectionEl.querySelector('[data-section-top-actions]');
    const footerSlot = sectionEl.querySelector('[data-section-footer-actions]');
    mountAddCommentButton(topSlot, 'top', sectionEl, path, rawKey, parsedKey);
    mountAddCommentButton(footerSlot, 'bottom', sectionEl, path, rawKey, parsedKey);
  }
}

function bindSourceLineButtons(root: ParentNode, path: string): void {
  for (const table of root.querySelectorAll<HTMLTableElement>('.source-table')) {
    if (table.dataset.lineCommentsBound) continue;
    table.dataset.lineCommentsBound = '1';
    table.addEventListener('click', (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      const link = target ? target.closest('td.line-num a') : null;
      if (!link || !bridge || bridge.getBranchFrozen()) return;
      const row = link.closest<HTMLTableRowElement>('tr[data-commentable-line]');
      if (!row || !row.dataset.commentableLine) return;
      const clicked = Number.parseInt(row.dataset.commentableLine, 10);
      if (!Number.isFinite(clicked) || clicked < 1) return;
      event.preventDefault();
      let start = clicked;
      let end = clicked;
      if (event.shiftKey && lastClickedLine && lastClickedLine.path === path) {
        start = Math.min(lastClickedLine.line, clicked);
        end = Math.max(lastClickedLine.line, clicked);
      }
      lastClickedLine = { path, line: clicked };
      openNewDraftEditor(draftKeyForNewLines(path, start, end), path, {
        kind: 'lines',
        path,
        start_line: start,
        end_line: end,
      });
    });
  }
}

async function refreshComments(): Promise<void> {
  if (!bridge) return;
  const response = await fetch('/review/comments', {
    cache: 'no-store',
    headers: bridge.authHeaders(),
  });
  if (!response.ok) return;
  const data: unknown = await response.json();
  if (!Array.isArray(data)) return;
  const comments = data as ReviewComment[];
  allComments = comments;
  const draftIds = new Set(
    comments.filter((comment) => comment && comment.state === 'draft').map((comment) => comment.id),
  );
  for (const [key, entry] of openDraftEditors.entries()) {
    if (key.startsWith('edit:') && (!entry || !entry.commentId || !draftIds.has(entry.commentId))) {
      openDraftEditors.delete(key);
    }
  }
  const docRoot = bridge.docRoot;
  if (!docRoot) return;
  if (!preservation) {
    renderActiveComments(renderCtx, allComments, docRoot);
    return;
  }
  const draftValues = preservation.captureDraftFields(docRoot);
  for (const [key, stored] of draftValues.entries()) {
    const editor = openDraftEditors.get(key);
    if (editor) editor.body = stored.value;
  }
  renderActiveComments(renderCtx, allComments, docRoot);
  preservation.restoreDraftFields(docRoot, draftValues);
}

function enhanceDocument(root: ParentNode | null): void {
  if (!root || !bridge) return;
  const path = bridge.getActivePath();
  if (!path) return;
  const kind = bridge.getActiveKind();
  if (kind === 'markdown') {
    bindSectionButtons(root, path);
  } else if (kind === 'source' || kind === 'plantuml') {
    bindSourceLineButtons(root, path);
  }
  renderActiveComments(renderCtx, allComments, root);
}

function syncControlStates(frozen: boolean): void {
  if (!bridge) return;
  const containers = [bridge.sidebarHeader, bridge.headerEl, bridge.docRoot];
  for (const container of containers) {
    if (!container) continue;
    for (const control of container.querySelectorAll<HTMLButtonElement>('[data-comment-write-control]')) {
      control.disabled = frozen;
    }
  }
}

function resetDraftContext(): void {
  allComments = [];
  lastClickedLine = null;
  openDraftEditors.clear();
  showResolvedByPath.clear();
  if (exportModal && typeof exportModal.reset === 'function') exportModal.reset();
}

window.LensReviewComments = {
  attach(api: ReviewCommentsBridge): void {
    bridge = api;
    if (exportModal) exportModal.attach(api);
    mountToolbar();
  },
  enhanceDocument,
  decorateHeader,
  refreshComments,
  syncControlStates,
  resetDraftContext,
};

export {};
