import {
  buildBaseBadge,
  buildRemovedSectionsDisclosure,
  buildSourceDiffTable,
  buildUnavailableNotice,
  buildUnifiedDiffTable,
  clearDiffArtifacts,
  clearTargetedRows,
  readEmbeddedComparison,
  removeHeaderControls,
  summarizeComparison,
  tagFullSourceRows,
} from './diff/diff-render';
import type {
  ReviewBaseComparison,
  ReviewDiffBridge,
  ReviewDiffDocumentMeta,
  ReviewDiffHunk,
  ReviewSourceViewMode,
} from './types';

interface SourceDiffState {
  fullTable: HTMLTableElement;
  diffTable: HTMLTableElement | null;
  diffLineSet: Set<number> | null;
  sourceContent: HTMLElement;
  fullLineCount: number;
  sourceMode: ReviewSourceViewMode;
  hasSourceToggle: boolean;
  activeKind: string;
  toggleEl: HTMLDivElement | null;
}

const preservation = window.LensReviewPreservation || null;
const ui = window.LensReviewUi || null;

let bridge: ReviewDiffBridge | null = null;
let currentComparison: ReviewBaseComparison | null = null;
let currentDocRoot: HTMLElement | null = null;
let changedOnly = false;
let lastChangedKey = '';
let restartChangedCursor = false;
let preferredSourceMode: ReviewSourceViewMode | null = null;
let sourceState: SourceDiffState | null = null;

function readStickyOffset(): number {
  if (preservation && typeof preservation.readStickyOffset === 'function') {
    return preservation.readStickyOffset(96);
  }
  const raw = window
    .getComputedStyle(document.documentElement)
    .getPropertyValue('--review-sticky-offset');
  const parsed = Number.parseFloat(raw);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : 96;
}

function toggleSectionDiff(
  sectionEl: HTMLElement,
  button: HTMLButtonElement,
  hunks: ReadonlyArray<ReviewDiffHunk> | undefined,
): void {
  const bodyEl = sectionEl.querySelector<HTMLElement>(':scope > .review-section-body');
  if (!bodyEl) return;
  const enteringDiff = sectionEl.dataset.diffMode !== 'diff';
  let diffView = sectionEl.querySelector<HTMLElement>(':scope > .review-section-diff-view');
  if (enteringDiff) {
    if (!diffView) {
      diffView = document.createElement('div');
      diffView.className = 'review-section-diff-view';
      diffView.dataset.sectionDiffView = '1';
      diffView.appendChild(buildUnifiedDiffTable(hunks));
      if (bodyEl.nextSibling) {
        sectionEl.insertBefore(diffView, bodyEl.nextSibling);
      } else {
        sectionEl.appendChild(diffView);
      }
    }
    bodyEl.hidden = true;
    diffView.hidden = false;
    sectionEl.dataset.diffMode = 'diff';
    button.textContent = 'Rendered';
    button.setAttribute('aria-pressed', 'true');
  } else {
    bodyEl.hidden = false;
    if (diffView) diffView.hidden = true;
    sectionEl.dataset.diffMode = 'rendered';
    button.textContent = 'Diff';
    button.setAttribute('aria-pressed', 'false');
  }
}

function buildSectionDiffToggle(
  sectionEl: HTMLElement,
  hunks: ReadonlyArray<ReviewDiffHunk> | undefined,
): HTMLButtonElement {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'review-comment-btn review-section-diff-toggle';
  button.dataset.sectionDiffToggle = '1';
  button.setAttribute('aria-pressed', 'false');
  button.textContent = 'Diff';
  button.addEventListener('click', () => {
    toggleSectionDiff(sectionEl, button, hunks);
  });
  return button;
}

function applyChangedOnlyState(): void {
  if (currentDocRoot) {
    currentDocRoot.classList.toggle('is-changed-only', changedOnly);
  }
  for (const btn of document.querySelectorAll('[data-changed-only-toggle]')) {
    btn.setAttribute('aria-pressed', changedOnly ? 'true' : 'false');
  }
}

function setChangedOnly(nextValue: boolean): void {
  changedOnly = Boolean(nextValue);
  applyChangedOnlyState();
  if (bridge && typeof bridge.onFilterChanged === 'function') bridge.onFilterChanged();
}

