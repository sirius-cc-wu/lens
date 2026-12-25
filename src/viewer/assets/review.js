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
    if (rows.length === 0) return true;

    const pumlView = root.querySelector('[data-puml-view]');
    if (pumlView) {
      setPlantUmlMode(pumlView, 'source');
    }

    const start = Number.parseInt(match[1], 10);
    const end = match[2]
      ? Math.min(Number.parseInt(match[2], 10), rows.length)
      : Math.min(start, rows.length);
    if (!Number.isFinite(start) || !Number.isFinite(end) || start < 1 || start > end) {
      return true;
    }

    for (let line = start; line <= end; line += 1) {
      const row = root.querySelector(`#L${line}`);
      if (row) row.classList.add('source-line-targeted');
    }
    const firstRow = root.querySelector(`#L${start}`);
    if (firstRow && typeof firstRow.scrollIntoView === 'function') {
      firstRow.scrollIntoView({ block: 'center' });
    }
    return true;
  }

  function scrollToFragment(root, hash) {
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
      return;
    }
    if (!id) return;
    const target = document.getElementById(id);
    if (target && typeof target.scrollIntoView === 'function') {
      target.scrollIntoView({ block: 'start' });
    }
  }

  function enhanceDocument(root, hash) {
    bindPlantUmlDiagrams(root);
    bindPlantUmlToggles(root);
    renderMath(root);
    renderMermaid(root);
    scrollToFragment(root, hash === undefined ? window.location.hash : hash);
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
    const snapshotId = shell.dataset.snapshotId || '1';
    const base = shell.dataset.base || '';
    const sidebarList = document.getElementById('review-sidebar-list');
    const docRoot = document.getElementById('review-document');
    const headerEl = document.getElementById('review-file-header');
    const branchEl = document.getElementById('review-branch');
    const baseEl = document.getElementById('review-base');
    const headEl = document.getElementById('review-head');
    let navigationId = 0;
    let activeNavigationController = null;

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
      metaWrap.id = 'review-file-meta-wrap';
      if (data.line_count !== null && data.line_count !== undefined && data.byte_size !== null && data.byte_size !== undefined) {
        const meta = document.createElement('span');
        meta.className = 'review-file-meta';
        meta.textContent = `${data.line_count} lines • ${formatByteSize(data.byte_size)}`;
        metaWrap.appendChild(meta);
      }
      headerEl.replaceChildren(heading, metaWrap);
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
        link.href = `/review/view/${encodeReviewPath(entry.path)}?snapshot_id=${encodeURIComponent(snapshotId)}&token=${encodeURIComponent(token)}`;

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

        item.appendChild(link);
        list.appendChild(item);
      }
      section.appendChild(list);
      return section;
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
          headers: token ? { 'X-Lens-Token': token } : {},
        });
        if (requestId !== navigationId) return;
        if (!response.ok) {
          window.location.assign(targetUrl.toString());
          return;
        }
        const data = await response.json();
        if (requestId !== navigationId) return;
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
        enhanceDocument(docRoot, targetUrl.hash);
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

    async function loadSidebar() {
      if (!sidebarList) return;
      const response = await fetch(`/review/files?token=${encodeURIComponent(token)}`, {
        cache: 'no-store',
        headers: token ? { 'X-Lens-Token': token } : {},
      });
      if (!response.ok) return;
      const data = await response.json();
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
        scrollToFragment(docRoot, window.location.hash);
      }
    });

    if (docRoot) {
      enhanceDocument(docRoot);
    }
    loadSidebar().catch(() => {
      return;
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
