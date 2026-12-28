import type {
  DraftFieldSnapshot,
  ErrorPayload,
  OpenDetailsSnapshot,
  PreservedAnchor,
  PreservedViewState,
  SectionKey,
} from './types';

function parseSectionKey(sectionEl: HTMLElement | null | undefined): SectionKey | null {
  const raw = sectionEl && sectionEl.dataset ? sectionEl.dataset.sectionKey : '';
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (Array.isArray(parsed) && parsed.length === 2 && Array.isArray(parsed[0])) {
      return { heading_path: parsed[0] as string[], occurrence: Number(parsed[1]) || 0 };
    }
  } catch {
    return null;
  }
  return null;
}

async function readErrorMessage(response: Response, fallback: string): Promise<string> {
  try {
    const data = (await response.json()) as ErrorPayload | null;
    if (data && data.message) return data.message;
  } catch {
    return fallback;
  }
  return fallback;
}

function captureDraftFields(root: ParentNode | null | undefined): Map<string, DraftFieldSnapshot> {
  const draftValues = new Map<string, DraftFieldSnapshot>();
  if (!root) return draftValues;
  for (const field of root.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-draft-key]')) {
    const draftKey = field.dataset.draftKey;
    if (!draftKey) continue;
    draftValues.set(draftKey, {
      value: field.value,
      focused: document.activeElement === field,
      selectionStart: typeof field.selectionStart === 'number' ? field.selectionStart : null,
      selectionEnd: typeof field.selectionEnd === 'number' ? field.selectionEnd : null,
    });
  }
  return draftValues;
}

