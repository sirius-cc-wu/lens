interface LightboxOverlay {
  backdrop: HTMLDivElement;
  titleEl: HTMLSpanElement;
  zoomEl: HTMLSpanElement;
  closeBtn: HTMLButtonElement;
  stage: HTMLDivElement;
  canvas: HTMLDivElement;
}

interface LightboxSize {
  width: number;
  height: number;
}

interface PointerPoint {
  x: number;
  y: number;
}

interface DragStartState {
  x: number;
  y: number;
  tx: number;
  ty: number;
}

interface PinchState {
  startDistance: number;
  startScale: number;
  startMidX: number;
  startMidY: number;
  startTx: number;
  startTy: number;
}

interface TwoPointerMetrics {
  distance: number;
  midX: number;
  midY: number;
}

type DiagramElement = HTMLImageElement | SVGSVGElement;

const MIN_SCALE = 0.5;
const MAX_SCALE = 6;
const ZOOM_STEP = 1.25;
const STAGE_PADDING = 24;
const DRAG_THRESHOLD_PX = 3;

let cloneSeq = 0;
let activeRoot: HTMLElement | null = null;
let observer: MutationObserver | null = null;
let overlay: LightboxOverlay | null = null;
let activeTrigger: DiagramElement | null = null;
let activeKind = '';
let placeholder: HTMLSpanElement | null = null;
let savedStyleCssText = '';
let intrinsicWidth = 600;
let intrinsicHeight = 400;
let baseWidth = 600;
let baseHeight = 400;
let scale = 1;
let tx = 0;
let ty = 0;
let isOpen = false;
let didDrag = false;
let pointerDownOnBackdrop = false;
let dragStart: DragStartState | null = null;
let pinchState: PinchState | null = null;
const activePointers = new Map<number, PointerPoint>();

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function isDiagramElement(el: unknown): el is DiagramElement {
  if (!(el instanceof Element) || el.nodeType !== 1) return false;
  const tag = el.tagName ? el.tagName.toLowerCase() : '';
  return tag === 'img' || tag === 'svg';
}

