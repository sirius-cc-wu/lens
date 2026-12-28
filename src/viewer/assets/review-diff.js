(function () {
  'use strict';

  const preservation = window.LensReviewPreservation || null;

  let bridge = null;
  let currentComparison = null;
  let currentDocRoot = null;
  let changedOnly = false;
  let lastChangedIndex = -1;
  let preferredSourceMode = null;
  let sourceState = null;

  function readEmbeddedComparison() {
    const el = document.getElementById('review-base-comparison');
    if (!el) return null;
    const raw = (el.textContent || '').trim();
    if (!raw || raw === 'null') return null;
    try {
      const parsed = JSON.parse(raw);
      return parsed && typeof parsed === 'object' ? parsed : null;
    } catch (_error) {
      return null;
    }
  }

  function summarizeComparison(comparison) {
    let addedCount = 0;
    let modifiedCount = 0;
    if (comparison && comparison.kind === 'markdown' && comparison.sections) {
      for (const sec of Object.values(comparison.sections)) {
        if (!sec) continue;
        if (sec.base_status === 'added') addedCount += 1;
        else if (sec.base_status === 'modified') modifiedCount += 1;
      }
    }
    const removedCount =
      comparison && comparison.kind === 'markdown' && Array.isArray(comparison.removed_sections)
        ? comparison.removed_sections.length
        : 0;
    const activeChangedCount = addedCount + modifiedCount;
    return {
      addedCount,
      modifiedCount,
      removedCount,
      activeChangedCount,
      totalDiffCount: activeChangedCount + removedCount,
    };
  }

  function readStickyOffset() {
    if (preservation && typeof preservation.readStickyOffset === 'function') {
      return preservation.readStickyOffset(96);
    }
    const raw = window
      .getComputedStyle(document.documentElement)
      .getPropertyValue('--review-sticky-offset');
    const parsed = Number.parseFloat(raw);
    return Number.isFinite(parsed) && parsed > 0 ? parsed : 96;
  }

  function clearDiffArtifacts(root) {
    if (!root) return;
    for (const node of root.querySelectorAll(
      '.review-base-diff-unavailable, .review-removed-sections, .review-base-badge, [data-section-diff-toggle], .review-section-diff-view',
    )) {
      node.remove();
    }
    for (const body of root.querySelectorAll('.review-section-body')) {
      body.hidden = false;
    }
    for (const sectionEl of root.querySelectorAll('section.review-section')) {
      delete sectionEl.dataset.baseStatus;
      delete sectionEl.dataset.diffMode;
    }
  }

  function buildUnavailableNotice(comparison) {
    const notice = document.createElement('div');
    notice.className = 'review-notice review-base-diff-unavailable';
    notice.setAttribute('role', 'status');
    notice.dataset.baseDiffUnavailable = '1';
    if (comparison.reason) notice.dataset.unavailableReason = comparison.reason;

    const title = document.createElement('strong');
    title.className = 'review-base-diff-unavailable-title';
    title.textContent = 'Base diff unavailable';
    notice.appendChild(title);

    if (comparison.message && comparison.message !== 'Base diff unavailable') {
      const detail = document.createElement('p');
      detail.textContent = comparison.message;
      notice.appendChild(detail);
    }
    return notice;
  }

  function buildBaseBadge(status) {
    const badge = document.createElement('span');
    badge.className = `review-base-badge review-base-badge-${status}`;
    badge.dataset.baseBadge = status;
    badge.textContent = status === 'added' ? 'Added vs base' : 'Changed vs base';
    return badge;
  }

  function linePrefixForKind(kind) {
    if (kind === 'added') return '+';
    if (kind === 'removed') return '-';
    return ' ';
  }

  function appendUnifiedHunkRows(tbody, hunks, options) {
    const commentable = Boolean(options && options.commentable);
    const diffLineSet = commentable ? new Set() : null;
    for (const hunk of Array.isArray(hunks) ? hunks : []) {
      const headerRow = document.createElement('tr');
      headerRow.className = 'review-diff-hunk-row';
      const headerCell = document.createElement('td');
      headerCell.colSpan = 3;
      headerCell.className = 'review-diff-hunk-header';
      headerCell.textContent = `@@ -${hunk.old_start},${hunk.old_count} +${hunk.new_start},${hunk.new_count} @@`;
      headerRow.appendChild(headerCell);
      tbody.appendChild(headerRow);

      const lines = Array.isArray(hunk.lines) ? hunk.lines : [];
      for (const line of lines) {
        const kind = line.kind || 'context';
        const tr = document.createElement('tr');
        tr.className = `review-diff-line review-diff-line-${kind}`;

        const oldNum = document.createElement('td');
        oldNum.className = 'review-diff-old-num';
        oldNum.textContent =
          line.old_line !== null && line.old_line !== undefined ? String(line.old_line) : '';

        const newNum = document.createElement('td');
        newNum.className = 'review-diff-new-num';
        const hasNewLine = line.new_line !== null && line.new_line !== undefined;
        if (commentable && kind !== 'removed' && hasNewLine) {
          const lineStr = String(line.new_line);
          const parsedLine = Number.parseInt(lineStr, 10);
          tr.id = `L${lineStr}`;
          tr.dataset.commentableLine = lineStr;
          if (Number.isFinite(parsedLine) && parsedLine >= 1) {
            diffLineSet.add(parsedLine);
          }
          newNum.className = 'review-diff-new-num line-num';
          const anchor = document.createElement('a');
          anchor.href = `#L${lineStr}`;
          anchor.textContent = lineStr;
          newNum.appendChild(anchor);
        } else if (!commentable) {
          newNum.textContent = hasNewLine ? String(line.new_line) : '';
        }

        const code = document.createElement('td');
        code.className = 'review-diff-code';
        code.textContent = `${linePrefixForKind(kind)}${line.text || ''}`;

        tr.appendChild(oldNum);
        tr.appendChild(newNum);
        tr.appendChild(code);
        tbody.appendChild(tr);
      }
    }
    return diffLineSet;
  }

  function buildUnifiedDiffTable(hunks) {
    const wrap = document.createElement('div');
    wrap.className = 'review-diff-container';
    const table = document.createElement('table');
    table.className = 'review-diff-table';
    const tbody = document.createElement('tbody');

    if (!Array.isArray(hunks) || hunks.length === 0) {
      const emptyRow = document.createElement('tr');
      const emptyCell = document.createElement('td');
      emptyCell.colSpan = 3;
      emptyCell.className = 'review-diff-empty';
      emptyCell.textContent = 'No textual diff hunks.';
      emptyRow.appendChild(emptyCell);
      tbody.appendChild(emptyRow);
    } else {
      appendUnifiedHunkRows(tbody, hunks, { commentable: false });
    }

    table.appendChild(tbody);
    wrap.appendChild(table);
    return wrap;
  }

  function toggleSectionDiff(sectionEl, button, hunks) {
    const bodyEl = sectionEl.querySelector(':scope > .review-section-body');
    if (!bodyEl) return;
    const enteringDiff = sectionEl.dataset.diffMode !== 'diff';
    let diffView = sectionEl.querySelector(':scope > .review-section-diff-view');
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

  function buildSectionDiffToggle(sectionEl, hunks) {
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

  function buildRemovedSectionsDisclosure(removedSections) {
    const details = document.createElement('details');
    details.className = 'review-removed-sections';
    details.dataset.removedSections = '1';
    details.dataset.detailsKey = 'review-removed-sections';

    const summary = document.createElement('summary');
    summary.className = 'review-removed-sections-summary';
    summary.textContent = `Removed sections from base (${removedSections.length})`;
    details.appendChild(summary);

    const list = document.createElement('div');
    list.className = 'review-removed-sections-list';
    for (const removed of removedSections) {
      const item = document.createElement('article');
      item.className = 'review-removed-section-item';

      const heading = document.createElement('h3');
      heading.className = 'review-removed-section-title';
      const pathParts = Array.isArray(removed.heading_path) ? removed.heading_path : [];
      const baseTitle =
        pathParts.length > 0 ? pathParts.join(' > ') : removed.title || 'Preamble';
      heading.textContent =
        removed.occurrence > 0 ? `${baseTitle} (#${removed.occurrence + 1})` : baseTitle;
      item.appendChild(heading);

      const pre = document.createElement('pre');
      pre.className = 'review-removed-section-markdown';
      pre.textContent = removed.markdown || '';
      item.appendChild(pre);

      list.appendChild(item);
    }
    details.appendChild(list);
    return details;
  }

  function applyChangedOnlyState() {
    if (currentDocRoot) {
      currentDocRoot.classList.toggle('is-changed-only', changedOnly);
    }
    for (const btn of document.querySelectorAll('[data-changed-only-toggle]')) {
      btn.setAttribute('aria-pressed', changedOnly ? 'true' : 'false');
    }
  }

  function setChangedOnly(nextValue) {
    changedOnly = Boolean(nextValue);
    applyChangedOnlyState();
    if (bridge && typeof bridge.onFilterChanged === 'function') bridge.onFilterChanged();
  }

  function jumpToNextChanged() {
    if (!currentDocRoot) return;
    const isUnreviewedOnly = currentDocRoot.classList.contains('is-unreviewed-only');
    const targets = Array.from(
      currentDocRoot.querySelectorAll(
        'section.review-section[data-base-status="added"], section.review-section[data-base-status="modified"]',
      ),
    ).filter((sec) => !(isUnreviewedOnly && sec.dataset.sectionState === 'reviewed'));
    if (targets.length === 0) return;

    lastChangedIndex = (lastChangedIndex + 1) % targets.length;
    const target = targets[lastChangedIndex];
    if (bridge && typeof bridge.beginProgrammaticScroll === 'function') {
      bridge.beginProgrammaticScroll(500);
    }
    const stickyOffset = readStickyOffset();
    const targetTop = Math.max(0, window.scrollY + target.getBoundingClientRect().top - stickyOffset);
    window.scrollTo({ top: targetTop, behavior: 'auto' });
    if (!target.hasAttribute('tabindex')) {
      target.setAttribute('tabindex', '-1');
    }
    if (typeof target.focus === 'function') {
      target.focus({ preventScroll: true });
    }
  }

  function removeHeaderControls(metaWrap) {
    if (!metaWrap) return;
    for (const node of metaWrap.querySelectorAll(
      '[data-changed-only-toggle], [data-next-changed-btn], [data-source-view-controls]',
    )) {
      node.remove();
    }
  }

  function tagFullSourceRows(fullTable, changedLineSet) {
    let maxLine = 0;
    for (const row of fullTable.querySelectorAll('tbody tr.source-line[id^="L"]')) {
      const lineStr = row.id.slice(1);
      const parsed = Number.parseInt(lineStr, 10);
      if (!Number.isFinite(parsed) || parsed < 1) continue;
      row.dataset.commentableLine = lineStr;
      if (changedLineSet && changedLineSet.has(parsed)) {
        row.dataset.lineChanged = '1';
        row.classList.add('source-line-changed');
      }
      if (parsed > maxLine) maxLine = parsed;
    }
    return maxLine;
  }

  function buildSourceDiffTable(hunks) {
    const table = document.createElement('table');
    table.className = 'source-table review-diff-table review-source-diff-table';
    table.dataset.sourceViewMode = 'diff';
    const tbody = document.createElement('tbody');
    const diffLineSet = appendUnifiedHunkRows(tbody, hunks, { commentable: true });
    table.appendChild(tbody);
    return { table, diffLineSet };
  }

  function clearTargetedRows(table) {
    if (!table) return;
    for (const row of table.querySelectorAll('tr.source-line-targeted')) {
      row.classList.remove('source-line-targeted');
    }
  }

  function updateSourceTogglePressed() {
    if (!sourceState || !sourceState.toggleEl) return;
    for (const btn of sourceState.toggleEl.querySelectorAll('[data-source-view-toggle]')) {
      btn.setAttribute(
        'aria-pressed',
        btn.dataset.sourceViewToggle === sourceState.sourceMode ? 'true' : 'false',
      );
    }
  }

  function setSourceViewMode(mode) {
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
    sourceState.sourceContent.replaceChildren(targetTable);
    updateSourceTogglePressed();
    if (bridge && typeof bridge.onSourceModeChanged === 'function') {
      bridge.onSourceModeChanged();
    }
    if (preservation && drafts && typeof preservation.restoreDraftFields === 'function') {
      preservation.restoreDraftFields(sourceState.sourceContent, drafts);
    }
  }

  function buildSourceViewToggle(initialMode) {
    const group = document.createElement('div');
    group.className = 'review-source-view-toggle';
    group.setAttribute('role', 'group');
    group.setAttribute('aria-label', 'Source view mode');
    group.dataset.sourceViewControls = '1';

    for (const [mode, label] of [
      ['diff', 'Diff'],
      ['full', 'Full File'],
    ]) {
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

  function isPlantUmlSourceActive(root) {
    const pumlView = root ? root.querySelector('[data-puml-view]') : null;
    if (!pumlView) return true;
    const sourcePanel = pumlView.querySelector('[data-puml-panel="source"]');
    return !sourcePanel || !sourcePanel.hidden;
  }

  function syncPlantUmlTab(mode) {
    if (!sourceState || sourceState.activeKind !== 'plantuml' || !sourceState.toggleEl) return;
    sourceState.toggleEl.hidden = mode !== 'source';
  }

  function enhanceSourceDocument(root, comparison, meta) {
    const metaWrap = document.getElementById('review-file-meta-wrap');
    removeHeaderControls(metaWrap);
    sourceState = null;

    if (comparison && comparison.kind === 'unavailable') {
      root.insertBefore(buildUnavailableNotice(comparison), root.firstChild);
    }

    const sourceContent = root.querySelector('.source-content');
    const fullTable = sourceContent ? sourceContent.querySelector('table.source-table') : null;
    if (!sourceContent || !fullTable) return;

    fullTable.dataset.sourceViewMode = 'full';
    const isSourceComparison = Boolean(comparison && comparison.kind === 'source');
    const changedLineSet =
      isSourceComparison && Array.isArray(comparison.changed_new_lines)
        ? new Set(
            comparison.changed_new_lines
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

    if (!isSourceComparison || !comparison.has_changes) return;

    const { table: diffTable, diffLineSet } = buildSourceDiffTable(comparison.hunks);
    const initialMode = preferredSourceMode || (activeStatus === 'added' ? 'full' : 'diff');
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

  function decorateHeader(metaWrap) {
    const targetWrap = metaWrap || document.getElementById('review-file-meta-wrap');
    if (!targetWrap) return;
    removeHeaderControls(targetWrap);

    if (!currentComparison || currentComparison.kind !== 'markdown') {
      return;
    }
    const counts = summarizeComparison(currentComparison);
    if (counts.totalDiffCount === 0) return;

    const anchor = targetWrap.querySelector('[data-unreviewed-only-toggle], [data-mark-file-reviewed]') || null;

    const changedOnlyBtn = document.createElement('button');
    changedOnlyBtn.type = 'button';
    changedOnlyBtn.className = 'review-comment-btn review-changed-only-btn';
    changedOnlyBtn.dataset.changedOnlyToggle = '1';
    changedOnlyBtn.setAttribute('aria-pressed', changedOnly ? 'true' : 'false');
    changedOnlyBtn.textContent = 'Changed Only';
    changedOnlyBtn.addEventListener('click', () => {
      setChangedOnly(!changedOnly);
      if (changedOnly) lastChangedIndex = -1;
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

  function enhanceDocument(root, comparison, meta) {
    currentDocRoot = root;
    currentComparison = comparison && typeof comparison === 'object' ? comparison : null;
    clearDiffArtifacts(root);
    sourceState = null;

    const activeKind = meta && meta.kind ? meta.kind : '';
    if (activeKind === 'source' || activeKind === 'plantuml') {
      changedOnly = false;
      lastChangedIndex = -1;
      applyChangedOnlyState();
      enhanceSourceDocument(root, currentComparison, meta);
      return;
    }

    if (!currentComparison || currentComparison.kind !== 'markdown') {
      changedOnly = false;
      lastChangedIndex = -1;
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
      lastChangedIndex = -1;
    }

    const sectionMap = currentComparison.sections || {};
    for (const sectionEl of root.querySelectorAll('section.review-section')) {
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

  function revealFragmentTarget(root, hash) {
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
    let id;
    try {
      id = decodeURIComponent(hash.slice(1));
    } catch (_error) {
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

  function resetForNavigation() {
    changedOnly = false;
    lastChangedIndex = -1;
    preferredSourceMode = null;
    sourceState = null;
    applyChangedOnlyState();
  }

  function clearComparison() {
    currentComparison = null;
    resetForNavigation();
    removeHeaderControls(document.getElementById('review-file-meta-wrap'));
  }

  function attach(options) {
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
})();
