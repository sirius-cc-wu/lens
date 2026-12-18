for (const image of document.querySelectorAll('[data-diagram]')) {
  const revealFailure = () => {
    const figure = image.closest('.diagram');
    figure.querySelector('.diagram-error').hidden = false;
    figure.querySelector('[data-diagram-retry]').hidden = false;
    figure.querySelector('.diagram-source').open = true;
  };
  const retry = image.closest('.diagram').querySelector('[data-diagram-retry]');
  retry.addEventListener('click', () => {
    image.closest('.diagram').querySelector('.diagram-error').hidden = true;
    retry.hidden = true;
    const retryUrl = new URL(image.src, window.location.origin);
    retryUrl.searchParams.set('retry', Date.now().toString());
    image.src = retryUrl.toString();
  });
  image.addEventListener('error', revealFailure);
  if (image.complete && image.naturalWidth === 0) {
    revealFailure();
  }
}

function prepareStandaloneSvg(svgText) {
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

function renderMath() {
  const engine = window.katex;
  if (!engine || typeof engine.render !== 'function') return;

  for (const el of document.querySelectorAll('[data-math-inline]')) {
    renderMathSpan(el, false);
  }
  for (const el of document.querySelectorAll('[data-math-display]')) {
    renderMathSpan(el, true);
  }
  for (const el of document.querySelectorAll('[data-math-block]')) {
    renderMathBlock(el);
  }
}

try {
  renderMath();
} catch (_error) {
  // A malformed formula or render failure never blanks the document or blocks diagrams.
}

if (typeof mermaid !== 'undefined') {
  mermaid.initialize({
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

  let mermaidCounter = 0;
  for (const container of document.querySelectorAll('[data-mermaid-container]')) {
    const target = container.querySelector('.mermaid-target');
    const openLink = container.querySelector('[data-mermaid-open]');
    const errorMsg = container.querySelector('.diagram-error');
    const details = container.querySelector('.diagram-source');
    const source = details ? details.querySelector('code').textContent : '';
    const id = `mermaid-svg-${++mermaidCounter}`;

    try {
      const renderPromise = mermaid.render(id, source);
      if (renderPromise && typeof renderPromise.then === 'function') {
        renderPromise
          .then(({ svg }) => {
            target.innerHTML = svg;
            if (openLink) {
              try {
                if (openLink.dataset.blobUrl) {
                  URL.revokeObjectURL(openLink.dataset.blobUrl);
                }
                const adaptedSvg = prepareStandaloneSvg(svg);
                const blob = new Blob([adaptedSvg], { type: 'image/svg+xml;charset=utf-8' });
                const blobUrl = URL.createObjectURL(blob);
                openLink.href = blobUrl;
                openLink.dataset.blobUrl = blobUrl;
                openLink.hidden = false;
              } catch (_blobError) {
                openLink.hidden = true;
              }
            }
          })
          .catch((_error) => {
            target.hidden = true;
            if (openLink) {
              openLink.hidden = true;
            }
            errorMsg.hidden = false;
            details.open = true;
          });
      }
    } catch (_error) {
      target.hidden = true;
      if (openLink) {
        openLink.hidden = true;
      }
      errorMsg.hidden = false;
      details.open = true;
    }
  }
}

const documentView = document.querySelector('[data-document-id][data-document-revision]');
if (documentView) {
  const documentId = documentView.dataset.documentId;
  const sessionToken = documentView.dataset.sessionToken;
  let revision = documentView.dataset.documentRevision;
  let reloading = false;

  window.setInterval(async () => {
    try {
      const tokenParam = sessionToken ? `?token=${encodeURIComponent(sessionToken)}` : '';
      const response = await fetch(`/revisions/${encodeURIComponent(documentId)}${tokenParam}`, { cache: 'no-store' });
      if (!response.ok) return;
      const currentRevision = await response.text();
      if (currentRevision !== revision && !reloading) {
        reloading = true;
        window.location.reload();
      }
    } catch {
      // Retain the readable document and try again on the next interval.
    }
  }, 500);
}

const sourceView = document.querySelector('[data-source-path][data-source-revision]');
if (sourceView) {
  const sourcePath = sourceView.dataset.sourcePath;
  const sessionToken = sourceView.dataset.sessionToken;
  const revision = sourceView.dataset.sourceRevision;
  let reloading = false;
  let inFlight = false;

  window.setInterval(async () => {
    if (reloading || inFlight) return;
    inFlight = true;
    try {
      const tokenParam = sessionToken ? `?token=${encodeURIComponent(sessionToken)}` : '';
      const response = await fetch(`/source-revisions/${encodeURIComponent(sourcePath)}${tokenParam}`, { cache: 'no-store' });
      if (!response.ok) return;
      const currentRevision = await response.text();
      if (currentRevision !== revision && !reloading) {
        reloading = true;
        window.location.reload();
      }
    } catch {
      return;
    } finally {
      inFlight = false;
    }
  }, 500);
}

function highlightSourceRange() {
  for (const row of document.querySelectorAll('.source-table tr.source-line-targeted')) {
    row.classList.remove('source-line-targeted');
  }

  const match = window.location.hash.match(/^#L(\d+)-L(\d+)$/);
  if (!match) return;

  const rows = document.querySelectorAll('.source-table tbody tr');
  if (rows.length === 0) return;

  const start = Number.parseInt(match[1], 10);
  const end = Math.min(Number.parseInt(match[2], 10), rows.length);
  if (!Number.isFinite(start) || !Number.isFinite(end) || start < 1 || start > end) {
    return;
  }

  for (let line = start; line <= end; line += 1) {
    const row = document.getElementById(`L${line}`);
    if (row) {
      row.classList.add('source-line-targeted');
    }
  }

  const firstRow = document.getElementById(`L${start}`);
  if (firstRow) {
    firstRow.scrollIntoView({ block: 'center' });
  }
}

highlightSourceRange();
window.addEventListener('hashchange', highlightSourceRange);

document.addEventListener('click', (event) => {
  const link = event.target.closest('a[href]');
  if (!link) return;
  const href = link.getAttribute('href');
  if (!href || href.startsWith('#') || href.startsWith('javascript:') || href.startsWith('mailto:') || href.startsWith('blob:')) {
    return;
  }
  const documentView = document.querySelector('[data-session-token]');
  const token = documentView ? documentView.dataset.sessionToken : null;
  if (!token) return;

  try {
    const url = new URL(link.href, window.location.href);
    if (url.origin === window.location.origin && !url.searchParams.has('token')) {
      url.searchParams.set('token', token);
      link.href = url.toString();
    }
  } catch {
    // Retain authored destination on URL parse failure.
  }
});
