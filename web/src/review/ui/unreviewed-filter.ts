import type {
  ReviewUnreviewedController,
  ReviewUnreviewedControllerOptions,
  ReviewUnreviewedControls,
} from '../types';

export function findNextSectionTarget(
  root: ParentNode | null,
  predicate: (sectionEl: HTMLElement) => boolean,
  lastKey: string,
  stickyOffset: number,
  preferFirst?: boolean,
): HTMLElement | null {
  if (!root) return null;
  const allSections = Array.from(root.querySelectorAll<HTMLElement>('section.review-section'));
  const targets = allSections.filter(predicate);
  if (targets.length === 0) return null;
  if (lastKey) {
    const lastIdx = allSections.findIndex((sec) => sec.dataset.sectionKey === lastKey);
    if (lastIdx >= 0) {
      for (let idx = lastIdx + 1; idx < allSections.length; idx += 1) {
        if (predicate(allSections[idx])) return allSections[idx];
      }
      return targets[0];
    }
  }
  if (preferFirst || window.scrollY <= 1) return targets[0];
  return targets.find((sec) => sec.getBoundingClientRect().top > stickyOffset - 1) || targets[0];
}

export function scrollToSectionTarget(
  target: HTMLElement | null,
  stickyOffset: number,
  beginProgrammaticScroll?: ((durationMs?: number) => void) | null,
): void {
  if (!target) return;
  if (typeof beginProgrammaticScroll === 'function') {
    beginProgrammaticScroll(500);
  }
  const targetTop = Math.max(0, window.scrollY + target.getBoundingClientRect().top - stickyOffset);
  window.scrollTo({ top: targetTop, behavior: 'auto' });
  if (!target.hasAttribute('tabindex')) {
    target.setAttribute('tabindex', '-1');
  }
  if (typeof target.focus === 'function') {
    target.focus({ preventScroll: true });
  }
}

export function buildUnreviewedControls(
  onToggle?: () => void,
  onNext?: () => void,
): ReviewUnreviewedControls {
  const toggleBtn = document.createElement('button');
  toggleBtn.type = 'button';
  toggleBtn.className = 'review-comment-btn review-unreviewed-only-btn';
  toggleBtn.dataset.unreviewedOnlyToggle = '1';
  toggleBtn.textContent = 'Unreviewed Only';
  toggleBtn.addEventListener('click', () => {
    if (typeof onToggle === 'function') onToggle();
  });

  const nextBtn = document.createElement('button');
  nextBtn.type = 'button';
  nextBtn.className = 'review-comment-btn review-next-unreviewed-btn';
  nextBtn.dataset.nextUnreviewedBtn = '1';
  nextBtn.textContent = 'Next Unreviewed';
  nextBtn.addEventListener('click', () => {
    if (typeof onNext === 'function') onNext();
  });

  return { toggleBtn, nextBtn };
}

export function buildUnreviewedEmptyNotice(message: string, onShowAll?: () => void): HTMLDivElement {
  const notice = document.createElement('div');
  notice.className = 'review-notice review-unreviewed-empty';
  notice.setAttribute('role', 'status');
  notice.dataset.unreviewedEmpty = '1';
  const text = document.createElement('p');
  text.textContent = message;
  notice.appendChild(text);
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'review-comment-btn';
  btn.dataset.showAllSectionsBtn = '1';
  btn.textContent = 'Show All Sections';
  btn.addEventListener('click', () => {
    if (typeof onShowAll === 'function') onShowAll();
  });
  notice.appendChild(btn);
  return notice;
}

