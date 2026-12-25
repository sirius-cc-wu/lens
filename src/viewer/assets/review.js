(function () {
  'use strict';

  function encodeReviewPath(relativePath) {
    return relativePath
      .split('/')
      .map((segment) =>
        encodeURIComponent(segment).replace(/[!'()*]/g, (ch) =>
          '%' + ch.charCodeAt(0).toString(16).toUpperCase()
        )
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

  function parseSectionKey(sectionEl) {
    const raw = sectionEl.dataset.sectionKey;
    if (!raw) return null;
    try {
      const parsed = JSON.parse(raw);
      if (Array.isArray(parsed) && parsed.length === 2 && Array.isArray(parsed[0])) {
        return { heading_path: parsed[0], occurrence: Number(parsed[1]) || 0 };
      }
    } catch (_error) {
      return null;
    }
    return null;
  }

  function bindPlantUmlDiagrams(root) {
    for (const image of root.querySelectorAll('[data-diagram]')) {
      if (image.dataset.diagramBound) continue;
      image.dataset.diagramBound = '1';
      const figure = image.closest('.diagram');
      if (!figure) continue;
      const errorEl = figure.querySelector('.diagram-error');
      const retry = figure.querySelector('[data-diagram-retry]');
      const source = figure.querySelector('.diagram-source');
      const revealFailure = () => {
        if (errorEl) errorEl.hidden = false;
        if (retry) retry.hidden = false;
        if (source) source.open = true;
      };
      if (retry) {
        retry.addEventListener('click', () => {
          if (errorEl) errorEl.hidden = true;
          retry.hidden = true;
          const retryUrl = new URL(image.src, window.location.origin);
          retryUrl.searchParams.set('retry', Date.now().toString());
          image.src = retryUrl.toString();
        });
      }
      image.addEventListener('error', revealFailure);
      if (image.complete && image.naturalWidth === 0) {
        revealFailure();
      }
    }
  }

  function createSpanMathError(source) {
    const container = document.createElement('span');
    container.className = 'math-error';
    container.title = 'Formula rendering failed';
    container.appendChild(document.createTextNode('Formula error: '));
    const code = document.createElement('code');
    code.textContent = source;
    container.appendChild(code);
    return container;
  }

  function renderMathSpan(el, displayMode) {
    const source = el.textContent;
    try {
      window.katex.render(source, el, {
        displayMode,
        throwOnError: false,
        trust: false,
        maxSize: 500,
        maxExpand: 1000,
        strict: 'warn',
      });
      if (el.querySelector('.katex-error')) {
        el.replaceChildren(createSpanMathError(source));
      }
    } catch (_error) {
      el.replaceChildren(createSpanMathError(source));
    }
  }

  function renderMathBlock(container) {
    const target = container.querySelector('.math-target');
    const errorMsg = container.querySelector('.math-error');
    const details = container.querySelector('.math-source');
    const codeEl = details ? details.querySelector('code') : null;
    const source = codeEl ? codeEl.textContent : '';
    if (!target) return;

    try {
      window.katex.render(source, target, {
        displayMode: true,
        throwOnError: false,
        trust: false,
        maxSize: 500,
        maxExpand: 1000,
        strict: 'warn',
      });
      if (target.querySelector('.katex-error')) {
        target.hidden = true;
        if (errorMsg) errorMsg.hidden = false;
        if (details) details.open = true;
      }
    } catch (_error) {
      target.hidden = true;
      if (errorMsg) errorMsg.hidden = false;
      if (details) details.open = true;
    }
  }

  function renderMath(root) {
    const engine = window.katex;
    if (!engine || typeof engine.render !== 'function') return;
    try {
      for (const el of root.querySelectorAll('[data-math-inline]')) {
        renderMathSpan(el, false);
      }
      for (const el of root.querySelectorAll('[data-math-display]')) {
        renderMathSpan(el, true);
      }
      for (const el of root.querySelectorAll('[data-math-block]')) {
        renderMathBlock(el);
      }
    } catch (_error) {
      return;
    }
  }

  function prepareStandaloneSvg(svgText) {
    if (typeof DOMParser === 'undefined' || typeof XMLSerializer === 'undefined') {
      return svgText;
    }
    const parser = new DOMParser();
    const doc = parser.parseFromString(svgText, 'image/svg+xml');
    const svgEl = doc.documentElement;
    if (!svgEl || svgEl.nodeName !== 'svg') {
      return svgText;
    }
    svgEl.style.maxWidth = '';
    svgEl.setAttribute('width', '100%');
    svgEl.setAttribute('height', '100%');
    if (!svgEl.style.backgroundColor) {
      svgEl.style.backgroundColor = '#ffffff';
    }
    return new XMLSerializer().serializeToString(svgEl);
  }

  let mermaidInitialized = false;
  let mermaidCounter = 0;

  function renderMermaid(root) {
    const engine = window.mermaid;
    if (!engine || typeof engine.render !== 'function') return;
    if (!mermaidInitialized && typeof engine.initialize === 'function') {
      engine.initialize({
        startOnLoad: false,
        securityLevel: 'strict',
        theme: 'neutral',
        suppressErrorRendering: true,
        secure: [
          'secure',
          'securityLevel',
          'startOnLoad',
          'maxTextSize',
          'suppressErrorRendering',
          'maxEdges',
          'fontFamily',
          'themeCSS',
          'altFontFamily',
          'themeVariables',
        ],
      });
      mermaidInitialized = true;
    }

    for (const container of root.querySelectorAll('[data-mermaid-container]')) {
      const target = container.querySelector('.mermaid-target');
      const openLink = container.querySelector('[data-mermaid-open]');
      const errorMsg = container.querySelector('.diagram-error');
      const details = container.querySelector('.diagram-source');
      const codeEl = details ? details.querySelector('code') : null;
      const source = codeEl ? codeEl.textContent : '';
      if (!target) continue;
      const id = `review-mermaid-svg-${++mermaidCounter}`;
      try {
        const renderPromise = engine.render(id, source);
        if (renderPromise && typeof renderPromise.then === 'function') {
          renderPromise
            .then(({ svg }) => {
              if (!target.isConnected) return;
              target.innerHTML = svg;
              if (openLink) {
                try {
                  if (openLink.dataset.blobUrl) {
                    URL.revokeObjectURL(openLink.dataset.blobUrl);
                  }
                  const blob = new Blob([prepareStandaloneSvg(svg)], {
                    type: 'image/svg+xml;charset=utf-8',
                  });
                  const blobUrl = URL.createObjectURL(blob);
                  openLink.href = blobUrl;
                  openLink.dataset.blobUrl = blobUrl;
                  openLink.hidden = false;
                } catch (_blobError) {
                  openLink.hidden = true;
                }
              }
            })
            .catch(() => {
              if (!target.isConnected) return;
              target.hidden = true;
              if (openLink) openLink.hidden = true;
              if (errorMsg) errorMsg.hidden = false;
              if (details) details.open = true;
            });
        }
      } catch (_error) {
        target.hidden = true;
        if (openLink) openLink.hidden = true;
        if (errorMsg) errorMsg.hidden = false;
        if (details) details.open = true;
      }
    }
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

  function revokeMermaidBlobUrls(root) {
    for (const link of root.querySelectorAll('[data-mermaid-open]')) {
      if (link.dataset.blobUrl) {
        URL.revokeObjectURL(link.dataset.blobUrl);
        delete link.dataset.blobUrl;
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
    if (pumlView) {
      setPlantUmlMode(pumlView, 'source');
    }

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
    if (!matchedAny) {
      return false;
    }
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
    if (highlightSourceTarget(root, hash)) {
      return;
    }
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

    const sidebarList = document.getElementById('review-sidebar-list');
    const docRoot = document.getElementById('review-document');
    const headerEl = document.getElementById('review-file-header');
    const bannersEl = document.getElementById('review-banners');
    const branchEl = document.getElementById('review-branch');
    const baseEl = document.getElementById('review-base');
    const headEl = document.getElementById('review-head');
    let navigationId = 0;
    let activeNavigationController = null;
    let eventSource = null;
    let reconnectDelayMs = 500;
    let reconnectTimer = null;
    let hasConnectedOnce = false;
    let disconnected = false;

    const commentsUI = window.LensReviewComments || null;

    function authHeaders(extra) {
      const headers = Object.assign({}, extra || {});
      if (token) headers['X-Lens-Token'] = token;
      return headers;
    }

    function syncBranchFreezeState(frozen, nextPendingBranch) {
      branchFrozen = Boolean(frozen);
      pendingBranch = branchFrozen ? (nextPendingBranch || '') : '';
      shell.dataset.branchFrozen = branchFrozen ? 'true' : 'false';
      if (pendingBranch) {
        shell.dataset.pendingBranch = pendingBranch;
      } else {
        delete shell.dataset.pendingBranch;
      }
      syncControlStates();
    }

    function resetContextToSnapshot(data, clearActiveView) {
      pendingUpdate = null;
      activeBranch = data.branch;
      activeSnapshotId = String(data.snapshot_id);
      activeHeadSha = data.head_sha || '';
      base = data.base;
      shell.dataset.branch = activeBranch;
      shell.dataset.snapshotId = activeSnapshotId;
      shell.dataset.headSha = activeHeadSha;
      shell.dataset.base = base;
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

    function syncControlStates() {
      for (const btn of document.querySelectorAll('[data-mark-file-reviewed]')) {
        btn.disabled = branchFrozen;
      }
      for (const btn of document.querySelectorAll('[data-mark-section]')) {
        const sectionEl = btn.closest('section.review-section');
        const state = sectionEl ? sectionEl.dataset.sectionState : '';
        btn.disabled = branchFrozen || state === 'reviewed';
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
        const key = parseSectionKey(sectionEl);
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
        button.textContent = state === 'reviewed' ? 'Reviewed' : 'Mark Reviewed';
        button.disabled = state === 'reviewed' || branchFrozen;
        button.addEventListener('click', () => {
          markReviewed({ kind: 'section', heading_path: key.heading_path, occurrence: key.occurrence });
        });
        bar.appendChild(button);

        sectionEl.insertBefore(bar, sectionEl.firstChild);
      }
    }

    function applySectionStatuses(root, sections) {
      if (!root || !Array.isArray(sections)) return;
      const byKey = new Map();
      for (const sec of sections) {
        byKey.set(sec.key_id, sec.status);
      }
      for (const sectionEl of root.querySelectorAll('section.review-section')) {
        const keyId = sectionEl.dataset.sectionKey;
        const status = byKey.get(keyId);
        if (!status) continue;
        sectionEl.dataset.sectionState = status;
        const pill = sectionEl.querySelector('[data-section-status-pill]');
        if (pill) {
          pill.className = `review-section-status review-section-status-${status}`;
          pill.textContent = sectionStatusLabel(status);
        }
        const button = sectionEl.querySelector('[data-mark-section]');
        if (button) {
          button.textContent = status === 'reviewed' ? 'Reviewed' : 'Mark Reviewed';
          button.disabled = status === 'reviewed' || branchFrozen;
        }
      }
    }

    function enhanceDocument(root, hash, preserveScroll) {
      decorateSections(root);
      bindPlantUmlDiagrams(root);
      bindPlantUmlToggles(root);
      if (commentsUI) {
        commentsUI.enhanceDocument(root);
      }
      renderMath(root);
      renderMermaid(root);
      if (!preserveScroll) {
        scrollToFragment(root, hash === undefined ? window.location.hash : hash, true);
      }
    }

    function bindHeaderActions() {
      const btn = document.querySelector('[data-mark-file-reviewed]');
      if (btn && !btn.dataset.bound) {
        btn.dataset.bound = '1';
        btn.disabled = branchFrozen;
        btn.addEventListener('click', () => {
          markReviewed({ kind: 'file' });
        });
      }
      const metaWrap = document.getElementById('review-file-meta-wrap');
      if (commentsUI && metaWrap && shell.dataset.activePath) {
        commentsUI.decorateHeader(metaWrap, {
          path: shell.dataset.activePath,
          kind: shell.dataset.activeKind || '',
        });
      }
    }

    async function markReviewed(scope) {
      const path = shell.dataset.activePath || '';
      if (!path || branchFrozen) return;
      const response = await fetch('/review/sections/reviewed', {
        method: 'POST',
        cache: 'no-store',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: JSON.stringify({
          path,
          scope,
          snapshot_id: Number.parseInt(activeSnapshotId, 10),
        }),
      });
      if (!response.ok) {
        let message = 'Could not update reviewed state.';
        try {
          const err = await response.json();
          if (err && err.message) message = err.message;
        } catch (_err) {
          message = 'Could not update reviewed state.';
        }
        showTransientError(message);
        return;
      }
      const data = await response.json();
      applySectionStatuses(docRoot, data.sections);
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

    function renderBanners(branchError) {
      if (!bannersEl) return;
      bannersEl.replaceChildren();

      if (branchFrozen && pendingBranch) {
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

      if (pendingUpdate) {
        const banner = document.createElement('div');
        banner.className = 'review-banner review-banner-update';
        banner.dataset.bannerKind = 'update';
        const filesCount = pendingUpdate.changed_file_count;
        const secCount = pendingUpdate.updated_section_count;
        const filesLabel = `${filesCount} ${filesCount === 1 ? 'file' : 'files'}`;
        const secLabel = `${secCount} ${secCount === 1 ? 'section' : 'sections'}`;
        const copy = document.createElement('span');
        if (pendingUpdate.head_changed) {
          copy.textContent = `New commit ${pendingUpdate.short_head} (${filesLabel}, ${secLabel} updated)`;
        } else {
          copy.textContent = `Worktree updated (${filesLabel}, ${secLabel} updated)`;
        }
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
    }

    function capturePreservationState() {
      const openDetails = [];
      const draftValues = new Map();
      let anchor = null;

      if (docRoot) {
        const detailsList = docRoot.querySelectorAll('details');
        detailsList.forEach((details, index) => {
          if (!details.open) return;
          const summary = details.querySelector('summary');
          const section = details.closest('section.review-section');
          openDetails.push({
            key: details.dataset.detailsKey || '',
            sectionKey: section ? section.dataset.sectionKey || '' : '',
            summaryText: summary ? summary.textContent.trim() : '',
            index,
          });
        });

        for (const field of docRoot.querySelectorAll('[data-draft-key]')) {
          const draftKey = field.dataset.draftKey;
          if (!draftKey) continue;
          draftValues.set(draftKey, {
            value: field.value,
            focused: document.activeElement === field,
            selectionStart: typeof field.selectionStart === 'number' ? field.selectionStart : null,
            selectionEnd: typeof field.selectionEnd === 'number' ? field.selectionEnd : null,
          });
        }

        if (/^#L\d+(?:-L\d+)?$/.test(window.location.hash)) {
          anchor = { kind: 'line', hash: window.location.hash };
        } else {
          const sections = Array.from(docRoot.querySelectorAll('section.review-section'));
          let best = null;
          for (const sec of sections) {
            const rect = sec.getBoundingClientRect();
            if (rect.top <= 140) best = sec;
          }
          if (!best && sections.length > 0 && window.scrollY > 40) {
            best = sections[0];
          }
          if (best) {
            const parsed = parseSectionKey(best);
            if (parsed) {
              anchor = {
                kind: 'section',
                heading_path: parsed.heading_path,
                occurrence: parsed.occurrence,
                offsetTop: best.getBoundingClientRect().top,
              };
            }
          }
        }
      }

      return {
        scrollX: window.scrollX,
        scrollY: window.scrollY,
        openDetails,
        draftValues,
        anchor,
      };
    }

    function restorePreservationState(saved) {
      if (!docRoot || !saved) return;

      const detailsList = Array.from(docRoot.querySelectorAll('details'));
      for (const item of saved.openDetails) {
        let match = null;
        if (item.key) {
          match = detailsList.find((d) => d.dataset.detailsKey === item.key);
        }
        if (!match && item.summaryText) {
          match = detailsList.find((d) => {
            const section = d.closest('section.review-section');
            const summary = d.querySelector('summary');
            return (
              (!item.sectionKey || (section && section.dataset.sectionKey === item.sectionKey)) &&
              summary &&
              summary.textContent.trim() === item.summaryText
            );
          });
        }
        if (!match && item.index < detailsList.length) {
          match = detailsList[item.index];
        }
        if (match) match.open = true;
      }

      for (const field of docRoot.querySelectorAll('[data-draft-key]')) {
        const stored = saved.draftValues.get(field.dataset.draftKey);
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

      if (saved.anchor && saved.anchor.kind === 'line') {
        if (!highlightSourceTarget(docRoot, saved.anchor.hash)) {
          window.scrollTo(0, 0);
        }
        return;
      }

      if (saved.anchor && saved.anchor.kind === 'section') {
        const sections = Array.from(docRoot.querySelectorAll('section.review-section'));
        const exactKey = JSON.stringify([saved.anchor.heading_path, saved.anchor.occurrence]);
        const exact = sections.find((s) => s.dataset.sectionKey === exactKey);
        if (exact) {
          const offsetTop = typeof saved.anchor.offsetTop === 'number' ? saved.anchor.offsetTop : null;
          if (offsetTop !== null) {
            window.scrollTo(
              saved.scrollX,
              Math.max(0, window.scrollY + exact.getBoundingClientRect().top - offsetTop)
            );
          } else {
            window.scrollTo(saved.scrollX, saved.scrollY);
          }
          return;
        }
        let path = saved.anchor.heading_path.slice();
        while (path.length > 0) {
          path.pop();
          const parentKey = JSON.stringify([path, 0]);
          const parentEl = sections.find((s) => {
            if (s.dataset.sectionKey === parentKey) return true;
            const parsed = parseSectionKey(s);
            return (
              parsed &&
              parsed.heading_path.length === path.length &&
              parsed.heading_path.every((seg, idx) => seg === path[idx])
            );
          });
          if (parentEl && typeof parentEl.scrollIntoView === 'function') {
            parentEl.scrollIntoView({ block: 'start' });
            return;
          }
        }
        window.scrollTo(0, 0);
        return;
      }

      window.scrollTo(saved.scrollX, saved.scrollY);
    }

    async function applyLatestUpdate() {
      const filesRes = await fetch(`/review/files?token=${encodeURIComponent(token)}`, {
        cache: 'no-store',
        headers: authHeaders(),
      });
      if (!filesRes.ok) {
        showTransientError('Could not fetch latest snapshot metadata.');
        return;
      }
      const filesData = await filesRes.json();
      const latestId = String(filesData.snapshot_id);
      const activePath = shell.dataset.activePath || '';

      if (!activePath) {
        activeSnapshotId = latestId;
        activeHeadSha = filesData.head_sha || activeHeadSha;
        shell.dataset.snapshotId = activeSnapshotId;
        shell.dataset.headSha = activeHeadSha;
        pendingUpdate = null;
        renderBanners();
        applySidebarData(filesData);
        return;
      }

      const saved = capturePreservationState();
      const viewUrl = `/review/view/${encodeReviewPath(activePath)}?snapshot_id=${encodeURIComponent(latestId)}&format=json&token=${encodeURIComponent(token)}`;
      const viewRes = await fetch(viewUrl, {
        cache: 'no-store',
        headers: authHeaders(),
      });
      if (viewRes.status === 404) {
        activeSnapshotId = latestId;
        activeHeadSha = filesData.head_sha || activeHeadSha;
        shell.dataset.snapshotId = activeSnapshotId;
        shell.dataset.headSha = activeHeadSha;
        pendingUpdate = null;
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
      activeSnapshotId = String(viewData.snapshot_id);
      activeHeadSha = filesData.head_sha || viewData.head_sha || activeHeadSha;
      shell.dataset.snapshotId = activeSnapshotId;
      shell.dataset.headSha = activeHeadSha;
      shell.dataset.activeKind = viewData.kind;
      pendingUpdate = null;
      renderBanners();
      updateHeader(viewData);
      revokeMermaidBlobUrls(docRoot);
      docRoot.innerHTML = viewData.html;
      enhanceDocument(docRoot, window.location.hash, viewData.kind !== 'deleted');
      if (commentsUI) {
        commentsUI.refreshComments().catch(() => {
          return;
        });
      }
      if (viewData.kind === 'deleted') {
        window.scrollTo(0, 0);
      } else {
        restorePreservationState(saved);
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
      const response = await fetch('/review/context/reload', {
        method: 'POST',
        cache: 'no-store',
        headers: authHeaders({ 'Content-Type': 'application/json' }),
        body: '{}',
      });
      if (!response.ok) {
        let message = 'Base branch is incompatible with the new branch.';
        try {
          const err = await response.json();
          if (err && err.message) message = err.message;
        } catch (_err) {
          message = 'Base branch is incompatible with the new branch.';
        }
        renderBanners(message);
        return;
      }
      const filesData = await response.json();
      syncBranchFreezeState(false, '');
      resetContextToSnapshot(filesData, true);
      renderBanners();
      applySidebarData(filesData);
      if (commentsUI) {
        commentsUI.refreshComments().catch(() => {
          return;
        });
      }
    }

    async function refreshSectionStatusesInPlace() {
      const activePath = shell.dataset.activePath || '';
      if (!activePath || shell.dataset.activeKind !== 'markdown' || !docRoot) return;
      const viewUrl = `/review/view/${encodeReviewPath(activePath)}?snapshot_id=${encodeURIComponent(activeSnapshotId)}&format=json&token=${encodeURIComponent(token)}`;
      const response = await fetch(viewUrl, {
        cache: 'no-store',
        headers: authHeaders(),
      });
      if (!response.ok) return;
      const data = await response.json();
      if (data.sections) {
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
        revokeMermaidBlobUrls(docRoot);
        const empty = document.createElement('div');
        empty.className = 'review-empty';
        empty.appendChild(
          document.createTextNode('Select a changed file from the sidebar to inspect it relative to ')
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
        if (data.old_path) {
          heading.appendChild(buildRenamedFrom(data.old_path));
        }
      }
      const metaWrap = document.createElement('div');
      metaWrap.className = 'review-file-actions';
      metaWrap.id = 'review-file-meta-wrap';
      if (data.line_count !== null && data.line_count !== undefined && data.byte_size !== null && data.byte_size !== undefined) {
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
        markBtn.textContent = 'Mark File Reviewed';
        markBtn.disabled = branchFrozen;
        metaWrap.appendChild(markBtn);
      }
      headerEl.replaceChildren(heading, metaWrap);
      bindHeaderActions();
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
        name.textContent = entry.path;
        row.appendChild(name);
        row.appendChild(buildStatusBadge(entry.status));
        link.appendChild(row);

        if (entry.old_path) {
          link.appendChild(buildRenamedFrom(entry.old_path));
        }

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
        if (badges.childNodes.length > 0) {
          link.appendChild(badges);
        }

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
      if (branchChanged) {
        resetContextToSnapshot(data, true);
      }
      if (data.branch_frozen === true) {
        syncBranchFreezeState(true, data.pending_branch);
        activeBranch = data.branch;
        renderBanners();
      } else {
        syncBranchFreezeState(false, '');
        activeBranch = data.branch;
        if (branchChanged || wasFrozen) {
          renderBanners();
        }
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

    async function fetchFiles(snapshotId) {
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
        reconcileFromHead();
        return null;
      }
      const response = await fetchFiles(activeSnapshotId);
      if (response.status === 409) {
        reconcileFromHead();
        return null;
      }
      if (!response.ok) return null;
      const data = await response.json();
      applySidebarData(data);
      return data;
    }

    function reconcileFromHead() {
      fetchFiles(null)
        .then(async (response) => {
          if (!response.ok) return;
          const data = await response.json();
          const wasFrozen = branchFrozen;
          const branchChanged = Boolean(data.branch && data.branch !== activeBranch);
          if (branchChanged) {
            applySidebarData(data);
            if (commentsUI) {
              commentsUI.refreshComments().catch(() => {
                return;
              });
            }
            return;
          }
          if (wasFrozen && !data.branch_frozen && String(data.snapshot_id) !== activeSnapshotId) {
            resetContextToSnapshot(data, true);
            applySidebarData(data);
            if (commentsUI) {
              commentsUI.refreshComments().catch(() => {
                return;
              });
            }
            return;
          }
          const freezeChanged = Boolean(data.branch_frozen) !== wasFrozen;
          if (String(data.snapshot_id) !== activeSnapshotId) {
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
            if (freezeChanged) {
              syncBranchFreezeState(data.branch_frozen === true, data.pending_branch);
            }
            renderBanners();
            const pinnedRes = await fetchFiles(activeSnapshotId);
            if (pinnedRes.ok) {
              applySidebarData(await pinnedRes.json());
            } else if (pinnedRes.status === 409) {
              resetContextToSnapshot(data, Boolean(shell.dataset.activePath));
              renderBanners();
              applySidebarData(data);
              if (commentsUI) {
                commentsUI.refreshComments().catch(() => {
                  return;
                });
              }
              return;
            }
          } else {
            applySidebarData(data);
          }
          refreshSectionStatusesInPlace().catch(() => {
            return;
          });
          if (commentsUI) {
            commentsUI.refreshComments().catch(() => {
              return;
            });
          }
        })
        .catch(() => {
          return;
        });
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
        revokeMermaidBlobUrls(docRoot);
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

    function connectEvents() {
      if (typeof EventSource === 'undefined') return;
      if (eventSource) {
        eventSource.close();
        eventSource = null;
      }
      const source = new EventSource(`/review/events?token=${encodeURIComponent(token)}`);
      eventSource = source;

      source.addEventListener('open', () => {
        reconnectDelayMs = 500;
        if (hasConnectedOnce && disconnected) {
          disconnected = false;
          reconcileFromHead();
        }
        hasConnectedOnce = true;
      });

      source.addEventListener('worktree_updated', (event) => {
        try {
          const data = JSON.parse(event.data);
          if (Number(data.snapshot_id) <= Number(activeSnapshotId)) return;
          data.head_changed = Boolean(data.head_sha && data.head_sha !== activeHeadSha);
          pendingUpdate = data;
          renderBanners();
        } catch (_err) {
          return;
        }
      });

      source.addEventListener('branch_changed', (event) => {
        try {
          const payload = JSON.parse(event.data);
          activeBranch = payload.old_branch || activeBranch;
          syncBranchFreezeState(true, payload.new_branch || pendingBranch);
          renderBanners();
        } catch (_err) {
          return;
        }
      });

      source.addEventListener('state_synced', () => {
        loadSidebar().catch(() => {
          return;
        });
        refreshSectionStatusesInPlace().catch(() => {
          return;
        });
        if (commentsUI) {
          commentsUI.refreshComments().catch(() => {
            return;
          });
        }
      });

      source.addEventListener('resync', () => {
        reconcileFromHead();
      });

      source.addEventListener('error', () => {
        disconnected = true;
        source.close();
        if (eventSource === source) eventSource = null;
        if (reconnectTimer) return;
        const delay = reconnectDelayMs;
        reconnectDelayMs = Math.min(reconnectDelayMs * 2, 10000);
        reconnectTimer = window.setTimeout(() => {
          reconnectTimer = null;
          connectEvents();
        }, delay);
      });
    }

    document.addEventListener('click', (event) => {
      if (event.defaultPrevented || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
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
      if (targetUrl.origin !== window.location.origin || !targetUrl.pathname.startsWith('/review/view/')) {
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
      if (docRoot) {
        scrollToFragment(docRoot, window.location.hash, false);
      }
    });

    if (commentsUI) {
      commentsUI.attach({
        token,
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
    if (docRoot) {
      enhanceDocument(docRoot, undefined, false);
    }
    if (commentsUI) {
      commentsUI.refreshComments().catch(() => {
        return;
      });
    }
    reconcileFromHead();
    connectEvents();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
