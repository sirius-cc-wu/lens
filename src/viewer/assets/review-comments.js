(function () {
  'use strict';

  const SEVERITIES = ['Blocker', 'Question', 'Nit'];
  const preservation = window.LensReviewPreservation;

  let bridge = null;
  let allComments = [];
  let lastClickedLine = null;
  const openDraftEditors = new Map();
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

  function openNewDraftEditor(draftKey, path, anchor) {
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

  async function requestCommentMutation(url, options, fallbackMessage, refreshSidebar) {
    const response = await fetch(url, {
      cache: 'no-store',
      ...options,
    });
    if (!response.ok) {
      const message = await preservation.readErrorMessage(response, fallbackMessage);
      bridge.showTransientError(message);
      return false;
    }
    if (refreshSidebar) {
      bridge.loadSidebar().catch(() => {
        return;
      });
    }
    return true;
  }

  function createDraft(anchor, severity, body) {
    return requestCommentMutation(
      '/review/comments',
      {
        method: 'POST',
        headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          anchor,
          severity,
          body,
          snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
        }),
      },
      'Could not save comment draft.',
      true,
    );
  }

  function updateDraft(commentId, body, severity) {
    return requestCommentMutation(
      `/review/comments/${encodeURIComponent(commentId)}`,
      {
        method: 'PATCH',
        headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({ body, severity }),
      },
      'Could not update comment draft.',
      false,
    );
  }

  function deleteDraft(commentId) {
    return requestCommentMutation(
      `/review/comments/${encodeURIComponent(commentId)}`,
      {
        method: 'DELETE',
        headers: bridge.authHeaders(),
      },
      'Could not delete comment draft.',
      true,
    );
  }

  function publishDraft(commentId) {
    return requestCommentMutation(
      `/review/comments/${encodeURIComponent(commentId)}/publish`,
      {
        method: 'POST',
        headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
        }),
      },
      'Could not publish comment.',
      true,
    );
  }

  async function publishAllDrafts() {
    if (!bridge || bridge.getBranchFrozen()) return;
    const ok = await requestCommentMutation(
      '/review/comments/publish-all',
      {
        method: 'POST',
        headers: bridge.authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          snapshot_id: Number.parseInt(bridge.getActiveSnapshotId(), 10),
        }),
      },
      'Could not publish all drafts.',
      true,
    );
    if (ok) {
      await refreshComments();
    }
  }

  function buildEditorForm(draftKey, initialConfig, handlers) {
    const existing = openDraftEditors.get(draftKey);
    const entry = existing || {
      draftKey,
      severity: initialConfig.severity || 'Question',
      body: initialConfig.body || '',
      anchor: initialConfig.anchor || null,
      commentId: initialConfig.commentId || null,
      path: initialConfig.path || '',
    };
    openDraftEditors.set(draftKey, entry);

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

  function buildCommentMeta(comment) {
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

    return meta;
  }

  function buildDraftActions(comment, editKey) {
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

    return actions;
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
          { onClose: rerenderActiveComments },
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
      card.appendChild(buildDraftActions(comment, editKey));
    }

    return card;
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
      throw new Error(
        await preservation.readErrorMessage(response, 'Could not export review comments.'),
      );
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
      preview.textContent = await fetchExport(exportFormat);
    } catch (error) {
      preview.textContent = error && error.message ? error.message : 'Export failed.';
    }
  }

  function ensureExportModal() {
    if (exportModalEl) return exportModalEl;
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
    return exportModalEl;
  }

  function openExportModal() {
    const modal = ensureExportModal();
    modal.hidden = false;
    updateExportModalContent();
  }

  function mountToolbar() {
    const header = bridge ? bridge.sidebarHeader : null;
    if (!header || header.querySelector('.review-global-actions')) return;
    const bar = document.createElement('div');
    bar.className = 'review-global-actions';

    const publishAllBtn = document.createElement('button');
    publishAllBtn.type = 'button';
    publishAllBtn.className = 'review-comment-btn';
    publishAllBtn.dataset.publishAllDrafts = '1';
    publishAllBtn.dataset.commentWriteControl = '1';
    publishAllBtn.textContent = 'Publish All Drafts';
    publishAllBtn.disabled = bridge.getBranchFrozen();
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
    exportBtn.addEventListener('click', openExportModal);
    bar.appendChild(exportBtn);

    header.appendChild(bar);
  }

  function decorateHeader(metaWrap, data) {
    if (!metaWrap || !data || !bridge) return;
    if (metaWrap.querySelector('[data-add-file-comment]')) return;
    if (data.kind !== 'source' && data.kind !== 'plantuml') return;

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
      openNewDraftEditor(draftKeyForNewFile(path), path, { kind: 'file', path });
    });
    metaWrap.appendChild(btn);
  }

  function bindSectionButtons(root, path) {
    for (const sectionEl of root.querySelectorAll('section.review-section')) {
      const bar = sectionEl.querySelector('.review-section-bar');
      if (!bar || bar.querySelector('[data-add-section-comment]')) continue;
      const rawKey = sectionEl.dataset.sectionKey;
      const parsedKey = preservation.parseSectionKey(sectionEl);
      if (!rawKey || !parsedKey) continue;

      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'review-comment-btn';
      btn.dataset.addSectionComment = '1';
      btn.dataset.commentWriteControl = '1';
      btn.textContent = 'Add Comment';
      btn.disabled = bridge ? bridge.getBranchFrozen() : false;
      btn.addEventListener('click', () => {
        openNewDraftEditor(draftKeyForNewSection(path, rawKey), path, {
          kind: 'section',
          path,
          heading_path: parsedKey.heading_path,
          occurrence: parsedKey.occurrence,
        });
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
        openNewDraftEditor(draftKeyForNewLines(path, start, end), path, {
          kind: 'lines',
          path,
          start_line: start,
          end_line: end,
        });
      });
    }
  }

  function clearRenderedCommentNodes(root) {
    const selector =
      '.review-section-comments, .review-file-comments, .review-orphaned-panel, .review-line-comments-row';
    for (const node of root.querySelectorAll(selector)) {
      node.remove();
    }
  }

  function renderFileComments(root, activePath, activeComments) {
    const openNewFileEditors = Array.from(openDraftEditors.values()).filter(
      (entry) =>
        !entry.commentId &&
        entry.path === activePath &&
        entry.anchor &&
        entry.anchor.kind === 'file',
    );
    const fileComments = activeComments.filter((comment) => comment.anchor.kind === 'file');
    if (fileComments.length === 0 && openNewFileEditors.length === 0) return;

    const container = document.createElement('div');
    container.className = 'review-file-comments';
    for (const comment of fileComments) {
      container.appendChild(buildCommentCard(comment));
    }
    for (const entry of openNewFileEditors) {
      container.appendChild(buildEditorForm(entry.draftKey, entry, { onClose: rerenderActiveComments }));
    }
    root.insertBefore(container, root.firstChild);
  }

  function renderSectionComments(root, activePath, activeComments) {
    for (const sectionEl of root.querySelectorAll('section.review-section')) {
      const rawKey = sectionEl.dataset.sectionKey;
      const matching = activeComments.filter(
        (comment) =>
          comment.anchor.kind === 'section' && sectionKeyIdFromAnchor(comment.anchor) === rawKey,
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
          buildEditorForm(entry.draftKey, entry, { onClose: rerenderActiveComments }),
        );
      }
      sectionEl.appendChild(container);
    }
  }

  function renderLineComments(root, activePath, activeComments) {
    for (const tbody of root.querySelectorAll('.source-table tbody')) {
      const byEndLine = new Map();
      const bucketFor = (lineNo) => {
        if (!byEndLine.has(lineNo)) byEndLine.set(lineNo, { comments: [], editors: [] });
        return byEndLine.get(lineNo);
      };
      for (const comment of activeComments) {
        if (comment.anchor.kind !== 'lines') continue;
        bucketFor(comment.anchor.end_line).comments.push(comment);
      }
      for (const entry of openDraftEditors.values()) {
        if (
          entry.commentId ||
          entry.path !== activePath ||
          !entry.anchor ||
          entry.anchor.kind !== 'lines'
        ) {
          continue;
        }
        bucketFor(entry.anchor.end_line).editors.push(entry);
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
          td.appendChild(buildEditorForm(entry.draftKey, entry, { onClose: rerenderActiveComments }));
        }
        tr.appendChild(td);
        row.parentNode.insertBefore(tr, row.nextSibling);
      }
    }
  }

  function renderOrphanedComments(root, orphanedComments) {
    if (orphanedComments.length === 0) return;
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

  function renderActiveComments(root) {
    if (!root || !bridge) return;
    clearRenderedCommentNodes(root);
    const activePath = bridge.getActivePath();
    if (!activePath) return;

    const pathComments = allComments.filter((comment) => commentAnchorPath(comment) === activePath);
    const activeComments = pathComments.filter((comment) => !comment.orphaned);
    const orphanedComments = pathComments.filter((comment) => comment.orphaned);

    renderFileComments(root, activePath, activeComments);
    renderSectionComments(root, activePath, activeComments);
    renderLineComments(root, activePath, activeComments);
    renderOrphanedComments(root, orphanedComments);
  }

  function rerenderActiveComments() {
    if (bridge && bridge.docRoot) {
      renderActiveComments(bridge.docRoot);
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
    const docRoot = bridge.docRoot;
    if (!docRoot) return;
    const draftValues = preservation.captureDraftFields(docRoot);
    for (const [key, stored] of draftValues.entries()) {
      const editor = openDraftEditors.get(key);
      if (editor) editor.body = stored.value;
    }
    renderActiveComments(docRoot);
    preservation.restoreDraftFields(docRoot, draftValues);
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
    if (!bridge) return;
    const containers = [bridge.sidebarHeader, bridge.headerEl, bridge.docRoot];
    for (const container of containers) {
      if (!container) continue;
      for (const control of container.querySelectorAll('[data-comment-write-control]')) {
        control.disabled = frozen;
      }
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