function jumpToNextChanged(): void {
  if (!currentDocRoot || !ui) return;
  const isUnreviewedOnly = currentDocRoot.classList.contains('is-unreviewed-only');
  const isEligible = (sec: HTMLElement): boolean => {
    const status = sec.dataset.baseStatus;
    if (status !== 'added' && status !== 'modified') return false;
    return !(isUnreviewedOnly && sec.dataset.sectionState === 'reviewed');
  };
  const stickyOffset = readStickyOffset();
  const target = ui.findNextSectionTarget(
    currentDocRoot,
    isEligible,
    lastChangedKey,
    stickyOffset,
    restartChangedCursor,
  );
  if (!target) return;
  restartChangedCursor = false;
  lastChangedKey = target.dataset.sectionKey || '';
  ui.scrollToSectionTarget(target, stickyOffset, bridge && bridge.beginProgrammaticScroll);
}

function updateSourceTogglePressed(): void {
  if (!sourceState || !sourceState.toggleEl) return;
  for (const btn of sourceState.toggleEl.querySelectorAll<HTMLElement>('[data-source-view-toggle]')) {
    btn.setAttribute(
      'aria-pressed',
      btn.dataset.sourceViewToggle === sourceState.sourceMode ? 'true' : 'false',
    );
  }
}

function setSourceViewMode(mode: ReviewSourceViewMode): void {
  if (!sourceState || !sourceState.hasSourceToggle) return;
  if (mode !== 'diff' && mode !== 'full') return;
  if (sourceState.sourceMode === mode) return;
  const drafts =
    preservation && typeof preservation.captureDraftFields === 'function'
      ? preservation.captureDraftFields(sourceState.sourceContent)
      : null;
  const outgoingTable =
    sourceState.sourceMode === 'diff' ? sourceState.diffTable : sourceState.fullTable;
  clearTargetedRows(outgoingTable);
  preferredSourceMode = mode;
  sourceState.sourceMode = mode;
  const targetTable = mode === 'diff' ? sourceState.diffTable : sourceState.fullTable;
  if (targetTable) {
    sourceState.sourceContent.replaceChildren(targetTable);
  }
  updateSourceTogglePressed();
  if (bridge && typeof bridge.onSourceModeChanged === 'function') {
    bridge.onSourceModeChanged();
  }
  if (preservation && drafts && typeof preservation.restoreDraftFields === 'function') {
    preservation.restoreDraftFields(sourceState.sourceContent, drafts);
  }
}

function buildSourceViewToggle(initialMode: ReviewSourceViewMode): HTMLDivElement {
  const group = document.createElement('div');
  group.className = 'review-source-view-toggle';
  group.setAttribute('role', 'group');
  group.setAttribute('aria-label', 'Source view mode');
  group.dataset.sourceViewControls = '1';

  const modes: ReadonlyArray<readonly [ReviewSourceViewMode, string]> = [
    ['diff', 'Diff'],
    ['full', 'Full File'],
  ];
  for (const [mode, label] of modes) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'review-comment-btn review-source-view-btn';
    btn.dataset.sourceViewToggle = mode;
    btn.setAttribute('aria-pressed', initialMode === mode ? 'true' : 'false');
    btn.textContent = label;
    btn.addEventListener('click', () => {
      setSourceViewMode(mode);
    });
    group.appendChild(btn);
  }
  return group;
}

function isPlantUmlSourceActive(root: ParentNode | null): boolean {
  const pumlView = root ? root.querySelector('[data-puml-view]') : null;
  if (!pumlView) return true;
  const sourcePanel = pumlView.querySelector<HTMLElement>('[data-puml-panel="source"]');
  return !sourcePanel || !sourcePanel.hidden;
}

function syncPlantUmlTab(mode: string): void {
  if (!sourceState || sourceState.activeKind !== 'plantuml' || !sourceState.toggleEl) return;
  sourceState.toggleEl.hidden = mode !== 'source';
}

