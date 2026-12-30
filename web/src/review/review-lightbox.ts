import {
  buildSvgClone,
  clearTriggerPresentation,
  isDiagramElement,
  measureSvgIntrinsicSize,
  resolveDiagramLabel,
  syncSubtree,
  syncTrigger,
  type DiagramElement,
  type LightboxSize,
} from './lightbox/svg-prep';

interface LightboxOverlay {
  backdrop: HTMLDivElement;
  titleEl: HTMLSpanElement;
  zoomEl: HTMLSpanElement;
  closeBtn: HTMLButtonElement;
  stage: HTMLDivElement;
  canvas: HTMLDivElement;
}

interface ReparentedImage {
  img: HTMLImageElement;
  placeholder: HTMLSpanElement;
  savedStyleCssText: string;
  savedDraggableAttr: string | null;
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

const MIN_SCALE = 0.5;
const MAX_SCALE = 6;
const ZOOM_STEP = 1.25;
const STAGE_PADDING = 24;
const DRAG_THRESHOLD_PX = 3;
const WHEEL_LINE_PX = 16;
const WHEEL_ZOOM_NOTCH_PX = 100;

let activeRoot: HTMLElement | null = null;
let observer: MutationObserver | null = null;
let overlay: LightboxOverlay | null = null;
let activeTrigger: DiagramElement | null = null;
let reparentedImage: ReparentedImage | null = null;
let intrinsicWidth = 600;
let intrinsicHeight = 400;
let baseWidth = 600;
let baseHeight = 400;
let scale = 1;
let tx = 0;
let ty = 0;
let isPannable = false;
let isOpen = false;
let didDrag = false;
let pointerDownOnBackdrop = false;
let dragStart: DragStartState | null = null;
let pinchState: PinchState | null = null;
const activePointers = new Map<number, PointerPoint>();

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function isInsideOverlay(el: DiagramElement): boolean {
  return Boolean(overlay && overlay.backdrop.contains(el));
}

function handleMutations(mutations: MutationRecord[]): void {
  for (const mutation of mutations) {
    if (mutation.type === 'attributes') {
      syncTrigger(mutation.target, isInsideOverlay);
    } else if (mutation.type === 'childList') {
      for (const node of mutation.addedNodes) {
        if (node.nodeType === 1) syncSubtree(node, isInsideOverlay);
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

  stage.addEventListener('dragstart', (event: DragEvent) => {
    event.preventDefault();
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

function normalizeWheelDeltas(event: WheelEvent, avail: LightboxSize): PointerPoint {
  if (event.deltaMode === WheelEvent.DOM_DELTA_LINE) {
    return { x: event.deltaX * WHEEL_LINE_PX, y: event.deltaY * WHEEL_LINE_PX };
  }
  if (event.deltaMode === WheelEvent.DOM_DELTA_PAGE) {
    return { x: event.deltaX * avail.width, y: event.deltaY * avail.height };
  }
  return { x: event.deltaX, y: event.deltaY };
}

function setDraggingState(stage: HTMLDivElement, active: boolean): void {
  if (active) {
    stage.dataset.dragging = '1';
  } else {
    delete stage.dataset.dragging;
  }
}

function mountImage(
  img: HTMLImageElement,
  canvas: HTMLDivElement,
): { session: ReparentedImage; width: number; height: number } {
  const rect = img.getBoundingClientRect();
  const width = img.naturalWidth || rect.width || 600;
  const height = img.naturalHeight || rect.height || 400;
  const savedStyleCssText = img.style.cssText;
  const savedDraggableAttr = img.getAttribute('draggable');
  img.setAttribute('draggable', 'false');
  const placeholder = document.createElement('span');
  placeholder.className = 'review-lightbox-placeholder';
  placeholder.setAttribute('aria-hidden', 'true');
  if (rect.width > 0) placeholder.style.width = `${rect.width}px`;
  if (rect.height > 0) placeholder.style.height = `${rect.height}px`;
  if (img.parentNode) {
    img.parentNode.insertBefore(placeholder, img);
  }
  img.style.width = '100%';
  img.style.height = '100%';
  img.style.maxWidth = 'none';
  img.style.maxHeight = 'none';
  img.style.display = 'block';
  img.style.objectFit = 'contain';
  canvas.appendChild(img);
  clearTriggerPresentation(img);
  return {
    session: { img, placeholder, savedStyleCssText, savedDraggableAttr },
    width,
    height,
  };
}

function restoreImage(session: ReparentedImage, canvas: HTMLDivElement): void {
  const { img, placeholder, savedStyleCssText, savedDraggableAttr } = session;
  if (placeholder.parentNode) {
    placeholder.parentNode.replaceChild(img, placeholder);
  } else if (img.parentNode === canvas) {
    img.remove();
  }
  img.style.cssText = savedStyleCssText;
  if (savedDraggableAttr === null) {
    img.removeAttribute('draggable');
  } else {
    img.setAttribute('draggable', savedDraggableAttr);
  }
}

function clampPan(avail: LightboxSize): boolean {
  if (scale <= 1) {
    tx = 0;
    ty = 0;
    return false;
  }
  const maxPanX = Math.max(0, (baseWidth * scale - avail.width) * 0.5);
  const maxPanY = Math.max(0, (baseHeight * scale - avail.height) * 0.5);
  tx = clamp(tx, -maxPanX, maxPanX);
  ty = clamp(ty, -maxPanY, maxPanY);
  return maxPanX > 0 || maxPanY > 0;
}

function applyTransform(avail: LightboxSize = getStageAvailability()): void {
  if (!overlay) return;
  isPannable = clampPan(avail);
  const roundedX = Math.round(tx);
  const roundedY = Math.round(ty);
  const roundedScale = Number(scale.toFixed(4));
  if (isPannable) {
    overlay.stage.dataset.pannable = '1';
  } else {
    delete overlay.stage.dataset.pannable;
    setDraggingState(overlay.stage, false);
  }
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
  applyTransform(avail);
}

function setScale(nextScale: number, avail?: LightboxSize): void {
  scale = clamp(nextScale, MIN_SCALE, MAX_SCALE);
  applyTransform(avail);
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

function startPinchGesture(): void {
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
}

function handlePointerDown(event: PointerEvent): void {
  if (!isOpen || !overlay) return;
  if (event.pointerType === 'mouse' && event.button !== 0) return;
  const isPrimaryMouse = event.pointerType === 'mouse';
  const targetIsBackdrop = event.target === overlay.backdrop || event.target === overlay.stage;
  if (isPrimaryMouse && (scale > 1 || !targetIsBackdrop)) {
    event.preventDefault();
  }
  activePointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (activePointers.size === 1) {
    didDrag = false;
    pointerDownOnBackdrop = targetIsBackdrop;
    dragStart = { x: event.clientX, y: event.clientY, tx, ty };
    pinchState = null;
    setDraggingState(overlay.stage, isPrimaryMouse && isPannable);
  } else if (activePointers.size === 2) {
    pointerDownOnBackdrop = false;
    setDraggingState(overlay.stage, false);
    startPinchGesture();
  } else {
    pointerDownOnBackdrop = false;
    dragStart = null;
    pinchState = null;
    setDraggingState(overlay.stage, false);
  }
  if (typeof overlay.stage.setPointerCapture === 'function') {
    try {
      overlay.stage.setPointerCapture(event.pointerId);
    } catch {}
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
    } catch {}
  }
  if (activePointers.size < 2) pinchState = null;
  if (activePointers.size === 0) {
    dragStart = null;
    if (overlay) setDraggingState(overlay.stage, false);
  }
}

function handleWheel(event: WheelEvent): void {
  if (!isOpen || !overlay) return;
  event.preventDefault();
  const isZoomGesture = event.ctrlKey || event.metaKey;
  if (isZoomGesture ? event.deltaY === 0 : scale <= 1) return;
  const avail = getStageAvailability();
  const delta = normalizeWheelDeltas(event, avail);
  if (isZoomGesture) {
    const step = Math.pow(ZOOM_STEP, clamp(-delta.y / WHEEL_ZOOM_NOTCH_PX, -1, 1));
    setScale(scale * step, avail);
  } else {
    tx -= delta.x;
    ty -= delta.y;
    applyTransform(avail);
  }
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

  activeTrigger = triggerEl;
  ui.backdrop.setAttribute('aria-label', label);
  ui.titleEl.textContent = label;
  ui.canvas.replaceChildren();

  if (triggerEl instanceof HTMLImageElement) {
    const mounted = mountImage(triggerEl, ui.canvas);
    reparentedImage = mounted.session;
    intrinsicWidth = mounted.width;
    intrinsicHeight = mounted.height;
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
  ui.backdrop.addEventListener('wheel', handleWheel, { passive: false });
  window.addEventListener('resize', handleViewportChange, { passive: true });
  window.addEventListener('orientationchange', handleViewportChange, { passive: true });

  refit();
  ui.closeBtn.focus({ preventScroll: true });
}

function close(): void {
  if (!isOpen || !overlay) return;
  isOpen = false;

  document.removeEventListener('keydown', handleEscapeKeydown, true);
  overlay.backdrop.removeEventListener('wheel', handleWheel);
  window.removeEventListener('resize', handleViewportChange);
  window.removeEventListener('orientationchange', handleViewportChange);

  activePointers.clear();
  dragStart = null;
  pinchState = null;
  didDrag = false;
  pointerDownOnBackdrop = false;
  isPannable = false;
  setDraggingState(overlay.stage, false);
  delete overlay.stage.dataset.pannable;
  overlay.backdrop.hidden = true;

  const triggerToFocus = activeTrigger;
  if (reparentedImage) {
    restoreImage(reparentedImage, overlay.canvas);
    reparentedImage = null;
  }

  overlay.canvas.replaceChildren();
  activeTrigger = null;

  if (triggerToFocus && triggerToFocus.isConnected) {
    syncTrigger(triggerToFocus, isInsideOverlay);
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
    syncSubtree(docRoot, isInsideOverlay);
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
  syncSubtree(activeRoot, isInsideOverlay);
}

function enhanceDocument(root?: ParentNode | null): void {
  const scope = root || activeRoot;
  if (scope instanceof Node) {
    syncSubtree(scope, isInsideOverlay);
  }
}

window.LensReviewLightbox = { attach, enhanceDocument, close };

export {};