function resolveDiagramLabel(el: DiagramElement): string {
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

function clearTriggerPresentation(el: Element): void {
  el.removeAttribute('tabindex');
  el.removeAttribute('role');
  el.removeAttribute('aria-label');
  el.classList.remove('review-diagram-zoomable');
}

function syncTrigger(el: Node | null): void {
  if (!isDiagramElement(el)) return;
  if (overlay && overlay.backdrop.contains(el)) return;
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

function syncSubtree(scope: Node | null): void {
  if (!scope || scope.nodeType !== 1) return;
  if (isDiagramElement(scope)) {
    syncTrigger(scope);
  }
  if (!(scope instanceof Element)) return;
  const candidates = scope.querySelectorAll('[data-diagram-ready], .review-diagram-zoomable');
  for (const el of candidates) {
    syncTrigger(el);
  }
}

function handleMutations(mutations: MutationRecord[]): void {
  for (const mutation of mutations) {
    if (mutation.type === 'attributes') {
      syncTrigger(mutation.target);
    } else if (mutation.type === 'childList') {
      for (const node of mutation.addedNodes) {
        if (node.nodeType === 1) syncSubtree(node);
      }
    }
  }
}

function findReadyTrigger(target: EventTarget | null): DiagramElement | null {
  if (!activeRoot || !(target instanceof Element) || typeof target.closest !== 'function') {
    return null;
  }
  const trigger = target.closest('[data-diagram-ready="1"]');
  if (!trigger || !activeRoot.contains(trigger) || !isDiagramElement(trigger)) return null;
  return trigger;
}

function handleRootClick(event: MouseEvent): void {
  const trigger = findReadyTrigger(event.target);
  if (!trigger) return;
  event.preventDefault();
  open(trigger);
}

function handleRootKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Enter' && event.key !== ' ') return;
  const trigger = findReadyTrigger(event.target);
  if (!trigger) return;
  event.preventDefault();
  open(trigger);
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
    .map((token) => (idMap.has(token) ? (idMap.get(token) as string) : token))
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

function measureSvgIntrinsicSize(svgEl: SVGSVGElement): LightboxSize {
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

function buildSvgClone(sourceSvg: SVGSVGElement, size: LightboxSize): SVGSVGElement {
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

function createButton(text: string, label: string, dataAttr: string): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'review-lightbox-btn';
  button.textContent = text;
  if (label) button.setAttribute('aria-label', label);
  button.setAttribute(dataAttr, '1');
  return button;
}

function buildOverlay(): LightboxOverlay {
  const backdrop = document.createElement('div');
  backdrop.className = 'review-lightbox-backdrop';
  backdrop.setAttribute('role', 'dialog');
  backdrop.setAttribute('aria-modal', 'true');
  backdrop.setAttribute('data-diagram-lightbox', '1');
  backdrop.hidden = true;

  const toolbar = document.createElement('div');
  toolbar.className = 'review-lightbox-toolbar';

  const titleEl = document.createElement('span');
  titleEl.className = 'review-lightbox-title';
  titleEl.setAttribute('data-lightbox-title', '1');

  const controls = document.createElement('div');
  controls.className = 'review-lightbox-controls';

  const zoomEl = document.createElement('span');
  zoomEl.className = 'review-lightbox-zoom';
  zoomEl.setAttribute('data-lightbox-zoom', '1');
  zoomEl.textContent = '100%';

  const zoomOutBtn = createButton('-', 'Zoom out', 'data-lightbox-zoom-out');
  const zoomInBtn = createButton('+', 'Zoom in', 'data-lightbox-zoom-in');
  const resetBtn = createButton('Reset', '', 'data-lightbox-reset');
  const closeBtn = createButton('Close', '', 'data-lightbox-close');

  controls.append(zoomEl, zoomOutBtn, zoomInBtn, resetBtn, closeBtn);
  toolbar.append(titleEl, controls);

  const stage = document.createElement('div');
  stage.className = 'review-lightbox-stage';
  stage.setAttribute('data-lightbox-stage', '1');

  const canvas = document.createElement('div');
  canvas.className = 'review-lightbox-canvas';
  canvas.setAttribute('data-lightbox-canvas', '1');
  stage.appendChild(canvas);

  backdrop.append(toolbar, stage);
  document.body.appendChild(backdrop);

  zoomOutBtn.addEventListener('click', () => setScale(scale / ZOOM_STEP));
  zoomInBtn.addEventListener('click', () => setScale(scale * ZOOM_STEP));
  resetBtn.addEventListener('click', resetTransform);
  closeBtn.addEventListener('click', close);

  backdrop.addEventListener('click', (event: MouseEvent) => {
    const startedOnBackdrop = pointerDownOnBackdrop;
    pointerDownOnBackdrop = false;
    if (didDrag) {
      didDrag = false;
      return;
    }
    if (startedOnBackdrop && (event.target === backdrop || event.target === stage)) {
      close();
    }
  });

  stage.addEventListener('pointerdown', handlePointerDown);
  stage.addEventListener('pointermove', handlePointerMove);
  stage.addEventListener('pointerup', handlePointerEnd);
  stage.addEventListener('pointercancel', handlePointerEnd);

  return { backdrop, titleEl, zoomEl, closeBtn, stage, canvas };
}

function ensureOverlay(): LightboxOverlay {
  if (!overlay) overlay = buildOverlay();
  return overlay;
}

function getStageAvailability(): LightboxSize {
  if (!overlay) return { width: 1, height: 1 };
  const rect = overlay.stage.getBoundingClientRect();
  return {
    width: Math.max(1, rect.width - STAGE_PADDING * 2),
    height: Math.max(1, rect.height - STAGE_PADDING * 2),
  };
}

function clampPan(): void {
  if (scale <= 1) {
    tx = 0;
    ty = 0;
    return;
  }
  const avail = getStageAvailability();
  const maxPanX = Math.max(baseWidth * (scale - 1) * 0.5, (baseWidth * scale - avail.width) * 0.5);
  const maxPanY = Math.max(baseHeight * (scale - 1) * 0.5, (baseHeight * scale - avail.height) * 0.5);
  tx = clamp(tx, -maxPanX, maxPanX);
  ty = clamp(ty, -maxPanY, maxPanY);
}

function applyTransform(): void {
  if (!overlay) return;
  clampPan();
  const roundedX = Math.round(tx);
  const roundedY = Math.round(ty);
  const roundedScale = Number(scale.toFixed(4));
  overlay.canvas.style.transform = `translate3d(${roundedX}px, ${roundedY}px, 0) scale(${roundedScale})`;
  overlay.canvas.dataset.zoomScale = String(roundedScale);
  overlay.canvas.dataset.panX = String(roundedX);
  overlay.canvas.dataset.panY = String(roundedY);
  overlay.zoomEl.textContent = `${Math.round(scale * 100)}%`;
}

function refit(): void {
  if (!isOpen || !overlay) return;
  const avail = getStageAvailability();
  const fitRatio = Math.min(avail.width / intrinsicWidth, avail.height / intrinsicHeight);
  baseWidth = Math.max(1, Math.round(intrinsicWidth * fitRatio));
  baseHeight = Math.max(1, Math.round(intrinsicHeight * fitRatio));
  overlay.canvas.style.width = `${baseWidth}px`;
  overlay.canvas.style.height = `${baseHeight}px`;
  applyTransform();
}

function setScale(nextScale: number): void {
  scale = clamp(nextScale, MIN_SCALE, MAX_SCALE);
  applyTransform();
}

function resetTransform(): void {
  scale = 1;
  tx = 0;
  ty = 0;
  applyTransform();
}

function getTwoPointerMetrics(): TwoPointerMetrics {
  const points = Array.from(activePointers.values());
  const first = points[0];
  const second = points[1];
  return {
    distance: Math.hypot(second.x - first.x, second.y - first.y),
    midX: (first.x + second.x) * 0.5,
    midY: (first.y + second.y) * 0.5,
  };
}

function handlePointerDown(event: PointerEvent): void {
  if (!isOpen || !overlay) return;
  if (event.pointerType === 'mouse' && event.button !== 0) return;
  const targetIsBackdrop = event.target === overlay.backdrop || event.target === overlay.stage;
  activePointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (activePointers.size === 1) {
    didDrag = false;
    pointerDownOnBackdrop = targetIsBackdrop;
    dragStart = { x: event.clientX, y: event.clientY, tx, ty };
    pinchState = null;
  } else if (activePointers.size === 2) {
    pointerDownOnBackdrop = false;
    const metrics = getTwoPointerMetrics();
    dragStart = null;
    pinchState = {
      startDistance: metrics.distance,
      startScale: scale,
      startMidX: metrics.midX,
      startMidY: metrics.midY,
      startTx: tx,
      startTy: ty,
    };
  } else {
    pointerDownOnBackdrop = false;
    dragStart = null;
    pinchState = null;
  }
  if (typeof overlay.stage.setPointerCapture === 'function') {
    try {
      overlay.stage.setPointerCapture(event.pointerId);
    } catch {
      void 0;
    }
  }
}

function handlePointerMove(event: PointerEvent): void {
  if (!isOpen || !activePointers.has(event.pointerId)) return;
  activePointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (activePointers.size === 2 && pinchState) {
    const metrics = getTwoPointerMetrics();
    if (pinchState.startDistance > 0) {
      scale = clamp(pinchState.startScale * (metrics.distance / pinchState.startDistance), MIN_SCALE, MAX_SCALE);
      tx = pinchState.startTx + (metrics.midX - pinchState.startMidX);
      ty = pinchState.startTy + (metrics.midY - pinchState.startMidY);
      didDrag = true;
      pointerDownOnBackdrop = false;
      applyTransform();
    }
    return;
  }
  if (activePointers.size === 1 && dragStart && scale > 1) {
    const dx = event.clientX - dragStart.x;
    const dy = event.clientY - dragStart.y;
    if (Math.hypot(dx, dy) > DRAG_THRESHOLD_PX) {
      didDrag = true;
      pointerDownOnBackdrop = false;
    }
    tx = dragStart.tx + dx;
    ty = dragStart.ty + dy;
    applyTransform();
  }
}

function handlePointerEnd(event: PointerEvent): void {
  activePointers.delete(event.pointerId);
  if (overlay && typeof overlay.stage.releasePointerCapture === 'function') {
    try {
      overlay.stage.releasePointerCapture(event.pointerId);
    } catch {
      void 0;
    }
  }
  if (activePointers.size < 2) pinchState = null;
  if (activePointers.size === 0) dragStart = null;
}

function handleEscapeKeydown(event: KeyboardEvent): void {
  if (event.key !== 'Escape' || !isOpen) return;
  event.preventDefault();
  event.stopPropagation();
  close();
}

function handleViewportChange(): void {
  refit();
}

function open(triggerEl: DiagramElement): void {
  if (!triggerEl || triggerEl.dataset.diagramReady !== '1') return;
  if (isOpen) close();

  const ui = ensureOverlay();
  const label = resolveDiagramLabel(triggerEl);
  const tag = triggerEl.tagName.toLowerCase();

  activeTrigger = triggerEl;
  activeKind = tag;
  ui.backdrop.setAttribute('aria-label', label);
  ui.titleEl.textContent = label;
  ui.canvas.replaceChildren();

  if (triggerEl instanceof HTMLImageElement) {
    const rect = triggerEl.getBoundingClientRect();
    intrinsicWidth = triggerEl.naturalWidth || rect.width || 600;
    intrinsicHeight = triggerEl.naturalHeight || rect.height || 400;
    savedStyleCssText = triggerEl.style.cssText;
    placeholder = document.createElement('span');
    placeholder.className = 'review-lightbox-placeholder';
    placeholder.setAttribute('aria-hidden', 'true');
    if (rect.width > 0) placeholder.style.width = `${rect.width}px`;
    if (rect.height > 0) placeholder.style.height = `${rect.height}px`;
    if (triggerEl.parentNode) {
      triggerEl.parentNode.insertBefore(placeholder, triggerEl);
    }
    triggerEl.style.width = '100%';
    triggerEl.style.height = '100%';
    triggerEl.style.maxWidth = 'none';
    triggerEl.style.maxHeight = 'none';
    triggerEl.style.display = 'block';
    triggerEl.style.objectFit = 'contain';
    ui.canvas.appendChild(triggerEl);
    clearTriggerPresentation(triggerEl);
  } else {
    const size = measureSvgIntrinsicSize(triggerEl);
    intrinsicWidth = size.width;
    intrinsicHeight = size.height;
    ui.canvas.appendChild(buildSvgClone(triggerEl, size));
  }

  scale = 1;
  tx = 0;
  ty = 0;
  didDrag = false;
  pointerDownOnBackdrop = false;
  isOpen = true;
  ui.backdrop.hidden = false;

  document.addEventListener('keydown', handleEscapeKeydown, true);
  window.addEventListener('resize', handleViewportChange, { passive: true });
  window.addEventListener('orientationchange', handleViewportChange, { passive: true });

  refit();
  ui.closeBtn.focus({ preventScroll: true });
}

function close(): void {
  if (!isOpen || !overlay) return;
  isOpen = false;

  document.removeEventListener('keydown', handleEscapeKeydown, true);
  window.removeEventListener('resize', handleViewportChange);
  window.removeEventListener('orientationchange', handleViewportChange);

  activePointers.clear();
  dragStart = null;
  pinchState = null;
  didDrag = false;
  pointerDownOnBackdrop = false;
  overlay.backdrop.hidden = true;

  const triggerToFocus = activeTrigger;
  if (activeKind === 'img' && activeTrigger) {
    if (placeholder && placeholder.parentNode) {
      placeholder.parentNode.replaceChild(activeTrigger, placeholder);
    } else if (activeTrigger.parentNode === overlay.canvas) {
      activeTrigger.remove();
    }
    activeTrigger.style.cssText = savedStyleCssText;
  }

  overlay.canvas.replaceChildren();
  activeTrigger = null;
  activeKind = '';
  placeholder = null;
  savedStyleCssText = '';

  if (triggerToFocus && triggerToFocus.isConnected) {
    syncTrigger(triggerToFocus);
    if (typeof triggerToFocus.focus === 'function') {
      triggerToFocus.focus({ preventScroll: true });
    }
  }
}

function detach(): void {
  if (observer) {
    observer.disconnect();
    observer = null;
  }
  if (activeRoot) {
    activeRoot.removeEventListener('click', handleRootClick);
    activeRoot.removeEventListener('keydown', handleRootKeydown);
    activeRoot = null;
  }
}

function attach(docRoot: HTMLElement | null): void {
  if (!docRoot) return;
  if (activeRoot === docRoot) {
    syncSubtree(docRoot);
    return;
  }
  detach();
  activeRoot = docRoot;
  activeRoot.addEventListener('click', handleRootClick);
  activeRoot.addEventListener('keydown', handleRootKeydown);
  if (typeof MutationObserver === 'function') {
    observer = new MutationObserver(handleMutations);
    observer.observe(activeRoot, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['data-diagram-ready'],
    });
  }
  syncSubtree(activeRoot);
}

function enhanceDocument(root?: ParentNode | null): void {
  const scope = root || activeRoot;
  if (scope instanceof Node) {
    syncSubtree(scope);
  }
}

window.LensReviewLightbox = { attach, enhanceDocument, close };

export {};