function enhanceSourceDocument(
  root: HTMLElement,
  comparison: ReviewBaseComparison | null,
  meta?: ReviewDiffDocumentMeta | null,
): void {
  const metaWrap = document.getElementById('review-file-meta-wrap');
  removeHeaderControls(metaWrap);
  sourceState = null;

  if (comparison && comparison.kind === 'unavailable') {
    root.insertBefore(buildUnavailableNotice(comparison), root.firstChild);
  }

  const sourceContent = root.querySelector<HTMLElement>('.source-content');
  const fullTable = sourceContent
    ? sourceContent.querySelector<HTMLTableElement>('table.source-table')
    : null;
  if (!sourceContent || !fullTable) return;

  fullTable.dataset.sourceViewMode = 'full';
  const sourceComp = comparison && comparison.kind === 'source' ? comparison : null;
  const changedLineSet =
    sourceComp && Array.isArray(sourceComp.changed_new_lines)
      ? new Set(
          sourceComp.changed_new_lines
            .map((lineNo) => Number.parseInt(String(lineNo), 10))
            .filter((parsed) => Number.isFinite(parsed) && parsed >= 1),
        )
      : null;
  const fullLineCount = tagFullSourceRows(fullTable, changedLineSet);
  const activeKind = meta && meta.kind ? meta.kind : 'source';
  const activeStatus = meta && meta.status ? meta.status : '';

  sourceState = {
    fullTable,
    diffTable: null,
    diffLineSet: null,
    sourceContent,
    fullLineCount,
    sourceMode: 'full',
    hasSourceToggle: false,
    activeKind,
    toggleEl: null,
  };

  if (!sourceComp || !sourceComp.has_changes) return;

  const { table: diffTable, diffLineSet } = buildSourceDiffTable(sourceComp.hunks);
  const initialMode: ReviewSourceViewMode =
    preferredSourceMode || (activeStatus === 'added' ? 'full' : 'diff');
  sourceState.diffTable = diffTable;
  sourceState.diffLineSet = diffLineSet;
  sourceState.sourceMode = initialMode;
  sourceState.hasSourceToggle = true;

  const targetTable = initialMode === 'diff' ? diffTable : fullTable;
  if (sourceContent.firstChild !== targetTable || sourceContent.childNodes.length !== 1) {
    sourceContent.replaceChildren(targetTable);
  }

  if (metaWrap) {
    const toggleEl = buildSourceViewToggle(initialMode);
    if (activeKind === 'plantuml') {
      toggleEl.hidden = !isPlantUmlSourceActive(root);
    }
    const anchor = metaWrap.querySelector('[data-add-file-comment], [data-mark-file-reviewed]');
    metaWrap.insertBefore(toggleEl, anchor || null);
    sourceState.toggleEl = toggleEl;
  }
}

function decorateHeader(metaWrap: Element | null): void {
  const targetWrap = metaWrap || document.getElementById('review-file-meta-wrap');
  if (!targetWrap) return;
  removeHeaderControls(targetWrap);

  if (!currentComparison || currentComparison.kind !== 'markdown') {
    return;
  }
  const counts = summarizeComparison(currentComparison);
  if (counts.totalDiffCount === 0) return;

  const anchor =
    targetWrap.querySelector('[data-unreviewed-only-toggle], [data-mark-file-reviewed]') || null;

  const changedOnlyBtn = document.createElement('button');
  changedOnlyBtn.type = 'button';
  changedOnlyBtn.className = 'review-comment-btn review-changed-only-btn';
  changedOnlyBtn.dataset.changedOnlyToggle = '1';
  changedOnlyBtn.setAttribute('aria-pressed', changedOnly ? 'true' : 'false');
  changedOnlyBtn.textContent = 'Changed Only';
  changedOnlyBtn.addEventListener('click', () => {
    setChangedOnly(!changedOnly);
    if (changedOnly) {
      lastChangedKey = '';
      restartChangedCursor = true;
    }
  });
  targetWrap.insertBefore(changedOnlyBtn, anchor);

  if (counts.activeChangedCount > 0) {
    const nextBtn = document.createElement('button');
    nextBtn.type = 'button';
    nextBtn.className = 'review-comment-btn review-next-changed-btn';
    nextBtn.dataset.nextChangedBtn = '1';
    nextBtn.textContent = 'Next Changed';
    nextBtn.addEventListener('click', jumpToNextChanged);
    targetWrap.insertBefore(nextBtn, anchor);
  }
}

