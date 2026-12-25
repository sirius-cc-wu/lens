(function () {
  'use strict';

  const SEVERITIES = ['Blocker', 'Question', 'Nit'];

  let bridge = null;
  let allComments = [];
  let lastClickedLine = null;
  let openDraftEditors = new Map();
  let exportModalEl = null;
  let exportFormat = 'markdown';

  function commentAnchorPath(comment) {
    return comment && comment.anchor ? comment.anchor.path || '' : '';
  }

  function sectionKeyIdFromAnchor(anchor) {
    if (!anchor || anchor.kind !== 'section') return '';
    return JSON.stringify([anchor.heading_path || [], Number(anchor.occurrence) || 0]);
  }

  function draftKeyForNewSection(path, keyId) {
    return `new:section:${path}:${keyId}`;
  }

  function draftKeyForNewLines(path, startLine, endLine) {
    return `new:lines:${path}:${startLine}-${endLine}`;
  }

  function draftKeyForNewFile(path) {
    return `new:file:${path}`;
  }

  function draftKeyForEdit(commentId) {
    return `edit:${commentId}`;
  }

  function formatAnchorSummary(anchor) {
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

  function syncDraftFieldSnapshot(textarea, entry) {
    entry.body = textarea.value;
    entry.selectionStart = typeof textarea.selectionStart === 'number' ? textarea.selectionStart : null;
    entry.selectionEnd = typeof textarea.selectionEnd === 'number' ? textarea.selectionEnd : null;
  }

  function buildEditorForm(draftKey, initialConfig, handlers) {
    const existing = openDraftEditors.get(draftKey);
    const entry = existing || Object.assign({
      draftKey,
      severity: initialConfig.severity || 'Question',
      body: initialConfig.body || '',
      anchor: initialConfig.anchor || null,
      commentId: initialConfig.commentId || null,
      path: initialConfig.path || '',
    });
    openDraftEditors.set(draftKey, entry);

    const form = document.createElement('form');
    form.className = 'review-comment-form';
    form.dataset.commentForm = draftKey;

    const topRow = document.createElement('div');
    topRow.className = 'review-comment-form-top';

    const label = document.createElement('span');
    label.className = 'review-comment-form-label';
    label.textContent = entry.commentId ? 'Edit Draft Comment' : `New Comment (${formatAnchorSummary(entry.anchor)})`;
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
      syncDraftFieldSnapshot(textarea, entry);
    });
    form.appendChild(textarea);

    const actions = document.createElement('div');
    actions.className = 'review-comment-form-actions';

    const saveBtn = document.createElement('button');
    saveBtn.type = 'submit';
    saveBtn.className = 'review-comment-btn review-comment-btn-primary';
    saveBtn.dataset.commentWriteControl = '1';
    saveBtn.textContent = 'Save Draft';
    saveBtn.disabled = bridge ? bridge.getBranchFrozen() : false;
    actions.appendChild(saveBtn);

    const cancelBtn = document.createElement('button');
    cancelBtn.type = 'button';
    cancelBtn.className = 'review-comment-btn';
    cancelBtn.textContent = 'Cancel';
    cancelBtn.addEventListener('click', () => {
      openDraftEditors.delete(draftKey);
      if (handlers && handlers.onClose) handlers.onClose();
    });
    actions.appendChild(cancelBtn);

    form.appendChild(actions);

    form.addEventListener('submit', async (event) => {
      event.preventDefault();
      if (!bridge || bridge.getBranchFrozen()) return;
      const trimmed = textarea.value.trim();
      if (!trimmed) {
        bridge.showTransientError('Comment body cannot be empty.');
        return;
      }
      saveBtn.disabled = true;
      const ok = entry.commentId
        ? await updateDraft(entry.commentId, trimmed, select.value)
        : await createDraft(entry.anchor, select.value, trimmed);
      if (ok) {
        openDraftEditors.delete(draftKey);
        await refreshComments();
      } else {
        saveBtn.disabled = bridge.getBranchFrozen();
      }
    });

    return form;
  }

  function buildCommentCard(comment) {
    const editKey = draftKeyForEdit(comment.id);
    if (comment.state === 'draft' && openDraftEditors.has(editKey)) {
      const wrap = document.createElement('div');
      wrap.className = 'review-comment-card review-comment-editing';
      wrap.dataset.commentId = comment.id;
      wrap.appendChild(
        buildEditorForm(
          editKey,
          {
            commentId: comment.id,
            path: commentAnchorPath(comment),
            anchor: comment.anchor,
            severity: comment.severity,
            body: comment.body,
          },
          {
            onClose: () => rerenderActiveComments(),
          },
        ),
      );
      return wrap;
    }

    const card = document.createElement('article');
    card.className = 'review-comment-card';
    if (comment.orphaned) card.classList.add('is-orphaned');
    card.dataset.commentId = comment.id;
    card.dataset.commentState = comment.state;
    card.dataset.commentSeverity = comment.severity;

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

    card.appendChild(meta);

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
      const actions = document.createElement('div');
      actions.className = 'review-comment-actions';
      const frozen = bridge ? bridge.getBranchFrozen() : false;

      const editBtn = document.createElement('button');
      editBtn.type = 'button';
      editBtn.className = 'review-comment-btn';
      editBtn.dataset.commentWriteControl = '1';
      editBtn.textContent = 'Edit';
      editBtn.disabled = frozen;
      editBtn.addEventListener('click', () => {
        openDraftEditors.set(editKey, {
          draftKey: editKey,
          commentId: comment.id,
          path: commentAnchorPath(comment),
          anchor: comment.anchor,
          severity: comment.severity,
          body: comment.body,
        });
        rerenderActiveComments();
      });
      actions.appendChild(editBtn);

      const deleteBtn = document.createElement('button');
      deleteBtn.type = 'button';
      deleteBtn.className = 'review-comment-btn';
      deleteBtn.dataset.commentWriteControl = '1';
      deleteBtn.textContent = 'Delete';
      deleteBtn.disabled = frozen;
      deleteBtn.addEventListener('click', async () => {
        if (!bridge || bridge.getBranchFrozen()) return;
        const ok = await deleteDraft(comment.id);
        if (ok) {
          openDraftEditors.delete(editKey);
          await refreshComments();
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
        if (!bridge || bridge.getBranchFrozen()) return;
        const ok = await publishDraft(comment.id);
        if (ok) {
          await refreshComments();
        }
      });
      actions.appendChild(publishBtn);

      card.appendChild(actions);
    }

    return card;
  }

  async function readErrorMessage(response, fallback) {
    try {
      const data = await response.json();
      if (data && data.message) return data.message;
    } catch (_err) {
      return fallback;
    }
    return fallback;
  }

  async function createDraft(anchor, severity, body) {
    const response = await fetch('/review/comments', {
      method: 'POST',
      cache: 'no-store',
      headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        anchor,
        severity,
        body,
        snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
      }),
    });
    if (!response.ok) {
      bridge.showTransientError(await readErrorMessage(response, 'Could not save comment draft.'));
      return false;
    }
    bridge.loadSidebar().catch(() => {
      return;
    });
    return true;
  }

  async function updateDraft(commentId, body, severity) {
    const response = await fetch(`/review/comments/${encodeURIComponent(commentId)}`, {
      method: 'PATCH',
      cache: 'no-store',
      headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({ body, severity }),
    });
    if (!response.ok) {
      bridge.showTransientError(await readErrorMessage(response, 'Could not update comment draft.'));
      return false;
    }
    return true;
  }

  async function deleteDraft(commentId) {
    const response = await fetch(`/review/comments/${encodeURIComponent(commentId)}`, {
      method: 'DELETE',
      cache: 'no-store',
      headers: bridge.authHeaders(),
    });
    if (!response.ok) {
      bridge.showTransientError(await readErrorMessage(response, 'Could not delete comment draft.'));
      return false;
    }
    bridge.loadSidebar().catch(() => {
      return;
    });
    return true;
  }

  async function publishDraft(commentId) {
    const response = await fetch(`/review/comments/${encodeURIComponent(commentId)}/publish`, {
      method: 'POST',
      cache: 'no-store',
      headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
      }),
    });
    if (!response.ok) {
      bridge.showTransientError(await readErrorMessage(response, 'Could not publish comment.'));
      return false;
    }
    bridge.loadSidebar().catch(() => {
      return;
    });
    return true;
  }

  async function publishAllDrafts() {
    if (!bridge || bridge.getBranchFrozen()) return;
    const response = await fetch('/review/comments/publish-all', {
      method: 'POST',
      cache: 'no-store',
      headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
      body: JSON.stringify({
        snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
      }),
    });
    if (!response.ok) {
      bridge.showTransientError(await readErrorMessage(response, 'Could not publish all drafts.'));
      return;
    }
    await refreshComments();
    bridge.loadSidebar().catch(() => {
      return;
    });
  }

  async function fetchExport(format) {
    const token = bridge ? bridge.token : '';
    const params = new URLSearchParams({ format });
    if (token) params.set('token', token);
    const response = await fetch(`/review/export?${params.toString()}`, {
      cache: 'no-store',
      headers: bridge.authHeaders(),
    });
    if (!response.ok) {
      throw new Error(await readErrorMessage(response, 'Could not export review comments.'));
    }
    return response.text();
  }

  async function updateExportModalContent() {
    if (!exportModalEl) return;
    const preview = exportModalEl.querySelector('[data-export-preview]');
    const mdBtn = exportModalEl.querySelector('[data-export-format="markdown"]');
    const jsonBtn = exportModalEl.querySelector('[data-export-format="json"]');
    if (mdBtn) mdBtn.classList.toggle('is-active', exportFormat === 'markdown');
    if (jsonBtn) jsonBtn.classList.toggle('is-active', exportFormat === 'json');
    if (!preview) return;
    preview.textContent = 'Loading...';
    try {
      const content = await fetchExport(exportFormat);
      preview.textContent = content;
    } catch (error) {
      preview.textContent = error && error.message ? error.message : 'Export failed.';
    }
  }

  function openExportModal() {
    if (!exportModalEl) {
      exportModalEl = document.createElement('div');
      exportModalEl.className = 'review-export-backdrop';
      exportModalEl.setAttribute('role', 'dialog');
      exportModalEl.setAttribute('aria-modal', 'true');
      exportModalEl.setAttribute('aria-label', 'Export Review for Agent');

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
      closeBtn.addEventListener('click', () => {
        if (exportModalEl) exportModalEl.hidden = true;
      });
      header.appendChild(closeBtn);
      panel.appendChild(header);

      const controls = document.createElement('div');
      controls.className = 'review-export-controls';

      for (const fmt of ['markdown', 'json']) {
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

      const copyBtn = document.createElement('button');
      copyBtn.type = 'button';
      copyBtn.className = 'review-comment-btn review-comment-btn-primary';
      copyBtn.textContent = 'Copy';
      copyBtn.addEventListener('click', async () => {
        const preview = exportModalEl.querySelector('[data-export-preview]');
        if (!preview || !navigator.clipboard || typeof navigator.clipboard.writeText !== 'function') {
          return;
        }
        try {
          await navigator.clipboard.writeText(preview.textContent || '');
          copyBtn.textContent = 'Copied';
          window.setTimeout(() => {
            copyBtn.textContent = 'Copy';
          }, 1200);
        } catch (_err) {
          bridge.showTransientError('Could not copy to clipboard.');
        }
      });
      controls.appendChild(copyBtn);
      panel.appendChild(controls);

      const preview = document.createElement('pre');
      preview.className = 'review-export-preview';
      preview.dataset.exportPreview = '1';
      panel.appendChild(preview);

      exportModalEl.appendChild(panel);
      exportModalEl.addEventListener('click', (event) => {
        if (event.target === exportModalEl) {
          exportModalEl.hidden = true;
        }
      });
      document.body.appendChild(exportModalEl);
    }
    exportModalEl.hidden = false;
    updateExportModalContent();
  }

  function mountToolbar() {
    const header = document.querySelector('.review-sidebar-header');
    if (!header || header.querySelector('.review-global-actions')) return;
    const bar = document.createElement('div');
    bar.className = 'review-global-actions';

    const publishAllBtn = document.createElement('button');
    publishAllBtn.type = 'button';
    publishAllBtn.className = 'review-comment-btn';
    publishAllBtn.dataset.publishAllDrafts = '1';
    publishAllBtn.dataset.commentWriteControl = '1';
    publishAllBtn.textContent = 'Publish All Drafts';
    publishAllBtn.disabled = bridge ? bridge.getBranchFrozen() : false;
    publishAllBtn.addEventListener('click', () => {
      publishAllDrafts().catch(() => {
        bridge.showTransientError('Could not publish all drafts.');
      });
    });
    bar.appendChild(publishAllBtn);

    const exportBtn = document.createElement('button');
    exportBtn.type = 'button';
    exportBtn.className = 'review-comment-btn review-comment-btn-primary';
    exportBtn.dataset.openExport = '1';
    exportBtn.textContent = 'Export Review for Agent';
    exportBtn.addEventListener('click', () => {
      openExportModal();
    });
    bar.appendChild(exportBtn);

    header.appendChild(bar);
  }

  function decorateHeader(metaWrap, data) {
    if (!metaWrap || !data || !bridge) return;
    if (metaWrap.querySelector('[data-add-file-comment]')) return;
    if (data.kind === 'source' || data.kind === 'plantuml') {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'review-comment-btn';
      btn.dataset.addFileComment = '1';
      btn.dataset.commentWriteControl = '1';
      btn.textContent = 'Add File Comment';
      btn.disabled = bridge.getBranchFrozen();
      btn.addEventListener('click', () => {
        const path = bridge.getActivePath();
        if (!path) return;
        const draftKey = draftKeyForNewFile(path);
        if (!openDraftEditors.has(draftKey)) {
          openDraftEditors.set(draftKey, {
            draftKey,
            path,
            anchor: { kind: 'file', path },
            severity: 'Question',
            body: '',
            commentId: null,
          });
        }
        rerenderActiveComments();
      });
      metaWrap.appendChild(btn);
    }
  }

  function bindSectionButtons(root, path) {
    for (const sectionEl of root.querySelectorAll('section.review-section')) {
      const bar = sectionEl.querySelector('.review-section-bar');
      if (!bar || bar.querySelector('[data-add-section-comment]')) continue;
      const rawKey = sectionEl.dataset.sectionKey;
      if (!rawKey) continue;
      let parsedKey;
      try {
        const parsed = JSON.parse(rawKey);
        if (!Array.isArray(parsed) || parsed.length !== 2) continue;
        parsedKey = { heading_path: parsed[0], occurrence: Number(parsed[1]) || 0 };
      } catch (_err) {
        continue;
      }
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'review-comment-btn';
      btn.dataset.addSectionComment = '1';
      btn.dataset.commentWriteControl = '1';
      btn.textContent = 'Add Comment';
      btn.disabled = bridge ? bridge.getBranchFrozen() : false;
      btn.addEventListener('click', () => {
        const draftKey = draftKeyForNewSection(path, rawKey);
        if (!openDraftEditors.has(draftKey)) {
          openDraftEditors.set(draftKey, {
            draftKey,
            path,
            anchor: {
              kind: 'section',
              path,
              heading_path: parsedKey.heading_path,
              occurrence: parsedKey.occurrence,
            },
            severity: 'Question',
            body: '',
            commentId: null,
          });
        }
        rerenderActiveComments();
      });
      bar.appendChild(btn);
    }
  }

  function bindSourceLineButtons(root, path) {
    for (const table of root.querySelectorAll('.source-table')) {
      if (table.dataset.lineCommentsBound) continue;
      table.dataset.lineCommentsBound = '1';
      table.addEventListener('click', (event) => {
        const link = event.target.closest('td.line-num a');
        if (!link || !bridge || bridge.getBranchFrozen()) return;
        const row = link.closest('tr[id^="L"]');
        if (!row) return;
        const clicked = Number.parseInt(row.id.slice(1), 10);
        if (!Number.isFinite(clicked) || clicked < 1) return;
        event.preventDefault();
        let start = clicked;
        let end = clicked;
        if (event.shiftKey && lastClickedLine && lastClickedLine.path === path) {
          start = Math.min(lastClickedLine.line, clicked);
          end = Math.max(lastClickedLine.line, clicked);
        }
        lastClickedLine = { path, line: clicked };
        const draftKey = draftKeyForNewLines(path, start, end);
        if (!openDraftEditors.has(draftKey)) {
          openDraftEditors.set(draftKey, {
            draftKey,
            path,
            anchor: { kind: 'lines', path, start_line: start, end_line: end },
            severity: 'Question',
            body: '',
            commentId: null,
          });
        }
        rerenderActiveComments();
      });
    }
  }

  function clearRenderedCommentNodes(root) {
    for (const node of root.querySelectorAll('.review-section-comments, .review-file-comments, .review-orphaned-panel, .review-line-comments-row')) {
      node.remove();
    }
  }

  function renderActiveComments(root) {
    if (!root || !bridge) return;
    clearRenderedCommentNodes(root);
    const activePath = bridge.getActivePath();
    if (!activePath) return;

    const pathComments = allComments.filter((comment) => commentAnchorPath(comment) === activePath);
    const activeComments = pathComments.filter((comment) => !comment.orphaned);
    const orphanedComments = pathComments.filter((comment) => comment.orphaned);

    const openNewFileEditors = Array.from(openDraftEditors.values()).filter(
      (entry) => !entry.commentId && entry.path === activePath && entry.anchor && entry.anchor.kind === 'file',
    );
    const fileComments = activeComments.filter((comment) => comment.anchor.kind === 'file');
    if (fileComments.length > 0 || openNewFileEditors.length > 0) {
      const container = document.createElement('div');
      container.className = 'review-file-comments';
      for (const comment of fileComments) {
        container.appendChild(buildCommentCard(comment));
      }
      for (const entry of openNewFileEditors) {
        container.appendChild(
          buildEditorForm(entry.draftKey, entry, {
            onClose: () => rerenderActiveComments(),
          }),
        );
      }
      root.insertBefore(container, root.firstChild);
    }

    for (const sectionEl of root.querySelectorAll('section.review-section')) {
      const rawKey = sectionEl.dataset.sectionKey;
      const matching = activeComments.filter(
        (comment) => comment.anchor.kind === 'section' && sectionKeyIdFromAnchor(comment.anchor) === rawKey,
      );
      const matchingEditors = Array.from(openDraftEditors.values()).filter(
        (entry) =>
          !entry.commentId &&
          entry.path === activePath &&
          entry.anchor &&
          entry.anchor.kind === 'section' &&
          sectionKeyIdFromAnchor(entry.anchor) === rawKey,
      );
      if (matching.length === 0 && matchingEditors.length === 0) continue;
      const container = document.createElement('div');
      container.className = 'review-section-comments';
      for (const comment of matching) {
        container.appendChild(buildCommentCard(comment));
      }
      for (const entry of matchingEditors) {
        container.appendChild(
          buildEditorForm(entry.draftKey, entry, {
            onClose: () => rerenderActiveComments(),
          }),
        );
      }
      sectionEl.appendChild(container);
    }

    const lineTables = root.querySelectorAll('.source-table tbody');
    for (const tbody of lineTables) {
      const byEndLine = new Map();
      for (const comment of activeComments) {
        if (comment.anchor.kind !== 'lines') continue;
        const key = comment.anchor.end_line;
        if (!byEndLine.has(key)) byEndLine.set(key, { comments: [], editors: [] });
        byEndLine.get(key).comments.push(comment);
      }
      for (const entry of openDraftEditors.values()) {
        if (entry.commentId || entry.path !== activePath || !entry.anchor || entry.anchor.kind !== 'lines') continue;
        const key = entry.anchor.end_line;
        if (!byEndLine.has(key)) byEndLine.set(key, { comments: [], editors: [] });
        byEndLine.get(key).editors.push(entry);
      }
      const lineNumbers = Array.from(byEndLine.keys()).sort((a, b) => a - b);
      for (const lineNo of lineNumbers) {
        const row = tbody.querySelector(`tr#L${lineNo}`);
        if (!row) continue;
        const bucket = byEndLine.get(lineNo);
        const tr = document.createElement('tr');
        tr.className = 'review-line-comments-row';
        const td = document.createElement('td');
        td.colSpan = 2;
        for (const comment of bucket.comments) {
          td.appendChild(buildCommentCard(comment));
        }
        for (const entry of bucket.editors) {
          td.appendChild(
            buildEditorForm(entry.draftKey, entry, {
              onClose: () => rerenderActiveComments(),
            }),
          );
        }
        tr.appendChild(td);
        row.parentNode.insertBefore(tr, row.nextSibling);
      }
    }

    if (orphanedComments.length > 0) {
      const panel = document.createElement('section');
      panel.className = 'review-orphaned-panel';
      const heading = document.createElement('h2');
      heading.className = 'review-orphaned-title';
      heading.textContent = `Orphaned Comments (${orphanedComments.length})`;
      panel.appendChild(heading);
      for (const comment of orphanedComments) {
        panel.appendChild(buildCommentCard(comment));
      }
      root.appendChild(panel);
    }
  }

  function rerenderActiveComments() {
    const docRoot = document.getElementById('review-document');
    if (docRoot) {
      renderActiveComments(docRoot);
    }
  }

  async function refreshComments() {
    if (!bridge) return;
    const response = await fetch('/review/comments', {
      cache: 'no-store',
      headers: bridge.authHeaders(),
    });
    if (!response.ok) return;
    const data = await response.json();
    if (!Array.isArray(data)) return;
    allComments = data;
    const draftIds = new Set(
      data.filter((comment) => comment && comment.state === 'draft').map((comment) => comment.id),
    );
    for (const [key, entry] of openDraftEditors.entries()) {
      if (key.startsWith('edit:') && (!entry || !entry.commentId || !draftIds.has(entry.commentId))) {
        openDraftEditors.delete(key);
      }
    }
    const docRoot = document.getElementById('review-document');
    if (!docRoot) return;
    const draftValues = new Map();
    for (const field of docRoot.querySelectorAll('[data-draft-key]')) {
      const key = field.dataset.draftKey;
      if (!key) continue;
      draftValues.set(key, {
        value: field.value,
        focused: document.activeElement === field,
        selectionStart: typeof field.selectionStart === 'number' ? field.selectionStart : null,
        selectionEnd: typeof field.selectionEnd === 'number' ? field.selectionEnd : null,
      });
      const editor = openDraftEditors.get(key);
      if (editor) {
        editor.body = field.value;
      }
    }
    renderActiveComments(docRoot);
    for (const field of docRoot.querySelectorAll('[data-draft-key]')) {
      const stored = draftValues.get(field.dataset.draftKey);
      if (!stored) continue;
      field.value = stored.value;
      if (stored.focused && typeof field.focus === 'function') {
        field.focus({ preventScroll: true });
        if (
          stored.selectionStart !== null &&
          stored.selectionEnd !== null &&
          typeof field.setSelectionRange === 'function'
        ) {
          field.setSelectionRange(stored.selectionStart, stored.selectionEnd);
        }
      }
    }
  }

  function enhanceDocument(root) {
    if (!root || !bridge) return;
    const path = bridge.getActivePath();
    if (!path) return;
    const kind = bridge.getActiveKind();
    if (kind === 'markdown') {
      bindSectionButtons(root, path);
    } else if (kind === 'source' || kind === 'plantuml') {
      bindSourceLineButtons(root, path);
    }
    renderActiveComments(root);
  }

  function syncControlStates(frozen) {
    for (const control of document.querySelectorAll('[data-comment-write-control]')) {
      control.disabled = frozen;
    }
  }

  function resetDraftContext() {
    allComments = [];
    lastClickedLine = null;
    openDraftEditors.clear();
  }

  window.LensReviewComments = {
    attach(api) {
      bridge = api;
      mountToolbar();
    },
    enhanceDocument,
    decorateHeader,
    refreshComments,
    syncControlStates,
    resetDraftContext,
  };
})();