function restoreDraftFields(
  root: ParentNode | null | undefined,
  draftValues: Map<string, DraftFieldSnapshot> | null | undefined,
): void {
  if (!root || !draftValues) return;
  for (const field of root.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('[data-draft-key]')) {
    const draftKey = field.dataset.draftKey;
    if (!draftKey) continue;
    const stored = draftValues.get(draftKey);
    if (!stored) continue;
    field.value = stored.value;
    if (!stored.focused || typeof field.focus !== 'function') continue;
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

function captureOpenDetails(docRoot: ParentNode): OpenDetailsSnapshot[] {
  const openDetails: OpenDetailsSnapshot[] = [];
  const detailsList = docRoot.querySelectorAll<HTMLDetailsElement>('details');
  detailsList.forEach((details, index) => {
    if (!details.open) return;
    const summary = details.querySelector('summary');
    const section = details.closest<HTMLElement>('section.review-section');
    openDetails.push({
      key: details.dataset.detailsKey || '',
      sectionKey: section ? section.dataset.sectionKey || '' : '',
      summaryText: summary && summary.textContent ? summary.textContent.trim() : '',
      index,
    });
  });
  return openDetails;
}

function readStickyOffset(fallback: number): number {
  const raw = window.getComputedStyle(document.documentElement).getPropertyValue('--review-sticky-offset');
  const parsed = Number.parseFloat(raw);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

function isVisibleSection(el: HTMLElement | null): boolean {
  return Boolean(el) && el !== null && el.getClientRects().length > 0;
}

function captureActiveAnchor(docRoot: ParentNode): PreservedAnchor | null {
  if (/^#L\d+(?:-L\d+)?$/.test(window.location.hash)) {
    return { kind: 'line', hash: window.location.hash };
  }
  const stickyOffset = readStickyOffset(140);
  const sections = Array.from(docRoot.querySelectorAll<HTMLElement>('section.review-section')).filter(
    isVisibleSection,
  );
  let best: HTMLElement | null = null;
  for (const sec of sections) {
    if (sec.getBoundingClientRect().top <= stickyOffset) best = sec;
  }
  if (!best && sections.length > 0 && window.scrollY > 40) {
    best = sections[0];
  }
  if (!best) return null;
  const parsed = parseSectionKey(best);
  if (!parsed) return null;
  return {
    kind: 'section',
    heading_path: parsed.heading_path,
    occurrence: parsed.occurrence,
    offsetTop: best.getBoundingClientRect().top,
  };
}

function captureState(docRoot: ParentNode | null | undefined): PreservedViewState {
  return {
    scrollX: window.scrollX,
    scrollY: window.scrollY,
    openDetails: docRoot ? captureOpenDetails(docRoot) : [],
    draftValues: captureDraftFields(docRoot),
    anchor: docRoot ? captureActiveAnchor(docRoot) : null,
  };
}

function restoreOpenDetails(docRoot: ParentNode, openDetails: OpenDetailsSnapshot[]): void {
  const detailsList = Array.from(docRoot.querySelectorAll<HTMLDetailsElement>('details'));
  for (const item of openDetails) {
    let match: HTMLDetailsElement | undefined | null = item.key
      ? detailsList.find((d) => d.dataset.detailsKey === item.key)
      : null;
    if (!match && item.summaryText) {
      match = detailsList.find((d) => {
        const section = d.closest<HTMLElement>('section.review-section');
        const summary = d.querySelector('summary');
        return Boolean(
          (!item.sectionKey || (section && section.dataset.sectionKey === item.sectionKey)) &&
            summary &&
            summary.textContent &&
            summary.textContent.trim() === item.summaryText,
        );
      });
    }
    if (!match && item.index < detailsList.length) {
      match = detailsList[item.index];
    }
    if (match) match.open = true;
  }
}

function restoreSectionAnchor(
  docRoot: ParentNode,
  saved: PreservedViewState,
  anchor: Extract<PreservedAnchor, { kind: 'section' }>,
): void {
  const sections = Array.from(docRoot.querySelectorAll<HTMLElement>('section.review-section')).filter(
    isVisibleSection,
  );
  const exactKey = JSON.stringify([anchor.heading_path, anchor.occurrence]);
  const exact = sections.find((s) => s.dataset.sectionKey === exactKey);
  if (exact) {
    const offsetTop = typeof anchor.offsetTop === 'number' ? anchor.offsetTop : null;
    if (offsetTop !== null) {
      window.scrollTo(
        saved.scrollX,
        Math.max(0, window.scrollY + exact.getBoundingClientRect().top - offsetTop),
      );
    } else {
      window.scrollTo(saved.scrollX, saved.scrollY);
    }
    return;
  }
  const path = anchor.heading_path.slice();
  while (path.length > 0) {
    path.pop();
    const parentKey = JSON.stringify([path, 0]);
    const parentEl = sections.find((s) => {
      if (s.dataset.sectionKey === parentKey) return true;
      const parsed = parseSectionKey(s);
      return Boolean(
        parsed &&
          parsed.heading_path.length === path.length &&
          parsed.heading_path.every((seg, idx) => seg === path[idx]),
      );
    });
    if (parentEl && typeof parentEl.scrollIntoView === 'function') {
      parentEl.scrollIntoView({ block: 'start' });
      return;
    }
  }
  window.scrollTo(0, 0);
}

function restoreState(
  docRoot: ParentNode | null | undefined,
  saved: PreservedViewState | null | undefined,
  highlightSourceTarget?: ((docRoot: ParentNode, hash: string) => boolean) | null,
): void {
  if (!docRoot || !saved) return;
  restoreOpenDetails(docRoot, saved.openDetails);
  restoreDraftFields(docRoot, saved.draftValues);

  if (saved.anchor && saved.anchor.kind === 'line') {
    if (!highlightSourceTarget || !highlightSourceTarget(docRoot, saved.anchor.hash)) {
      window.scrollTo(0, 0);
    }
    return;
  }
  if (saved.anchor && saved.anchor.kind === 'section') {
    restoreSectionAnchor(docRoot, saved, saved.anchor);
    return;
  }
  window.scrollTo(saved.scrollX, saved.scrollY);
}

window.LensReviewPreservation = {
  parseSectionKey,
  readErrorMessage,
  readStickyOffset,
  captureDraftFields,
  restoreDraftFields,
  captureState,
  restoreState,
};

export {};