export function createUnreviewedController(
  options?: ReviewUnreviewedControllerOptions,
): ReviewUnreviewedController {
  const opts = options || {};
  const docRoot = opts.docRoot || null;
  const hasActiveMarkdown =
    typeof opts.hasActiveMarkdown === 'function' ? opts.hasActiveMarkdown : () => false;
  const readStickyOffset =
    typeof opts.readStickyOffset === 'function' ? opts.readStickyOffset : () => 96;
  const beginProgrammaticScroll =
    typeof opts.beginProgrammaticScroll === 'function' ? opts.beginProgrammaticScroll : null;
  const syncStickyOffset =
    typeof opts.syncStickyOffset === 'function' ? opts.syncStickyOffset : null;
  const clearChangedOnly =
    typeof opts.clearChangedOnly === 'function' ? opts.clearChangedOnly : null;

  let unreviewedOnly = false;
  let lastUnreviewedKey = '';

  function isSectionHiddenByChangedOnly(sectionEl: HTMLElement): boolean {
    return Boolean(
      docRoot &&
        docRoot.classList.contains('is-changed-only') &&
        sectionEl.dataset.baseStatus === 'unchanged',
    );
  }

  function isVisibleUnreviewedSection(sectionEl: HTMLElement): boolean {
    return (
      sectionEl.dataset.sectionState !== 'reviewed' && !isSectionHiddenByChangedOnly(sectionEl)
    );
  }

  function visibleUnreviewedSections(): HTMLElement[] {
    if (!docRoot) return [];
    return Array.from(docRoot.querySelectorAll<HTMLElement>('section.review-section')).filter(
      isVisibleUnreviewedSection,
    );
  }

  function syncControls(): void {
    const metaWrap = document.getElementById('review-file-meta-wrap');
    const hasSections = Boolean(
      hasActiveMarkdown() && docRoot && docRoot.querySelector('section.review-section'),
    );
    if (!hasSections) {
      if (docRoot) {
        docRoot.classList.remove('is-unreviewed-only');
        const existingNotice = docRoot.querySelector('[data-unreviewed-empty]');
        if (existingNotice) existingNotice.remove();
      }
      if (metaWrap) {
        for (const node of metaWrap.querySelectorAll(
          '[data-unreviewed-only-toggle], [data-next-unreviewed-btn]',
        )) {
          node.remove();
        }
      }
      return;
    }

    if (!docRoot) return;
    docRoot.classList.toggle('is-unreviewed-only', unreviewedOnly);
    const visibleRemaining = visibleUnreviewedSections();

    if (metaWrap) {
      const anchor = metaWrap.querySelector('[data-mark-file-reviewed]') || null;
      let toggleBtn = metaWrap.querySelector<HTMLButtonElement>('[data-unreviewed-only-toggle]');
      let nextBtn = metaWrap.querySelector<HTMLButtonElement>('[data-next-unreviewed-btn]');
      if (!toggleBtn || !nextBtn) {
        const built = buildUnreviewedControls(
          () => setUnreviewedOnly(!unreviewedOnly),
          jumpToNextUnreviewed,
        );
        if (!toggleBtn) {
          toggleBtn = built.toggleBtn;
          metaWrap.insertBefore(toggleBtn, anchor);
        }
        if (!nextBtn) {
          nextBtn = built.nextBtn;
          metaWrap.insertBefore(nextBtn, anchor);
        }
      }
      toggleBtn.setAttribute('aria-pressed', unreviewedOnly ? 'true' : 'false');
      nextBtn.disabled = visibleRemaining.length === 0;
    }

    const existingNotice = docRoot.querySelector('[data-unreviewed-empty]');
    if (unreviewedOnly && visibleRemaining.length === 0) {
      const hasHiddenUnreviewed = Boolean(
        docRoot.classList.contains('is-changed-only') &&
          docRoot.querySelector('section.review-section:not([data-section-state="reviewed"])'),
      );
      const message = hasHiddenUnreviewed
        ? 'No changed sections remain unreviewed.'
        : 'All sections in this file are reviewed.';
      if (existingNotice) {
        const textEl = existingNotice.querySelector('p');
        if (textEl && textEl.textContent !== message) {
          textEl.textContent = message;
        }
      } else {
        const unavailableNotice = docRoot.querySelector('.review-base-diff-unavailable');
        const insertBefore = unavailableNotice ? unavailableNotice.nextSibling : docRoot.firstChild;
        docRoot.insertBefore(buildUnreviewedEmptyNotice(message, showAllSections), insertBefore);
      }
    } else if (existingNotice) {
      existingNotice.remove();
    }
  }

  function setUnreviewedOnly(nextValue: boolean): void {
    unreviewedOnly = Boolean(nextValue);
    lastUnreviewedKey = '';
    syncControls();
    if (syncStickyOffset) syncStickyOffset();
  }

  function showAllSections(): void {
    unreviewedOnly = false;
    lastUnreviewedKey = '';
    if (docRoot && docRoot.classList.contains('is-changed-only') && clearChangedOnly) {
      clearChangedOnly();
      return;
    }
    syncControls();
    if (syncStickyOffset) syncStickyOffset();
  }

  function jumpToNextUnreviewed(): void {
    const stickyOffset = readStickyOffset();
    const target = findNextSectionTarget(
      docRoot,
      isVisibleUnreviewedSection,
      lastUnreviewedKey,
      stickyOffset,
    );
    if (!target) return;
    lastUnreviewedKey = target.dataset.sectionKey || '';
    scrollToSectionTarget(target, stickyOffset, beginProgrammaticScroll);
  }

  function revealFragmentIfReviewedHidden(root: ParentNode | null, hash: string): void {
    if (!unreviewedOnly || !root || !hash || /^#L\d+/.test(hash)) return;
    let id: string;
    try {
      id = decodeURIComponent(hash.slice(1));
    } catch {
      return;
    }
    if (!id) return;
    const target = document.getElementById(id);
    if (
      target &&
      root.contains(target) &&
      target.closest('section.review-section[data-section-state="reviewed"]')
    ) {
      setUnreviewedOnly(false);
    }
  }

  function reset(): void {
    unreviewedOnly = false;
    lastUnreviewedKey = '';
  }

  return {
    syncControls,
    setUnreviewedOnly,
    showAllSections,
    jumpToNextUnreviewed,
    revealFragmentIfReviewedHidden,
    reset,
  };
}
