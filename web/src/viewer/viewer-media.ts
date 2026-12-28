const KATEX_BASE_OPTIONS: Readonly<KatexRenderOptions> = Object.freeze({
  throwOnError: false,
  trust: false,
  maxSize: 500,
  maxExpand: 1000,
  strict: 'warn',
});

const MERMAID_CONFIG = Object.freeze({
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

let mermaidInitialized = false;
let mermaidCounter = 0;

function bindPlantUmlDiagrams(root?: ParentNode | null): void {
  const scope = root || document;
  for (const image of scope.querySelectorAll<HTMLImageElement>('[data-diagram]')) {
    if (image.dataset.diagramBound) continue;
    image.dataset.diagramBound = '1';
    const figure = image.closest('.diagram');
    if (!figure) continue;
    const errorEl = figure.querySelector<HTMLElement>('.diagram-error');
    const retry = figure.querySelector<HTMLElement>('[data-diagram-retry]');
    const source = figure.querySelector<HTMLDetailsElement>('.diagram-source');
    const markReady = (): void => {
      image.dataset.diagramReady = '1';
    };
    const revealFailure = (): void => {
      delete image.dataset.diagramReady;
      if (errorEl) errorEl.hidden = false;
      if (retry) retry.hidden = false;
      if (source) source.open = true;
    };
    if (retry) {
      retry.addEventListener('click', () => {
        delete image.dataset.diagramReady;
        if (errorEl) errorEl.hidden = true;
        retry.hidden = true;
        const retryUrl = new URL(image.src, window.location.origin);
        retryUrl.searchParams.set('retry', Date.now().toString());
        image.src = retryUrl.toString();
      });
    }
    image.addEventListener('load', markReady);
    image.addEventListener('error', revealFailure);
    if (image.complete) {
      if (image.naturalWidth > 0) {
        markReady();
      } else {
        revealFailure();
      }
    }
  }
}

function createSpanMathError(source: string): HTMLSpanElement {
  const container = document.createElement('span');
  container.className = 'math-error';
  container.title = 'Formula rendering failed';
  container.appendChild(document.createTextNode('Formula error: '));
  const code = document.createElement('code');
  code.textContent = source;
  container.appendChild(code);
  return container;
}

function revealMathBlockFailure(
  target: HTMLElement,
  errorMsg: HTMLElement | null,
  details: HTMLDetailsElement | null,
): void {
  target.hidden = true;
  if (errorMsg) errorMsg.hidden = false;
  if (details) details.open = true;
}

function renderMathSpan(engine: KatexApi, el: HTMLElement, displayMode: boolean): void {
  const source = el.textContent ?? '';
  try {
    engine.render(source, el, Object.assign({ displayMode }, KATEX_BASE_OPTIONS));
    if (el.querySelector('.katex-error')) {
      el.replaceChildren(createSpanMathError(source));
    }
  } catch {
    el.replaceChildren(createSpanMathError(source));
  }
}

function renderMathBlock(engine: KatexApi, container: Element): void {
  const target = container.querySelector<HTMLElement>('.math-target');
  const errorMsg = container.querySelector<HTMLElement>('.math-error');
  const details = container.querySelector<HTMLDetailsElement>('.math-source');
  const codeEl = details ? details.querySelector('code') : null;
  const source = codeEl ? (codeEl.textContent ?? '') : '';
  if (!target) return;

  try {
    engine.render(source, target, Object.assign({ displayMode: true }, KATEX_BASE_OPTIONS));
    if (target.querySelector('.katex-error')) {
      revealMathBlockFailure(target, errorMsg, details);
    }
  } catch {
    revealMathBlockFailure(target, errorMsg, details);
  }
}

function renderMath(root?: ParentNode | null): void {
  const engine = window.katex;
  if (!engine || typeof engine.render !== 'function') return;
  const scope = root || document;
  try {
    for (const el of scope.querySelectorAll<HTMLElement>('[data-math-inline]')) {
      renderMathSpan(engine, el, false);
    }
    for (const el of scope.querySelectorAll<HTMLElement>('[data-math-display]')) {
      renderMathSpan(engine, el, true);
    }
    for (const el of scope.querySelectorAll('[data-math-block]')) {
      renderMathBlock(engine, el);
    }
  } catch {
    return;
  }
}

function prepareStandaloneSvg(svgText: string): string {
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

function ensureMermaidInitialized(engine: MermaidApi): void {
  if (mermaidInitialized || typeof engine.initialize !== 'function') return;
  engine.initialize(MERMAID_CONFIG);
  mermaidInitialized = true;
}

function attachMermaidBlobLink(openLink: HTMLAnchorElement | null, svg: string): void {
  if (!openLink) return;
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
  } catch {
    openLink.hidden = true;
  }
}

function revealMermaidFailure(
  target: HTMLElement,
  openLink: HTMLAnchorElement | null,
  errorMsg: HTMLElement | null,
  details: HTMLDetailsElement | null,
): void {
  for (const readyEl of target.querySelectorAll<HTMLElement | SVGElement>('[data-diagram-ready]')) {
    delete readyEl.dataset.diagramReady;
  }
  target.hidden = true;
  if (openLink) openLink.hidden = true;
  if (errorMsg) errorMsg.hidden = false;
  if (details) details.open = true;
}

function renderMermaidContainer(engine: MermaidApi, container: Element, idPrefix: string): void {
  const target = container.querySelector<HTMLElement>('.mermaid-target');
  const openLink = container.querySelector<HTMLAnchorElement>('[data-mermaid-open]');
  const errorMsg = container.querySelector<HTMLElement>('.diagram-error');
  const details = container.querySelector<HTMLDetailsElement>('.diagram-source');
  const codeEl = details ? details.querySelector('code') : null;
  const source = codeEl ? (codeEl.textContent ?? '') : '';
  if (!target) return;
  const id = `${idPrefix}-${++mermaidCounter}`;
  try {
    const renderPromise = engine.render(id, source);
    if (!renderPromise || typeof renderPromise.then !== 'function') return;
    renderPromise
      .then(({ svg }) => {
        if (!target.isConnected) return;
        target.innerHTML = svg;
        const svgEl = target.querySelector<HTMLElement | SVGElement>('svg');
        if (svgEl) svgEl.dataset.diagramReady = '1';
        attachMermaidBlobLink(openLink, svg);
      })
      .catch(() => {
        if (!target.isConnected) return;
        revealMermaidFailure(target, openLink, errorMsg, details);
      });
  } catch {
    revealMermaidFailure(target, openLink, errorMsg, details);
  }
}

function renderMermaid(root?: ParentNode | null, options?: MermaidRenderOptions): void {
  const engine = window.mermaid;
  if (!engine || typeof engine.render !== 'function') return;
  ensureMermaidInitialized(engine);
  const scope = root || document;
  const idPrefix = options && options.idPrefix ? options.idPrefix : 'mermaid-svg';
  for (const container of scope.querySelectorAll('[data-mermaid-container]')) {
    renderMermaidContainer(engine, container, idPrefix);
  }
}

function revokeMermaidBlobUrls(root?: ParentNode | null): void {
  const scope = root || document;
  for (const link of scope.querySelectorAll<HTMLAnchorElement>('[data-mermaid-open]')) {
    if (link.dataset.blobUrl) {
      URL.revokeObjectURL(link.dataset.blobUrl);
      delete link.dataset.blobUrl;
    }
  }
}

window.LensViewerMedia = {
  bindPlantUmlDiagrams,
  renderMath,
  renderMermaid,
  revokeMermaidBlobUrls,
};

export {};
