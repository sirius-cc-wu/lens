(function () {
  'use strict';

  const media = window.LensViewerMedia;
  const preservation = window.LensReviewPreservation;
  const sse = window.LensReviewSse;

  function encodeReviewPath(relativePath) {
    return relativePath
      .split('/')
      .map((segment) =>
        encodeURIComponent(segment).replace(/[!'()*]/g, (ch) =>
          '%' + ch.charCodeAt(0).toString(16).toUpperCase(),
        ),
      )
      .join('/');
  }

  function formatByteSize(bytes) {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  function sectionStatusLabel(status) {
    if (status === 'reviewed') return 'Reviewed';
    if (status === 'updated') return 'Updated';
    return 'Unreviewed';
  }

  function computeSectionButtonState(status, frozen) {
    const isReviewed = status === 'reviewed';
    return {
      label: isReviewed ? 'Mark Unreviewed' : 'Mark Reviewed',
      ariaPressed: isReviewed ? 'true' : 'false',
      disabled: Boolean(frozen),
    };
  }

  function computeFileButtonState(sections, frozen) {
    const total = Array.isArray(sections) ? sections.length : 0;
    const allReviewed = total > 0 && sections.every((sec) => sec.status === 'reviewed');
    return {
      allReviewed,
      label: allReviewed ? 'Mark File Unreviewed' : 'Mark File Reviewed',
      ariaPressed: allReviewed ? 'true' : 'false',
      disabled: Boolean(frozen) || total === 0,
    };
  }

  function sectionStatusesFromDom(root) {
    if (!root) return [];
    return Array.from(root.querySelectorAll('section.review-section')).map((sectionEl) => ({
      status: sectionEl.dataset.sectionState || 'unreviewed',
    }));
  }

  function applyButtonState(button, state) {
    button.textContent = state.label;
    button.setAttribute('aria-pressed', state.ariaPressed);
    button.disabled = state.disabled;
  }

  function setPlantUmlMode(view, mode) {
    for (const tab of view.querySelectorAll('[data-puml-tab]')) {
      const active = tab.dataset.pumlTab === mode;
      tab.classList.toggle('is-active', active);
      tab.setAttribute('aria-selected', active ? 'true' : 'false');
    }
    for (const panel of view.querySelectorAll('[data-puml-panel]')) {
      panel.hidden = panel.dataset.pumlPanel !== mode;
    }
  }

  function bindPlantUmlToggles(root) {
    for (const view of root.querySelectorAll('[data-puml-view]')) {
      if (view.dataset.pumlBound) continue;
      view.dataset.pumlBound = '1';
      for (const tab of view.querySelectorAll('[data-puml-tab]')) {
        tab.addEventListener('click', () => {
          setPlantUmlMode(view, tab.dataset.pumlTab);
        });
      }
    }
  }

  function highlightSourceTarget(root, hash) {
    for (const row of root.querySelectorAll('.source-table tr.source-line-targeted')) {
      row.classList.remove('source-line-targeted');
    }
    if (!hash) return false;
    const match = hash.match(/^#L(\d+)(?:-L(\d+))?$/);
    if (!match) return false;
    const rows = root.querySelectorAll('.source-table tbody tr');
    if (rows.length === 0) return false;

    const pumlView = root.querySelector('[data-puml-view]');
    if (pumlView) setPlantUmlMode(pumlView, 'source');

    const start = Number.parseInt(match[1], 10);
    const end = match[2]
      ? Math.min(Number.parseInt(match[2], 10), rows.length)
      : Math.min(start, rows.length);
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 1 || start > end) {
      return false;
    }

    let matchedAny = false;
    for (let line = start; line <= end; line += 1) {
      const row = root.querySelector(`#L${line}`);
      if (row) {
        row.classList.add('source-line-targeted');
        matchedAny = true;
      }
    }
    if (!matchedAny) return false;
    const firstRow = root.querySelector(`#L${start}`);
    if (firstRow && typeof firstRow.scrollIntoView === 'function') {
      firstRow.scrollIntoView({ block: 'center' });
    }
    return true;
  }

  function scrollToFragment(root, hash, resetOnMissing) {
    if (!hash) {
      highlightSourceTarget(root, '');
      window.scrollTo(0, 0);
      return;
    }
    if (highlightSourceTarget(root, hash)) return;
    let id;
    try {
      id = decodeURIComponent(hash.slice(1));
    } catch (_error) {
      if (resetOnMissing) window.scrollTo(0, 0);
      return;
    }
    if (!id) {
      if (resetOnMissing) window.scrollTo(0, 0);
      return;
    }
    const target = document.getElementById(id);
    if (target && typeof target.scrollIntoView === 'function') {
      target.scrollIntoView({ block: 'start' });
    } else if (resetOnMissing) {
      window.scrollTo(0, 0);
    }
  }

  function buildStatusBadge(status) {
    const badge = document.createElement('span');
    badge.className = `review-status review-status-${status}`;
    badge.textContent = status;
    return badge;
  }

  function buildRenamedFrom(oldPath) {
    const from = document.createElement('span');
    from.className = 'review-renamed-from';
    from.textContent = `from ${oldPath}`;
    return from;
  }

  function appendBreakablePath(target, pathText) {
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

  function init() {
    const shell = document.querySelector('.review-shell');
    if (!shell) return;

    const token = shell.dataset.sessionToken || '';
    let activeSnapshotId = shell.dataset.snapshotId || '1';
    let activeHeadSha = shell.dataset.headSha || '';
    let base = shell.dataset.base || '';
    let branchFrozen = shell.dataset.branchFrozen === 'true';
    let pendingBranch = shell.dataset.pendingBranch || '';
    let activeBranch = shell.dataset.branch || '';
    let pendingUpdate = null;

    const sidebarHeader = shell.querySelector('.review-sidebar-header');
    const sidebarList = document.getElementById('review-sidebar-list');
    const docRoot = document.getElementById('review-document');
    const headerEl = document.getElementById('review-file-header');
    const bannersEl = document.getElementById('review-banners');
    const branchEl = document.getElementById('review-branch');
    const baseEl = document.getElementById('review-base');
    const headEl = document.getElementById('review-head');
    let navigationId = 0;
    let activeNavigationController = null;
    let reloadInFlight = false;

    const commentsUI = window.LensReviewComments || null;

    function authHeaders(extra) {
      const headers = Object.assign({}, extra || {});
      if (token) headers['X-Lens-Token'] = token;
      return headers;
    }

    async function refreshCommentsSafe() {
      if (!commentsUI) return;
      try {
        await commentsUI.refreshComments();
      } catch (_error) {
        return;
      }
    }

    function commitActiveSnapshot(snapshotId, headSha) {
      activeSnapshotId = String(snapshotId);
      activeHeadSha = headSha || activeHeadSha;
      shell.dataset.snapshotId = activeSnapshotId;
      shell.dataset.headSha = activeHeadSha;
      pendingUpdate = null;
    }

    function syncBranchFreezeState(frozen, nextPendingBranch) {
      branchFrozen = Boolean(frozen);
      pendingBranch = branchFrozen ? nextPendingBranch || '' : '';
      shell.dataset.branchFrozen = branchFrozen ? 'true' : 'false';
      if (pendingBranch) {
        shell.dataset.pendingBranch = pendingBranch;
      } else {
        delete shell.dataset.pendingBranch;
      }
      syncControlStates();
    }

    function resetContextToSnapshot(data, clearActiveView) {
      activeBranch = data.branch;
      base = data.base;
      shell.dataset.branch = activeBranch;
      shell.dataset.base = base;
      commitActiveSnapshot(data.snapshot_id, data.head_sha);
      if (clearActiveView) {
        if (commentsUI) commentsUI.resetDraftContext();
        renderEmptyState();
        window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
      }
    }

    function cancelActiveNavigation() {
      if (activeNavigationController) {
        activeNavigationController.abort();
        activeNavigationController = null;
      }
      navigationId += 1;
    }

    function setActiveSidebarPath(activePath) {
      if (!sidebarList) return;
      for (const link of sidebarList.querySelectorAll('.review-file-link')) {
        link.classList.toggle('is-active', link.dataset.filePath === activePath);
      }
    }

    function syncControlStates(sectionsOverride) {
      const fileSections = Array.isArray(sectionsOverride)
        ? sectionsOverride
        : sectionStatusesFromDom(docRoot);
      const fileState = computeFileButtonState(fileSections, branchFrozen);
      for (const btn of document.querySelectorAll('[data-mark-file-reviewed]')) {
        applyButtonState(btn, fileState);
      }
      for (const btn of document.querySelectorAll('[data-mark-section]')) {
        const sectionEl = btn.closest('section.review-section');
        const state = sectionEl ? sectionEl.dataset.sectionState : 'unreviewed';
        applyButtonState(btn, computeSectionButtonState(state, branchFrozen));
      }
      if (commentsUI) {
        commentsUI.syncControlStates(branchFrozen);
      }
    }

    function decorateSections(root) {
      for (const sectionEl of root.querySelectorAll('section.review-section')) {
        if (sectionEl.dataset.sectionBarBound) continue;
        sectionEl.dataset.sectionBarBound = '1';
        const state = sectionEl.dataset.sectionState || 'unreviewed';
        const level = Number.parseInt(sectionEl.dataset.headingLevel || '0', 10);
        const key = preservation.parseSectionKey(sectionEl);
        if (!key) continue;

        const bar = document.createElement('div');
        bar.className = 'review-section-bar';
        if (level === 0) {
          const label = document.createElement('span');
          label.className = 'review-section-label';
          label.textContent = 'Preamble';
          bar.appendChild(label);
        }

        const pill = document.createElement('span');
        pill.className = `review-section-status review-section-status-${state}`;
        pill.dataset.sectionStatusPill = '1';
        pill.textContent = sectionStatusLabel(state);
        bar.appendChild(pill);

        const button = document.createElement('button');
        button.type = 'button';
        button.className = 'review-mark-btn';
        button.dataset.markSection = '1';
        applyButtonState(button, computeSectionButtonState(state, branchFrozen));
        button.addEventListener('click', () => {
          if (branchFrozen) return;
          const currentStatus = sectionEl.dataset.sectionState || 'unreviewed';
          markReviewed(
            { kind: 'section', heading_path: key.heading_path, occurrence: key.occurrence },
            currentStatus !== 'reviewed',
          );
        });
        bar.appendChild(button);
        sectionEl.insertBefore(bar, sectionEl.firstChild);
      }
    }

    function isActiveMarkdownView(path, snapshotId) {
      return (
        shell.dataset.activePath === path &&
        shell.dataset.activeKind === 'markdown' &&
        activeSnapshotId === String(snapshotId)
      );
    }

    function applySectionStatuses(root, sections) {
      if (!root || !Array.isArray(sections)) return;
      const byKey = new Map(sections.map((sec) => [sec.key_id, sec.status]));
      for (const sectionEl of root.querySelectorAll('section.review-section')) {
        const status = byKey.get(sectionEl.dataset.sectionKey);
        if (!status) continue;
        sectionEl.dataset.sectionState = status;
        const pill = sectionEl.querySelector('[data-section-status-pill]');
        if (pill) {
          pill.className = `review-section-status review-section-status-${status}`;
          pill.textContent = sectionStatusLabel(status);
        }
        const button = sectionEl.querySelector('[data-mark-section]');
        if (button) {
          applyButtonState(button, computeSectionButtonState(status, branchFrozen));
        }
      }
      syncControlStates(sections);
    }

    function enhanceDocument(root, hash, preserveScroll) {
      decorateSections(root);
      if (media) media.bindPlantUmlDiagrams(root);
      bindPlantUmlToggles(root);
      if (commentsUI) commentsUI.enhanceDocument(root);
      if (media) {
        media.renderMath(root);
        media.renderMermaid(root, { idPrefix: 'review-mermaid-svg' });
      }
      if (!preserveScroll) {
        scrollToFragment(root, hash === undefined ? window.location.hash : hash, true);
      }
    }

    function bindHeaderActions(sectionsOverride) {
      const btn = document.querySelector('[data-mark-file-reviewed]');
      if (btn) {
        const fileSections = Array.isArray(sectionsOverride)
          ? sectionsOverride
          : sectionStatusesFromDom(docRoot);
        applyButtonState(btn, computeFileButtonState(fileSections, branchFrozen));
        if (!btn.dataset.bound) {
          btn.dataset.bound = '1';
          btn.addEventListener('click', () => {
            const current = computeFileButtonState(sectionStatusesFromDom(docRoot), branchFrozen);
            if (current.disabled) return;
            markReviewed({ kind: 'file' }, !current.allReviewed);
          });
        }
      }
      const metaWrap = document.getElementById('review-file-meta-wrap');
      if (commentsUI && metaWrap && shell.dataset.activePath) {
        commentsUI.decorateHeader(metaWrap, {
          path: shell.dataset.activePath,
          kind: shell.dataset.activeKind || '',
        });
      }
    }

    async function markReviewed(scope, reviewed) {
      const path = shell.dataset.activePath || '';
      if (!path || branchFrozen) return;
      const requestedSnapshotId = activeSnapshotId;
      const response = await fetch('/review/sections/reviewed', {
        method: 'POST',
        cache: 'no-store',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          path,
          scope,
          snapshot_id: Number.parseInt(requestedSnapshotId, 10),
          reviewed: Boolean(reviewed),
        }),
      });
      if (!response.ok) {
        showTransientError(
          await preservation.readErrorMessage(response, 'Could not update reviewed state.'),
        );
        return;
      }
      const data = await response.json();
      if (isActiveMarkdownView(path, requestedSnapshotId)) {
        applySectionStatuses(docRoot, data.sections);
      }
      loadSidebar().catch(() => {
        return;
      });
    }

    function showTransientError(message) {
      if (!bannersEl) return;
      const existing = bannersEl.querySelector('[data-banner-kind="error"]');
      if (existing) existing.remove();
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
      dismiss.addEventListener('click', () => banner.remove());
      banner.appendChild(dismiss);
      bannersEl.appendChild(banner);
    }

    function renderBranchBanner(branchError) {
      const banner = document.createElement('div');
      banner.className = 'review-banner review-banner-branch';
      banner.dataset.bannerKind = 'branch';
      const copy = document.createElement('span');
      copy.textContent = `Branch changed from ${activeBranch} to ${pendingBranch} — reload to switch context`;
      banner.appendChild(copy);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'review-banner-btn review-banner-btn-primary';
      btn.textContent = 'Switch Review Context';
      btn.addEventListener('click', () => {
        reloadContext().catch(() => {
          renderBanners('Could not switch review context.');
        });
      });
      banner.appendChild(btn);
      if (branchError) {
        const err = document.createElement('p');
        err.className = 'review-banner-inline-error';
        err.textContent = branchError;
        banner.appendChild(err);
      }
      bannersEl.appendChild(banner);
    }

    function renderUpdateBanner() {
      const banner = document.createElement('div');
      banner.className = 'review-banner review-banner-update';
      banner.dataset.bannerKind = 'update';
      const filesCount = pendingUpdate.changed_file_count;
      const secCount = pendingUpdate.updated_section_count;
      const filesLabel = `${filesCount} ${filesCount === 1 ? 'file' : 'files'}`;
      const secLabel = `${secCount} ${secCount === 1 ? 'section' : 'sections'}`;
      const copy = document.createElement('span');
      copy.textContent = pendingUpdate.head_changed
        ? `New commit ${pendingUpdate.short_head} (${filesLabel}, ${secLabel} updated)`
        : `Worktree updated (${filesLabel}, ${secLabel} updated)`;
      banner.appendChild(copy);
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'review-banner-btn review-banner-btn-primary';
      btn.textContent = 'Apply & Stay Here';
      btn.addEventListener('click', () => {
        applyLatestUpdate().catch(() => {
          showTransientError('Could not apply latest update.');
        });
      });
      banner.appendChild(btn);
      bannersEl.appendChild(banner);
    }

    function renderBanners(branchError) {
      if (!bannersEl) return;
      bannersEl.replaceChildren();
      if (branchFrozen && pendingBranch) renderBranchBanner(branchError);
      if (pendingUpdate) renderUpdateBanner();
    }

    async function applyLatestUpdate() {
      const filesRes = await fetchFiles(null);
      if (!filesRes.ok) {
        showTransientError('Could not fetch latest snapshot metadata.');
        return;
      }
      const filesData = await filesRes.json();
      const latestId = String(filesData.snapshot_id);
      const activePath = shell.dataset.activePath || '';

      if (!activePath) {
        commitActiveSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        return;
      }

      const saved = preservation.captureState(docRoot);
      const viewUrl = `/review/view/${encodeReviewPath(activePath)}?snapshot_id=${encodeURIComponent(latestId)}&format=json&token=${encodeURIComponent(token)}`;
      const viewRes = await fetch(viewUrl, { cache: 'no-store', headers: authHeaders() });
      if (viewRes.status === 404) {
        commitActiveSnapshot(latestId, filesData.head_sha);
        renderBanners();
        applySidebarData(filesData);
        renderEmptyState();
        window.history.replaceState({}, '', `/?token=${encodeURIComponent(token)}`);
        return;
      }
      if (!viewRes.ok) {
        showTransientError('Could not reload the active file for the latest snapshot.');
        return;
      }
      const viewData = await viewRes.json();
      commitActiveSnapshot(viewData.snapshot_id, filesData.head_sha || viewData.head_sha);
      shell.dataset.activeKind = viewData.kind;
      renderBanners();
      updateHeader(viewData);
      if (media) media.revokeMermaidBlobUrls(docRoot);
      docRoot.innerHTML = viewData.html;
      enhanceDocument(docRoot, window.location.hash, viewData.kind !== 'deleted');
      await refreshCommentsSafe();
      if (viewData.kind === 'deleted') {
        window.scrollTo(0, 0);
      } else {
        preservation.restoreState(docRoot, saved, highlightSourceTarget);
      }
      applySidebarData(filesData);

      const nextUrl = new URL(window.location.href);
      nextUrl.searchParams.set('snapshot_id', activeSnapshotId);
      if (token && !nextUrl.searchParams.has('token')) {
        nextUrl.searchParams.set('token', token);
      }
      window.history.replaceState({ reviewPath: activePath }, '', nextUrl.toString());
    }

    async function reloadContext() {
      reloadInFlight = true;
      try {
        const response = await fetch('/review/context/reload', {
          method: 'POST',
          cache: 'no-store',
          headers: authHeaders({ 'Content-Type': 'application/json' }),
          body: '{}',
        });
        if (!response.ok) {
          const message = await preservation.readErrorMessage(
            response,
            'Base branch is incompatible with the new branch.',
          );
          renderBanners(message);
          return;
        }
        const filesData = await response.json();
        syncBranchFreezeState(false, '');
        resetContextToSnapshot(filesData, true);
        renderBanners();
        applySidebarData(filesData);
        refreshCommentsSafe();
      } finally {
        reloadInFlight = false;
      }
    }

    async function refreshSectionStatusesInPlace() {
      const requestedPath = shell.dataset.activePath || '';
      if (!requestedPath || shell.dataset.activeKind !== 'markdown' || !docRoot) return;
      const requestedSnapshotId = activeSnapshotId;
      const viewUrl = `/review/view/${encodeReviewPath(requestedPath)}?snapshot_id=${encodeURIComponent(requestedSnapshotId)}&format=json&token=${encodeURIComponent(token)}`;
      const response = await fetch(viewUrl, { cache: 'no-store', headers: authHeaders() });
      if (!response.ok) return;
      const data = await response.json();
      if (data.sections && isActiveMarkdownView(requestedPath, requestedSnapshotId)) {
        applySectionStatuses(docRoot, data.sections);
      }
    }

    function renderEmptyState() {
      cancelActiveNavigation();
      delete shell.dataset.activePath;
      delete shell.dataset.activeKind;
      delete shell.dataset.activeRevision;
      document.title = `Lens Review: ${base}`;
      if (headerEl) {
        const heading = document.createElement('div');
        heading.className = 'review-file-heading';
        const title = document.createElement('h1');
        title.id = 'review-file-title';
        title.textContent = 'Select a file to review';
        heading.appendChild(title);
        const metaWrap = document.createElement('div');
        metaWrap.className = 'review-file-actions';
        metaWrap.id = 'review-file-meta-wrap';
        headerEl.replaceChildren(heading, metaWrap);
      }
      if (docRoot) {
        if (media) media.revokeMermaidBlobUrls(docRoot);
        const empty = document.createElement('div');
        empty.className = 'review-empty';
        empty.appendChild(
          document.createTextNode('Select a changed file from the sidebar to inspect it relative to '),
        );
        const code = document.createElement('code');
        code.textContent = base;
        empty.appendChild(code);
        empty.appendChild(document.createTextNode('.'));
        docRoot.replaceChildren(empty);
      }
      setActiveSidebarPath('');
      window.scrollTo(0, 0);
    }

    function updateHeader(data) {
      if (!headerEl) return;
      const heading = document.createElement('div');
      heading.className = 'review-file-heading';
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
      headerEl.replaceChildren(heading, metaWrap);
      bindHeaderActions(data.sections);
    }

    function renderGroup(titleText, entries, activePath) {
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
        link.href = `/review/view/${encodeReviewPath(entry.path)}?snapshot_id=${encodeURIComponent(activeSnapshotId)}&token=${encodeURIComponent(token)}`;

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

    function applySidebarData(data) {
      if (!sidebarList) return;
      const wasFrozen = branchFrozen;
      const branchChanged = Boolean(data.branch && data.branch !== activeBranch);
      if (branchChanged) resetContextToSnapshot(data, true);
      if (data.branch_frozen === true) {
        syncBranchFreezeState(true, data.pending_branch);
        activeBranch = data.branch;
        renderBanners();
      } else {
        syncBranchFreezeState(false, '');
        activeBranch = data.branch;
        if (branchChanged || wasFrozen) renderBanners();
      }
      base = data.base;
      if (String(data.snapshot_id) === activeSnapshotId) {
        activeHeadSha = data.head_sha || activeHeadSha;
        shell.dataset.headSha = activeHeadSha;
      }
      if (branchEl) branchEl.textContent = data.branch;
      if (baseEl) baseEl.textContent = data.base;
      if (headEl) headEl.textContent = data.short_head;
      const activePath = shell.dataset.activePath || '';
      const specs = renderGroup('Specs & Docs', data.specs_and_docs, activePath);
      const code = renderGroup('Code & Tests', data.code_and_tests, activePath);
      sidebarList.replaceChildren();
      if (!specs && !code) {
        const empty = document.createElement('p');
        empty.className = 'review-sidebar-empty';
        empty.textContent = `No changed files relative to ${data.base}`;
        sidebarList.appendChild(empty);
        return;
      }
      if (specs) sidebarList.appendChild(specs);
      if (code) sidebarList.appendChild(code);
    }

    function fetchFiles(snapshotId) {
      const params = new URLSearchParams();
      if (snapshotId) params.set('snapshot_id', snapshotId);
      params.set('token', token);
      return fetch(`/review/files?${params.toString()}`, {
        cache: 'no-store',
        headers: authHeaders(),
      });
    }

    async function loadSidebar() {
      if (!sidebarList) return null;
      if (branchFrozen) {
        await reconcileFromHead();
        return null;
      }
      const response = await fetchFiles(activeSnapshotId);
      if (response.status === 409) {
        await reconcileFromHead();
        return null;
      }
      if (!response.ok) return null;
      const data = await response.json();
      applySidebarData(data);
      return data;
    }

    async function reconcileFromHead() {
      try {
        const response = await fetchFiles(null);
        if (!response.ok) return;
        const data = await response.json();
        const wasFrozen = branchFrozen;
        if (data.branch && data.branch !== activeBranch) {
          applySidebarData(data);
          await refreshCommentsSafe();
          return;
        }
        if (wasFrozen && !data.branch_frozen && String(data.snapshot_id) !== activeSnapshotId) {
          resetContextToSnapshot(data, true);
          applySidebarData(data);
          await refreshCommentsSafe();
          return;
        }
        if (String(data.snapshot_id) === activeSnapshotId) {
          applySidebarData(data);
          refreshSectionStatusesInPlace().catch(() => {
            return;
          });
          await refreshCommentsSafe();
          return;
        }
        const existingSame =
          pendingUpdate && String(pendingUpdate.snapshot_id) === String(data.snapshot_id);
        pendingUpdate = {
          snapshot_id: data.snapshot_id,
          head_sha: data.head_sha,
          short_head: data.short_head,
          head_changed: Boolean(data.head_sha && data.head_sha !== activeHeadSha),
          changed_file_count:
            (data.specs_and_docs ? data.specs_and_docs.length : 0) +
            (data.code_and_tests ? data.code_and_tests.length : 0),
          updated_section_count: existingSame ? pendingUpdate.updated_section_count : 0,
        };
        if (Boolean(data.branch_frozen) !== wasFrozen) {
          syncBranchFreezeState(data.branch_frozen === true, data.pending_branch);
        }
        renderBanners();
        const pinnedRes = await fetchFiles(activeSnapshotId);
        if (pinnedRes.ok) {
          applySidebarData(await pinnedRes.json());
          refreshSectionStatusesInPlace().catch(() => {
            return;
          });
          await refreshCommentsSafe();
          return;
        }
        if (pinnedRes.status === 409) {
          resetContextToSnapshot(data, Boolean(shell.dataset.activePath));
          renderBanners();
          applySidebarData(data);
          await refreshCommentsSafe();
          return;
        }
        refreshSectionStatusesInPlace().catch(() => {
          return;
        });
        await refreshCommentsSafe();
      } catch (_error) {
        return;
      }
    }

    async function navigateToUrl(targetUrl, pushState) {
      if (!docRoot) return;
      cancelActiveNavigation();
      const requestId = navigationId;
      const controller = new AbortController();
      activeNavigationController = controller;

      const fetchUrl = new URL(targetUrl.toString());
      fetchUrl.searchParams.set('format', 'json');
      if (token && !fetchUrl.searchParams.has('token')) {
        fetchUrl.searchParams.set('token', token);
      }

      try {
        const response = await fetch(fetchUrl.toString(), {
          cache: 'no-store',
          signal: controller.signal,
          headers: authHeaders(),
        });
        if (requestId !== navigationId) return;
        if (!response.ok) {
          window.location.assign(targetUrl.toString());
          return;
        }
        const data = await response.json();
        if (requestId !== navigationId) return;
        activeSnapshotId = String(data.snapshot_id);
        shell.dataset.snapshotId = activeSnapshotId;
        if (data.head_sha) {
          activeHeadSha = data.head_sha;
          shell.dataset.headSha = activeHeadSha;
        }
        shell.dataset.activePath = data.path;
        shell.dataset.activeKind = data.kind;
        delete shell.dataset.activeRevision;
        document.title = `Lens Review: ${data.path}`;
        updateHeader(data);
        setActiveSidebarPath(data.path);
        if (media) media.revokeMermaidBlobUrls(docRoot);
        docRoot.innerHTML = data.html;
        if (pushState) {
          window.history.pushState({ reviewPath: data.path }, '', targetUrl.toString());
        }
        enhanceDocument(docRoot, targetUrl.hash, false);
      } catch (error) {
        if (error && error.name === 'AbortError') return;
        if (requestId !== navigationId) return;
        throw error;
      } finally {
        if (activeNavigationController === controller) {
          activeNavigationController = null;
        }
      }
    }

    async function handleStateSynced() {
      if (reloadInFlight) return;
      const data = await loadSidebar();
      if (reloadInFlight || !data) return;
      refreshSectionStatusesInPlace().catch(() => {
        return;
      });
      refreshCommentsSafe();
    }

    function handleSseEvent(type, data) {
      if (type === 'worktree_updated') {
        if (Number(data.snapshot_id) <= Number(activeSnapshotId)) return;
        data.head_changed = Boolean(data.head_sha && data.head_sha !== activeHeadSha);
        pendingUpdate = data;
        renderBanners();
        return;
      }
      if (type === 'branch_changed') {
        activeBranch = data.old_branch || activeBranch;
        syncBranchFreezeState(true, data.new_branch || pendingBranch);
        renderBanners();
        return;
      }
      if (type === 'state_synced') {
        handleStateSynced().catch(() => {
          return;
        });
        return;
      }
      if (type === 'resync') {
        reconcileFromHead();
      }
    }

    document.addEventListener('click', (event) => {
      if (
        event.defaultPrevented ||
        event.button !== 0 ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        event.altKey
      ) {
        return;
      }
      const link = event.target.closest('a[href]');
      if (!link || link.target === '_blank') return;
      let targetUrl;
      try {
        targetUrl = new URL(link.href, window.location.href);
      } catch (_error) {
        return;
      }
      if (
        targetUrl.origin !== window.location.origin ||
        !targetUrl.pathname.startsWith('/review/view/')
      ) {
        return;
      }
      if (token && !targetUrl.searchParams.has('token')) {
        targetUrl.searchParams.set('token', token);
      }
      event.preventDefault();
      navigateToUrl(targetUrl, true).catch(() => {
        window.location.assign(targetUrl.toString());
      });
    });

    window.addEventListener('popstate', () => {
      const current = new URL(window.location.href);
      if (current.pathname.startsWith('/review/view/')) {
        navigateToUrl(current, false).catch(() => {
          window.location.reload();
        });
      } else {
        renderEmptyState();
      }
    });

    window.addEventListener('hashchange', () => {
      if (docRoot) scrollToFragment(docRoot, window.location.hash, false);
    });

    if (commentsUI) {
      commentsUI.attach({
        token,
        docRoot,
        sidebarHeader,
        headerEl,
        getActivePath: () => shell.dataset.activePath || '',
        getActiveKind: () => shell.dataset.activeKind || '',
        getActiveSnapshotId: () => activeSnapshotId,
        getBranchFrozen: () => branchFrozen,
        authHeaders,
        showTransientError,
        loadSidebar,
      });
    }
    bindHeaderActions();
    renderBanners();
    if (docRoot) enhanceDocument(docRoot, undefined, false);
    refreshCommentsSafe();
    reconcileFromHead();
    if (sse) {
      sse.connect({
        token,
        onEvent: handleSseEvent,
        onReconnect: reconcileFromHead,
      });
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