function enhanceDocument(
  root: HTMLElement,
  comparison: ReviewBaseComparison | null | undefined,
  meta?: ReviewDiffDocumentMeta | null,
): void {
  currentDocRoot = root;
  currentComparison = comparison && typeof comparison === 'object' ? comparison : null;
  clearDiffArtifacts(root);
  sourceState = null;

  const activeKind = meta && meta.kind ? meta.kind : '';
  if (activeKind === 'source' || activeKind === 'plantuml') {
    changedOnly = false;
    lastChangedKey = '';
    restartChangedCursor = false;
    applyChangedOnlyState();
    enhanceSourceDocument(root, currentComparison, meta);
    return;
  }

  if (!currentComparison || currentComparison.kind !== 'markdown') {
    changedOnly = false;
    lastChangedKey = '';
    restartChangedCursor = false;
    applyChangedOnlyState();
    if (currentComparison && currentComparison.kind === 'unavailable') {
      root.insertBefore(buildUnavailableNotice(currentComparison), root.firstChild);
    }
    decorateHeader(document.getElementById('review-file-meta-wrap'));
    return;
  }

  const counts = summarizeComparison(currentComparison);
  if (counts.totalDiffCount === 0) {
    changedOnly = false;
    lastChangedKey = '';
    restartChangedCursor = false;
  }

  const sectionMap = currentComparison.sections || {};
  for (const sectionEl of root.querySelectorAll<HTMLElement>('section.review-section')) {
    const key = sectionEl.dataset.sectionKey;
    const secComp = key ? sectionMap[key] : null;
    const status = secComp && secComp.base_status ? secComp.base_status : 'unchanged';
    sectionEl.dataset.baseStatus = status;

    if (status !== 'added' && status !== 'modified') continue;
    sectionEl.dataset.diffMode = 'rendered';

    const bar = sectionEl.querySelector(':scope > .review-section-bar');
    const topActions = bar ? bar.querySelector('[data-section-top-actions]') : null;
    if (bar) {
      bar.insertBefore(buildBaseBadge(status), topActions || bar.firstChild);
    }
    if (topActions) {
      topActions.insertBefore(
        buildSectionDiffToggle(sectionEl, secComp ? secComp.hunks : []),
        topActions.firstChild,
      );
    }
  }

  const removedSections = Array.isArray(currentComparison.removed_sections)
    ? currentComparison.removed_sections
    : [];
  if (removedSections.length > 0) {
    root.appendChild(buildRemovedSectionsDisclosure(removedSections));
  }

  applyChangedOnlyState();
  decorateHeader(document.getElementById('review-file-meta-wrap'));
}

function revealFragmentTarget(root: ParentNode | null, hash: string): void {
  if (!root || !hash) return;
  const lineMatch = hash.match(/^#L(\d+)(?:-L(\d+))?$/);
  if (lineMatch) {
    const pumlView = root.querySelector('[data-puml-view]');
    if (pumlView) {
      if (window.LensReviewUi && typeof window.LensReviewUi.setPlantUmlMode === 'function') {
        window.LensReviewUi.setPlantUmlMode(pumlView, 'source');
      }
      syncPlantUmlTab('source');
    }
    if (sourceState && sourceState.hasSourceToggle && sourceState.sourceMode === 'diff') {
      const start = Number.parseInt(lineMatch[1], 10);
      const upper = sourceState.fullLineCount > 0 ? sourceState.fullLineCount : start;
      const end = lineMatch[2]
        ? Math.min(Number.parseInt(lineMatch[2], 10), upper)
        : Math.min(start, upper);
      if (Number.isFinite(start) && Number.isFinite(end) && start >= 1 && start <= end) {
        for (let line = start; line <= end; line += 1) {
          if (!sourceState.diffLineSet || !sourceState.diffLineSet.has(line)) {
            setSourceViewMode('full');
            break;
          }
        }
      }
    }
    return;
  }
  if (!changedOnly) return;
  let id: string;
  try {
    id = decodeURIComponent(hash.slice(1));
  } catch {
    return;
  }
  if (!id) return;
  const target = document.getElementById(id);
  if (!target || !root.contains(target)) return;
  const sectionEl = target.closest('section.review-section[data-base-status="unchanged"]');
  if (sectionEl) {
    setChangedOnly(false);
  }
}

function resetForNavigation(): void {
  changedOnly = false;
  lastChangedKey = '';
  restartChangedCursor = false;
  preferredSourceMode = null;
  sourceState = null;
  applyChangedOnlyState();
}

function clearComparison(): void {
  currentComparison = null;
  resetForNavigation();
  removeHeaderControls(document.getElementById('review-file-meta-wrap'));
}

function attach(options: ReviewDiffBridge | null): void {
  bridge = options || null;
}

window.LensReviewDiff = {
  attach,
  readEmbeddedComparison,
  enhanceDocument,
  revealFragmentTarget,
  syncPlantUmlTab,
  setChangedOnly,
  clearComparison,
};

export {};
