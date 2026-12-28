export interface LightboxSize {
  width: number;
  height: number;
}

export type DiagramElement = HTMLImageElement | SVGSVGElement;

let cloneSeq = 0;

export function isDiagramElement(el: unknown): el is DiagramElement {
  return el instanceof HTMLImageElement || el instanceof SVGSVGElement;
}

export function resolveDiagramLabel(el: DiagramElement): string {
  const tag = el.tagName ? el.tagName.toLowerCase() : '';
  if (tag === 'img') {
    const alt = (el.getAttribute('alt') || '').trim();
    return alt || 'PlantUML diagram';
  }
  const titleEl = el.querySelector('title');
  const titleText = titleEl && titleEl.textContent ? titleEl.textContent.trim() : '';
  if (titleText) return titleText;
  const existingLabel = (el.getAttribute('aria-label') || '').trim();
  return existingLabel || 'Mermaid diagram';
}

export function clearTriggerPresentation(el: Element): void {
  el.removeAttribute('tabindex');
  el.removeAttribute('role');
  el.removeAttribute('aria-label');
  el.classList.remove('review-diagram-zoomable');
}

export function syncTrigger(
  el: Node | null,
  isExcluded?: (el: DiagramElement) => boolean,
): void {
  if (!isDiagramElement(el)) return;
  if (isExcluded && isExcluded(el)) return;
  if (el.dataset && el.dataset.diagramReady === '1') {
    const label = resolveDiagramLabel(el);
    el.setAttribute('tabindex', '0');
    el.setAttribute('role', 'button');
    el.setAttribute('aria-label', label);
    el.classList.add('review-diagram-zoomable');
  } else {
    clearTriggerPresentation(el);
  }
}

export function syncSubtree(
  scope: Node | null,
  isExcluded?: (el: DiagramElement) => boolean,
): void {
  if (!scope || scope.nodeType !== 1) return;
  if (isDiagramElement(scope)) {
    syncTrigger(scope, isExcluded);
  }
  if (!(scope instanceof Element)) return;
  const candidates = scope.querySelectorAll('[data-diagram-ready], .review-diagram-zoomable');
  for (const el of candidates) {
    syncTrigger(el, isExcluded);
  }
}

function rewriteUrlRefs(value: string, idMap: Map<string, string>): string {
  return value.replace(/url\(\s*(['"]?)#([^'")\s]+)\1\s*\)/g, (match, quote: string, id: string) => {
    if (!idMap.has(id)) return match;
    return `url(${quote}#${idMap.get(id)}${quote})`;
  });
}

function rewriteIdList(value: string, idMap: Map<string, string>): string {
  return value
    .split(/\s+/)
    .map((token) => idMap.get(token) ?? token)
    .join(' ');
}

function rewriteStyleReferences(text: string, idMap: Map<string, string>): string {
  return text.replace(/#([^"'\s).,;:>{}+\[~\]/\\]+)/g, (match, id: string) => {
    if (!idMap.has(id)) return match;
    return `#${idMap.get(id)}`;
  });
}

function namespaceSvgIds(svgEl: SVGSVGElement): void {
  const prefix = `review-lb-${++cloneSeq}-`;
  const elements: Element[] = [svgEl, ...svgEl.querySelectorAll('*')];
  const idMap = new Map<string, string>();
  for (const el of elements) {
    const origId = el.getAttribute('id');
    if (!origId) continue;
    const nextId = `${prefix}${origId}`;
    idMap.set(origId, nextId);
    el.setAttribute('id', nextId);
  }
  if (idMap.size === 0) return;
  for (const el of elements) {
    for (const attr of Array.from(el.attributes)) {
      if (attr.name === 'id') continue;
      let next = attr.value;
      const local = attr.localName || attr.name;
      if (local === 'href' && next.startsWith('#')) {
        const targetId = next.slice(1);
        if (idMap.has(targetId)) next = `#${idMap.get(targetId)}`;
      } else if (attr.name === 'aria-labelledby' || attr.name === 'aria-describedby') {
        next = rewriteIdList(next, idMap);
      } else if (next.indexOf('url(') !== -1) {
        next = rewriteUrlRefs(next, idMap);
      }
      if (next === attr.value) continue;
      if (attr.namespaceURI) {
        el.setAttributeNS(attr.namespaceURI, attr.name, next);
      } else {
        el.setAttribute(attr.name, next);
      }
    }
    if (el.localName === 'style' && el.textContent) {
      const rewritten = rewriteStyleReferences(el.textContent, idMap);
      if (rewritten !== el.textContent) el.textContent = rewritten;
    }
  }
}

export function measureSvgIntrinsicSize(svgEl: SVGSVGElement): LightboxSize {
  const viewBox = svgEl.viewBox && svgEl.viewBox.baseVal;
  if (viewBox && viewBox.width > 0 && viewBox.height > 0) {
    return { width: viewBox.width, height: viewBox.height };
  }
  const widthAttr = Number.parseFloat(svgEl.getAttribute('width') || '');
  const heightAttr = Number.parseFloat(svgEl.getAttribute('height') || '');
  if (Number.isFinite(widthAttr) && widthAttr > 0 && Number.isFinite(heightAttr) && heightAttr > 0) {
    return { width: widthAttr, height: heightAttr };
  }
  const rect = svgEl.getBoundingClientRect();
  if (rect.width > 0 && rect.height > 0) {
    return { width: rect.width, height: rect.height };
  }
  return { width: 600, height: 400 };
}

export function buildSvgClone(sourceSvg: SVGSVGElement, size: LightboxSize): SVGSVGElement {
  const clone = sourceSvg.cloneNode(true) as SVGSVGElement;
  delete clone.dataset.diagramReady;
  clearTriggerPresentation(clone);
  namespaceSvgIds(clone);
  if (!clone.getAttribute('viewBox')) {
    clone.setAttribute('viewBox', `0 0 ${size.width} ${size.height}`);
  }
  clone.style.maxWidth = 'none';
  clone.style.maxHeight = 'none';
  clone.setAttribute('width', '100%');
  clone.setAttribute('height', '100%');
  return clone;
}
