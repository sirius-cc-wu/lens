import type { ReviewExportFormat, ReviewExportModalBridge } from './types';

const preservation = window.LensReviewPreservation;

let bridge: ReviewExportModalBridge | null = null;
let exportModalEl: HTMLDivElement | null = null;
let exportFormat: ReviewExportFormat = 'markdown';
let exportIncludeResolved = false;
let requestSequence = 0;

async function readErrorFallback(response: Response, fallback: string): Promise<string> {
  if (!preservation) return fallback;
  return preservation.readErrorMessage(response, fallback);
}

async function fetchExport(format: ReviewExportFormat, includeResolved: boolean): Promise<string> {
  const activeBridge = bridge;
  if (!activeBridge) {
    throw new Error('Could not export review comments.');
  }
  const token = activeBridge.token;
  const params = new URLSearchParams({
    format,
    include_resolved: includeResolved ? 'true' : 'false',
  });
  if (token) params.set('token', token);
  const response = await fetch(`/review/export?${params.toString()}`, {
    cache: 'no-store',
    headers: activeBridge.authHeaders(),
  });
  if (!response.ok) {
    throw new Error(await readErrorFallback(response, 'Could not export review comments.'));
  }
  return response.text();
}

async function updateExportModalContent(): Promise<void> {
  if (!exportModalEl) return;
  const preview = exportModalEl.querySelector<HTMLPreElement>('[data-export-preview]');
  const mdBtn = exportModalEl.querySelector<HTMLButtonElement>('[data-export-format="markdown"]');
  const jsonBtn = exportModalEl.querySelector<HTMLButtonElement>('[data-export-format="json"]');
  const resolvedToggle = exportModalEl.querySelector<HTMLInputElement>('[data-export-include-resolved]');
  if (mdBtn) mdBtn.classList.toggle('is-active', exportFormat === 'markdown');
  if (jsonBtn) jsonBtn.classList.toggle('is-active', exportFormat === 'json');
  if (resolvedToggle) resolvedToggle.checked = exportIncludeResolved;
  if (!preview) return;
  const seq = ++requestSequence;
  preview.textContent = 'Loading...';
  try {
    const content = await fetchExport(exportFormat, exportIncludeResolved);
    if (seq === requestSequence) {
      preview.textContent = content;
    }
  } catch (error) {
    if (seq === requestSequence) {
      preview.textContent = error instanceof Error && error.message ? error.message : 'Export failed.';
    }
  }
}

function closeExportModal(): void {
  if (exportModalEl) exportModalEl.hidden = true;
}

function ensureExportModal(): HTMLDivElement {
  if (exportModalEl) return exportModalEl;
  const modal = document.createElement('div');
  exportModalEl = modal;
  modal.className = 'review-export-backdrop';
  modal.setAttribute('role', 'dialog');
  modal.setAttribute('aria-modal', 'true');
  modal.setAttribute('aria-label', 'Export Review for Agent');

  const panel = document.createElement('div');
  panel.className = 'review-export-modal';

  const header = document.createElement('div');
  header.className = 'review-export-header';
  const title = document.createElement('h2');
  title.textContent = 'Export Review for Agent';
  header.appendChild(title);

  const closeBtn = document.createElement('button');
  closeBtn.type = 'button';
  closeBtn.className = 'review-comment-btn';
  closeBtn.textContent = 'Close';
  closeBtn.addEventListener('click', closeExportModal);
  header.appendChild(closeBtn);
  panel.appendChild(header);

  const controls = document.createElement('div');
  controls.className = 'review-export-controls';

  const formats: ReadonlyArray<ReviewExportFormat> = ['markdown', 'json'];
  for (const fmt of formats) {
    const fmtBtn = document.createElement('button');
    fmtBtn.type = 'button';
    fmtBtn.className = 'puml-tab';
    fmtBtn.dataset.exportFormat = fmt;
    fmtBtn.textContent = fmt === 'markdown' ? 'Markdown' : 'JSON';
    fmtBtn.addEventListener('click', () => {
      exportFormat = fmt;
      updateExportModalContent();
    });
    controls.appendChild(fmtBtn);
  }

  const includeLabel = document.createElement('label');
  includeLabel.className = 'review-export-checkbox';
  const includeInput = document.createElement('input');
  includeInput.type = 'checkbox';
  includeInput.checked = exportIncludeResolved;
  includeInput.dataset.exportIncludeResolved = '1';
  includeInput.addEventListener('change', () => {
    exportIncludeResolved = Boolean(includeInput.checked);
    updateExportModalContent();
  });
  includeLabel.appendChild(includeInput);
  const includeText = document.createElement('span');
  includeText.textContent = 'Include resolved';
  includeLabel.appendChild(includeText);
  controls.appendChild(includeLabel);

  const copyBtn = document.createElement('button');
  copyBtn.type = 'button';
  copyBtn.className = 'review-comment-btn review-comment-btn-primary';
  copyBtn.textContent = 'Copy';
  copyBtn.addEventListener('click', async () => {
    const preview = modal.querySelector<HTMLPreElement>('[data-export-preview]');
    if (!preview || !navigator.clipboard || typeof navigator.clipboard.writeText !== 'function') {
      return;
    }
    try {
      await navigator.clipboard.writeText(preview.textContent || '');
      copyBtn.textContent = 'Copied';
      window.setTimeout(() => {
        copyBtn.textContent = 'Copy';
      }, 1200);
    } catch {
      if (bridge) bridge.showTransientError('Could not copy to clipboard.');
    }
  });
  controls.appendChild(copyBtn);
  panel.appendChild(controls);

  const preview = document.createElement('pre');
  preview.className = 'review-export-preview';
  preview.dataset.exportPreview = '1';
  panel.appendChild(preview);

  modal.appendChild(panel);
  modal.addEventListener('click', (event: MouseEvent) => {
    if (event.target === modal) {
      closeExportModal();
    }
  });
  document.addEventListener('keydown', (event: KeyboardEvent) => {
    if (event.key === 'Escape' && exportModalEl && !exportModalEl.hidden) {
      event.preventDefault();
      closeExportModal();
    }
  });
  document.body.appendChild(modal);
  return modal;
}

function reset(): void {
  requestSequence += 1;
  exportFormat = 'markdown';
  exportIncludeResolved = false;
  if (exportModalEl) {
    exportModalEl.hidden = true;
    const resolvedToggle = exportModalEl.querySelector<HTMLInputElement>('[data-export-include-resolved]');
    if (resolvedToggle) resolvedToggle.checked = false;
    const preview = exportModalEl.querySelector<HTMLPreElement>('[data-export-preview]');
    if (preview) preview.textContent = '';
  }
}

function open(): void {
  if (!bridge) return;
  const modal = ensureExportModal();
  modal.hidden = false;
  updateExportModalContent();
}

window.LensReviewExportModal = {
  attach(api: ReviewExportModalBridge): void {
    bridge = api;
  },
  open,
  reset,
};

export {};
