// Generated from web/src/review/review-lightbox.ts by npm run web:build — do not edit directly.
"use strict";
(() => {
  // web/src/review/lightbox/svg-prep.ts
  var cloneSeq = 0;
  function isDiagramElement(el) {
    return el instanceof HTMLImageElement || el instanceof SVGSVGElement;
  }
  function resolveDiagramLabel(el) {
    const tag = el.tagName ? el.tagName.toLowerCase() : "";
    if (tag === "img") {
      const alt = (el.getAttribute("alt") || "").trim();
      return alt || "PlantUML diagram";
    }
    const titleEl = el.querySelector("title");
    const titleText = titleEl && titleEl.textContent ? titleEl.textContent.trim() : "";
    if (titleText) return titleText;
    const existingLabel = (el.getAttribute("aria-label") || "").trim();
    return existingLabel || "Mermaid diagram";
  }
  function clearTriggerPresentation(el) {
    el.removeAttribute("tabindex");
    el.removeAttribute("role");
    el.removeAttribute("aria-label");
    el.classList.remove("review-diagram-zoomable");
  }
  function syncTrigger(el, isExcluded) {
    if (!isDiagramElement(el)) return;
    if (isExcluded && isExcluded(el)) return;
    if (el.dataset && el.dataset.diagramReady === "1") {
      const label = resolveDiagramLabel(el);
      el.setAttribute("tabindex", "0");
      el.setAttribute("role", "button");
      el.setAttribute("aria-label", label);
      el.classList.add("review-diagram-zoomable");
    } else {
      clearTriggerPresentation(el);
    }
  }
  function syncSubtree(scope, isExcluded) {
    if (!scope || scope.nodeType !== 1) return;
    if (isDiagramElement(scope)) {
      syncTrigger(scope, isExcluded);
    }
    if (!(scope instanceof Element)) return;
    const candidates = scope.querySelectorAll("[data-diagram-ready], .review-diagram-zoomable");
    for (const el of candidates) {
      syncTrigger(el, isExcluded);
    }
  }
  function rewriteUrlRefs(value, idMap) {
    return value.replace(/url\(\s*(['"]?)#([^'")\s]+)\1\s*\)/g, (match, quote, id) => {
      if (!idMap.has(id)) return match;
      return `url(${quote}#${idMap.get(id)}${quote})`;
    });
  }
  function rewriteIdList(value, idMap) {
    return value.split(/\s+/).map((token) => idMap.get(token) ?? token).join(" ");
  }
  function rewriteStyleReferences(text, idMap) {
    return text.replace(/#([^"'\s).,;:>{}+\[~\]/\\]+)/g, (match, id) => {
      if (!idMap.has(id)) return match;
      return `#${idMap.get(id)}`;
    });
  }
  function namespaceSvgIds(svgEl) {
    const prefix = `review-lb-${++cloneSeq}-`;
    const elements = [svgEl, ...svgEl.querySelectorAll("*")];
    const idMap = /* @__PURE__ */ new Map();
    for (const el of elements) {
      const origId = el.getAttribute("id");
      if (!origId) continue;
      const nextId = `${prefix}${origId}`;
      idMap.set(origId, nextId);
      el.setAttribute("id", nextId);
    }
    if (idMap.size === 0) return;
    for (const el of elements) {
      for (const attr of Array.from(el.attributes)) {
        if (attr.name === "id") continue;
        let next = attr.value;
        const local = attr.localName || attr.name;
        if (local === "href" && next.startsWith("#")) {
          const targetId = next.slice(1);
          if (idMap.has(targetId)) next = `#${idMap.get(targetId)}`;
        } else if (attr.name === "aria-labelledby" || attr.name === "aria-describedby") {
          next = rewriteIdList(next, idMap);
        } else if (next.indexOf("url(") !== -1) {
          next = rewriteUrlRefs(next, idMap);
        }
        if (next === attr.value) continue;
        if (attr.namespaceURI) {
          el.setAttributeNS(attr.namespaceURI, attr.name, next);
        } else {
          el.setAttribute(attr.name, next);
        }
      }
      if (el.localName === "style" && el.textContent) {
        const rewritten = rewriteStyleReferences(el.textContent, idMap);
        if (rewritten !== el.textContent) el.textContent = rewritten;
      }
    }
  }
  function measureSvgIntrinsicSize(svgEl) {
    const viewBox = svgEl.viewBox && svgEl.viewBox.baseVal;
    if (viewBox && viewBox.width > 0 && viewBox.height > 0) {
      return { width: viewBox.width, height: viewBox.height };
    }
    const widthAttr = Number.parseFloat(svgEl.getAttribute("width") || "");
    const heightAttr = Number.parseFloat(svgEl.getAttribute("height") || "");
    if (Number.isFinite(widthAttr) && widthAttr > 0 && Number.isFinite(heightAttr) && heightAttr > 0) {
      return { width: widthAttr, height: heightAttr };
    }
    const rect = svgEl.getBoundingClientRect();
    if (rect.width > 0 && rect.height > 0) {
      return { width: rect.width, height: rect.height };
    }
    return { width: 600, height: 400 };
  }
  function buildSvgClone(sourceSvg, size) {
    const clone = sourceSvg.cloneNode(true);
    delete clone.dataset.diagramReady;
    clearTriggerPresentation(clone);
    namespaceSvgIds(clone);
    if (!clone.getAttribute("viewBox")) {
      clone.setAttribute("viewBox", `0 0 ${size.width} ${size.height}`);
    }
    clone.style.maxWidth = "none";
    clone.style.maxHeight = "none";
    clone.setAttribute("width", "100%");
    clone.setAttribute("height", "100%");
    return clone;
  }

  // web/src/review/review-lightbox.ts
  var MIN_SCALE = 0.5;
  var MAX_SCALE = 6;
  var ZOOM_STEP = 1.25;
  var STAGE_PADDING = 24;
  var DRAG_THRESHOLD_PX = 3;
  var WHEEL_LINE_PX = 16;
  var WHEEL_ZOOM_NOTCH_PX = 100;
  var activeRoot = null;
  var observer = null;
  var overlay = null;
  var activeTrigger = null;
  var reparentedImage = null;
  var intrinsicWidth = 600;
  var intrinsicHeight = 400;
  var baseWidth = 600;
  var baseHeight = 400;
  var scale = 1;
  var tx = 0;
  var ty = 0;
  var isPannable = false;
  var isOpen = false;
  var didDrag = false;
  var pointerDownOnBackdrop = false;
  var dragStart = null;
  var pinchState = null;
  var activePointers = /* @__PURE__ */ new Map();
  function clamp(value, min, max) {
    return Math.min(max, Math.max(min, value));
  }
  function isInsideOverlay(el) {
    return Boolean(overlay && overlay.backdrop.contains(el));
  }
  function handleMutations(mutations) {
    for (const mutation of mutations) {
      if (mutation.type === "attributes") {
        syncTrigger(mutation.target, isInsideOverlay);
      } else if (mutation.type === "childList") {
        for (const node of mutation.addedNodes) {
          if (node.nodeType === 1) syncSubtree(node, isInsideOverlay);
        }
      }
    }
  }
  function findReadyTrigger(target) {
    if (!activeRoot || !(target instanceof Element) || typeof target.closest !== "function") {
      return null;
    }
    const trigger = target.closest('[data-diagram-ready="1"]');
    if (!trigger || !activeRoot.contains(trigger) || !isDiagramElement(trigger)) return null;
    return trigger;
  }
  function handleRootClick(event) {
    const trigger = findReadyTrigger(event.target);
    if (!trigger) return;
    event.preventDefault();
    open(trigger);
  }
  function handleRootKeydown(event) {
    if (event.key !== "Enter" && event.key !== " ") return;
    const trigger = findReadyTrigger(event.target);
    if (!trigger) return;
    event.preventDefault();
    open(trigger);
  }
  function createButton(text, label, dataAttr) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "review-lightbox-btn";
    button.textContent = text;
    if (label) button.setAttribute("aria-label", label);
    button.setAttribute(dataAttr, "1");
    return button;
  }
  function buildOverlay() {
    const backdrop = document.createElement("div");
    backdrop.className = "review-lightbox-backdrop";
    backdrop.setAttribute("role", "dialog");
    backdrop.setAttribute("aria-modal", "true");
    backdrop.setAttribute("data-diagram-lightbox", "1");
    backdrop.hidden = true;
    const toolbar = document.createElement("div");
    toolbar.className = "review-lightbox-toolbar";
    const titleEl = document.createElement("span");
    titleEl.className = "review-lightbox-title";
    titleEl.setAttribute("data-lightbox-title", "1");
    const controls = document.createElement("div");
    controls.className = "review-lightbox-controls";
    const zoomEl = document.createElement("span");
    zoomEl.className = "review-lightbox-zoom";
    zoomEl.setAttribute("data-lightbox-zoom", "1");
    zoomEl.textContent = "100%";
    const zoomOutBtn = createButton("-", "Zoom out", "data-lightbox-zoom-out");
    const zoomInBtn = createButton("+", "Zoom in", "data-lightbox-zoom-in");
    const resetBtn = createButton("Reset", "", "data-lightbox-reset");
    const closeBtn = createButton("Close", "", "data-lightbox-close");
    controls.append(zoomEl, zoomOutBtn, zoomInBtn, resetBtn, closeBtn);
    toolbar.append(titleEl, controls);
    const stage = document.createElement("div");
    stage.className = "review-lightbox-stage";
    stage.setAttribute("data-lightbox-stage", "1");
    const canvas = document.createElement("div");
    canvas.className = "review-lightbox-canvas";
    canvas.setAttribute("data-lightbox-canvas", "1");
    stage.appendChild(canvas);
    backdrop.append(toolbar, stage);
    document.body.appendChild(backdrop);
    zoomOutBtn.addEventListener("click", () => setScale(scale / ZOOM_STEP));
    zoomInBtn.addEventListener("click", () => setScale(scale * ZOOM_STEP));
    resetBtn.addEventListener("click", resetTransform);
    closeBtn.addEventListener("click", close);
    backdrop.addEventListener("click", (event) => {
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
    stage.addEventListener("dragstart", (event) => {
      event.preventDefault();
    });
    stage.addEventListener("pointerdown", handlePointerDown);
    stage.addEventListener("pointermove", handlePointerMove);
    stage.addEventListener("pointerup", handlePointerEnd);
    stage.addEventListener("pointercancel", handlePointerEnd);
    return { backdrop, titleEl, zoomEl, closeBtn, stage, canvas };
  }
  function ensureOverlay() {
    if (!overlay) overlay = buildOverlay();
    return overlay;
  }
  function getStageAvailability() {
    if (!overlay) return { width: 1, height: 1 };
    const rect = overlay.stage.getBoundingClientRect();
    return {
      width: Math.max(1, rect.width - STAGE_PADDING * 2),
      height: Math.max(1, rect.height - STAGE_PADDING * 2)
    };
  }
  function normalizeWheelDeltas(event, avail) {
    if (event.deltaMode === WheelEvent.DOM_DELTA_LINE) {
      return { x: event.deltaX * WHEEL_LINE_PX, y: event.deltaY * WHEEL_LINE_PX };
    }
    if (event.deltaMode === WheelEvent.DOM_DELTA_PAGE) {
      return { x: event.deltaX * avail.width, y: event.deltaY * avail.height };
    }
    return { x: event.deltaX, y: event.deltaY };
  }
  function setDraggingState(stage, active) {
    if (active) {
      stage.dataset.dragging = "1";
    } else {
      delete stage.dataset.dragging;
    }
  }
  function mountImage(img, canvas) {
    const rect = img.getBoundingClientRect();
    const width = img.naturalWidth || rect.width || 600;
    const height = img.naturalHeight || rect.height || 400;
    const savedStyleCssText = img.style.cssText;
    const savedDraggableAttr = img.getAttribute("draggable");
    img.setAttribute("draggable", "false");
    const placeholder = document.createElement("span");
    placeholder.className = "review-lightbox-placeholder";
    placeholder.setAttribute("aria-hidden", "true");
    if (rect.width > 0) placeholder.style.width = `${rect.width}px`;
    if (rect.height > 0) placeholder.style.height = `${rect.height}px`;
    if (img.parentNode) {
      img.parentNode.insertBefore(placeholder, img);
    }
    img.style.width = "100%";
    img.style.height = "100%";
    img.style.maxWidth = "none";
    img.style.maxHeight = "none";
    img.style.display = "block";
    img.style.objectFit = "contain";
    canvas.appendChild(img);
    clearTriggerPresentation(img);
    return {
      session: { img, placeholder, savedStyleCssText, savedDraggableAttr },
      width,
      height
    };
  }
  function restoreImage(session, canvas) {
    const { img, placeholder, savedStyleCssText, savedDraggableAttr } = session;
    if (placeholder.parentNode) {
      placeholder.parentNode.replaceChild(img, placeholder);
    } else if (img.parentNode === canvas) {
      img.remove();
    }
    img.style.cssText = savedStyleCssText;
    if (savedDraggableAttr === null) {
      img.removeAttribute("draggable");
    } else {
      img.setAttribute("draggable", savedDraggableAttr);
    }
  }
  function clampPan(avail) {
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
  function applyTransform(avail = getStageAvailability()) {
    if (!overlay) return;
    isPannable = clampPan(avail);
    const roundedX = Math.round(tx);
    const roundedY = Math.round(ty);
    const roundedScale = Number(scale.toFixed(4));
    if (isPannable) {
      overlay.stage.dataset.pannable = "1";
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
  function refit() {
    if (!isOpen || !overlay) return;
    const avail = getStageAvailability();
    const fitRatio = Math.min(avail.width / intrinsicWidth, avail.height / intrinsicHeight);
    baseWidth = Math.max(1, Math.round(intrinsicWidth * fitRatio));
    baseHeight = Math.max(1, Math.round(intrinsicHeight * fitRatio));
    overlay.canvas.style.width = `${baseWidth}px`;
    overlay.canvas.style.height = `${baseHeight}px`;
    applyTransform(avail);
  }
  function setScale(nextScale, avail) {
    scale = clamp(nextScale, MIN_SCALE, MAX_SCALE);
    applyTransform(avail);
  }
  function resetTransform() {
    scale = 1;
    tx = 0;
    ty = 0;
    applyTransform();
  }
  function getTwoPointerMetrics() {
    const points = Array.from(activePointers.values());
    const first = points[0];
    const second = points[1];
    return {
      distance: Math.hypot(second.x - first.x, second.y - first.y),
      midX: (first.x + second.x) * 0.5,
      midY: (first.y + second.y) * 0.5
    };
  }
  function startPinchGesture() {
    const metrics = getTwoPointerMetrics();
    dragStart = null;
    pinchState = {
      startDistance: metrics.distance,
      startScale: scale,
      startMidX: metrics.midX,
      startMidY: metrics.midY,
      startTx: tx,
      startTy: ty
    };
  }
  function handlePointerDown(event) {
    if (!isOpen || !overlay) return;
    if (event.pointerType === "mouse" && event.button !== 0) return;
    const isPrimaryMouse = event.pointerType === "mouse";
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
    if (typeof overlay.stage.setPointerCapture === "function") {
      try {
        overlay.stage.setPointerCapture(event.pointerId);
      } catch {
      }
    }
  }
  function handlePointerMove(event) {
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
  function handlePointerEnd(event) {
    activePointers.delete(event.pointerId);
    if (overlay && typeof overlay.stage.releasePointerCapture === "function") {
      try {
        overlay.stage.releasePointerCapture(event.pointerId);
      } catch {
      }
    }
    if (activePointers.size < 2) pinchState = null;
    if (activePointers.size === 0) {
      dragStart = null;
      if (overlay) setDraggingState(overlay.stage, false);
    }
  }
  function handleWheel(event) {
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
  function handleEscapeKeydown(event) {
    if (event.key !== "Escape" || !isOpen) return;
    event.preventDefault();
    event.stopPropagation();
    close();
  }
  function handleViewportChange() {
    refit();
  }
  function open(triggerEl) {
    if (!triggerEl || triggerEl.dataset.diagramReady !== "1") return;
    if (isOpen) close();
    const ui = ensureOverlay();
    const label = resolveDiagramLabel(triggerEl);
    activeTrigger = triggerEl;
    ui.backdrop.setAttribute("aria-label", label);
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
    document.addEventListener("keydown", handleEscapeKeydown, true);
    ui.backdrop.addEventListener("wheel", handleWheel, { passive: false });
    window.addEventListener("resize", handleViewportChange, { passive: true });
    window.addEventListener("orientationchange", handleViewportChange, { passive: true });
    refit();
    ui.closeBtn.focus({ preventScroll: true });
  }
  function close() {
    if (!isOpen || !overlay) return;
    isOpen = false;
    document.removeEventListener("keydown", handleEscapeKeydown, true);
    overlay.backdrop.removeEventListener("wheel", handleWheel);
    window.removeEventListener("resize", handleViewportChange);
    window.removeEventListener("orientationchange", handleViewportChange);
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
      if (typeof triggerToFocus.focus === "function") {
        triggerToFocus.focus({ preventScroll: true });
      }
    }
  }
  function detach() {
    if (observer) {
      observer.disconnect();
      observer = null;
    }
    if (activeRoot) {
      activeRoot.removeEventListener("click", handleRootClick);
      activeRoot.removeEventListener("keydown", handleRootKeydown);
      activeRoot = null;
    }
  }
  function attach(docRoot) {
    if (!docRoot) return;
    if (activeRoot === docRoot) {
      syncSubtree(docRoot, isInsideOverlay);
      return;
    }
    detach();
    activeRoot = docRoot;
    activeRoot.addEventListener("click", handleRootClick);
    activeRoot.addEventListener("keydown", handleRootKeydown);
    if (typeof MutationObserver === "function") {
      observer = new MutationObserver(handleMutations);
      observer.observe(activeRoot, {
        subtree: true,
        childList: true,
        attributes: true,
        attributeFilter: ["data-diagram-ready"]
      });
    }
    syncSubtree(activeRoot, isInsideOverlay);
  }
  function enhanceDocument(root) {
    const scope = root || activeRoot;
    if (scope instanceof Node) {
      syncSubtree(scope, isInsideOverlay);
    }
  }
  window.LensReviewLightbox = { attach, enhanceDocument, close };
})();
