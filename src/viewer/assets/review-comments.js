// Generated from web/src/review/review-comments.ts by npm run web:build — do not edit directly.
"use strict";
(() => {
  // web/src/review/comments/comment-api.ts
  function readErrorFallback(preservation2, response, fallback) {
    if (!preservation2) return Promise.resolve(fallback);
    return preservation2.readErrorMessage(response, fallback);
  }
  function commentAnchorPath(comment) {
    return comment && comment.anchor ? comment.anchor.path || "" : "";
  }
  function sectionKeyIdFromAnchor(anchor) {
    if (!anchor || anchor.kind !== "section") return "";
    return JSON.stringify([anchor.heading_path || [], Number(anchor.occurrence) || 0]);
  }
  function draftKeyForNewSection(path, keyId) {
    return `new:section:${path}:${keyId}`;
  }
  function draftKeyForNewLines(path, startLine, endLine) {
    return `new:lines:${path}:${startLine}-${endLine}`;
  }
  function draftKeyForNewFile(path) {
    return `new:file:${path}`;
  }
  function draftKeyForEdit(commentId) {
    return `edit:${commentId}`;
  }
  function formatAnchorSummary(anchor) {
    if (!anchor) return "";
    if (anchor.kind === "section") {
      const headings = Array.isArray(anchor.heading_path) ? anchor.heading_path : [];
      if (headings.length === 0) return "Preamble";
      const suffix = anchor.occurrence > 0 ? ` (#${anchor.occurrence + 1})` : "";
      return `§ ${headings.join(" > ")}${suffix}`;
    }
    if (anchor.kind === "lines") {
      const start = anchor.start_line;
      const end = anchor.end_line;
      return start === end ? `Line ${start}` : `Lines ${start}–${end}`;
    }
    return "File comment";
  }
  async function requestCommentMutation(deps, url, options, fallbackMessage, refreshSidebar) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return false;
    let response;
    try {
      response = await fetch(url, {
        cache: "no-store",
        ...options
      });
    } catch {
      activeBridge.showTransientError(fallbackMessage);
      return false;
    }
    if (!response.ok) {
      const message = await readErrorFallback(deps.preservation, response, fallbackMessage);
      activeBridge.showTransientError(message);
      return false;
    }
    if (refreshSidebar) {
      activeBridge.loadSidebar().catch(() => {
        return;
      });
    }
    return true;
  }
  function createDraft(deps, anchor, severity, body) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      "/review/comments",
      {
        method: "POST",
        headers: activeBridge.authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({
          anchor,
          severity,
          body,
          snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10)
        })
      },
      "Could not save comment draft.",
      true
    );
  }
  function updateDraft(deps, commentId, body, severity) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      `/review/comments/${encodeURIComponent(commentId)}`,
      {
        method: "PATCH",
        headers: activeBridge.authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({ body, severity })
      },
      "Could not update comment draft.",
      false
    );
  }
  function deleteDraft(deps, commentId) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      `/review/comments/${encodeURIComponent(commentId)}`,
      {
        method: "DELETE",
        headers: activeBridge.authHeaders()
      },
      "Could not delete comment draft.",
      true
    );
  }
  function publishDraft(deps, commentId) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      `/review/comments/${encodeURIComponent(commentId)}/publish`,
      {
        method: "POST",
        headers: activeBridge.authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({
          snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10)
        })
      },
      "Could not publish comment.",
      true
    );
  }
  function setCommentResolved(deps, commentId, resolved) {
    const activeBridge = deps.getBridge();
    if (!activeBridge) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      `/review/comments/${encodeURIComponent(commentId)}/resolve`,
      {
        method: "POST",
        headers: activeBridge.authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({ resolved: Boolean(resolved) })
      },
      resolved ? "Could not resolve comment." : "Could not reopen comment.",
      true
    );
  }
  function publishAllDraftsRequest(deps) {
    const activeBridge = deps.getBridge();
    if (!activeBridge || activeBridge.getBranchFrozen()) return Promise.resolve(false);
    return requestCommentMutation(
      deps,
      "/review/comments/publish-all",
      {
        method: "POST",
        headers: activeBridge.authHeaders({ "Content-Type": "application/json" }),
        body: JSON.stringify({
          snapshot_id: Number.parseInt(activeBridge.getActiveSnapshotId(), 10)
        })
      },
      "Could not publish all drafts.",
      true
    );
  }

  // web/src/review/comments/comment-cards.ts
  var SEVERITIES = ["Blocker", "Question", "Nit"];
  function buildEditorForm(ctx, draftKey, initialConfig, handlers) {
    const existing = ctx.openDraftEditors.get(draftKey);
    const entry = existing || {
      draftKey,
      severity: initialConfig.severity || "Question",
      body: initialConfig.body || "",
      anchor: initialConfig.anchor || null,
      commentId: initialConfig.commentId || null,
      path: initialConfig.path || ""
    };
    ctx.openDraftEditors.set(draftKey, entry);
    const form = document.createElement("form");
    form.className = "review-comment-form";
    form.dataset.commentForm = draftKey;
    const topRow = document.createElement("div");
    topRow.className = "review-comment-form-top";
    const label = document.createElement("span");
    label.className = "review-comment-form-label";
    label.textContent = entry.commentId ? "Edit Draft Comment" : `New Comment (${formatAnchorSummary(entry.anchor)})`;
    topRow.appendChild(label);
    const select = document.createElement("select");
    select.className = "review-severity-select";
    select.dataset.severitySelect = draftKey;
    select.setAttribute("aria-label", "Comment severity");
    for (const severity of SEVERITIES) {
      const option = document.createElement("option");
      option.value = severity;
      option.textContent = severity;
      if (severity === entry.severity) option.selected = true;
      select.appendChild(option);
    }
    select.addEventListener("change", () => {
      entry.severity = select.value;
    });
    topRow.appendChild(select);
    form.appendChild(topRow);
    const textarea = document.createElement("textarea");
    textarea.className = "review-comment-textarea";
    textarea.dataset.draftKey = draftKey;
    textarea.rows = 3;
    textarea.placeholder = "Write a review comment...";
    textarea.value = entry.body;
    textarea.addEventListener("input", () => {
      entry.body = textarea.value;
    });
    form.appendChild(textarea);
    const actions = document.createElement("div");
    actions.className = "review-comment-form-actions";
    const activeBridge = ctx.getBridge();
    const saveBtn = document.createElement("button");
    saveBtn.type = "submit";
    saveBtn.className = "review-comment-btn review-comment-btn-primary";
    saveBtn.dataset.commentWriteControl = "1";
    saveBtn.textContent = "Save Draft";
    saveBtn.disabled = activeBridge ? activeBridge.getBranchFrozen() : false;
    actions.appendChild(saveBtn);
    const cancelBtn = document.createElement("button");
    cancelBtn.type = "button";
    cancelBtn.className = "review-comment-btn";
    cancelBtn.textContent = "Cancel";
    cancelBtn.addEventListener("click", () => {
      ctx.openDraftEditors.delete(draftKey);
      if (handlers && handlers.onClose) handlers.onClose();
    });
    actions.appendChild(cancelBtn);
    form.appendChild(actions);
    form.addEventListener("submit", async (event) => {
      event.preventDefault();
      const bridge2 = ctx.getBridge();
      if (!bridge2 || bridge2.getBranchFrozen()) return;
      const trimmed = textarea.value.trim();
      if (!trimmed) {
        bridge2.showTransientError("Comment body cannot be empty.");
        return;
      }
      saveBtn.disabled = true;
      const ok = entry.commentId ? await updateDraft(ctx, entry.commentId, trimmed, select.value) : await createDraft(ctx, entry.anchor, select.value, trimmed);
      if (ok) {
        ctx.openDraftEditors.delete(draftKey);
        await ctx.onRefresh();
      } else {
        saveBtn.disabled = bridge2.getBranchFrozen();
      }
    });
    return form;
  }
  function buildCommentMeta(comment) {
    const meta = document.createElement("div");
    meta.className = "review-comment-meta";
    const severityBadge = document.createElement("span");
    severityBadge.className = `review-severity-badge review-severity-${comment.severity.toLowerCase()}`;
    severityBadge.textContent = comment.severity;
    meta.appendChild(severityBadge);
    const stateBadge = document.createElement("span");
    stateBadge.className = `review-comment-state review-comment-state-${comment.state}`;
    stateBadge.textContent = comment.state;
    meta.appendChild(stateBadge);
    if (comment.resolved) {
      const resolvedBadge = document.createElement("span");
      resolvedBadge.className = "review-comment-state review-comment-state-resolved";
      resolvedBadge.textContent = "resolved";
      meta.appendChild(resolvedBadge);
    }
    if (comment.orphaned) {
      const orphanBadge = document.createElement("span");
      orphanBadge.className = "review-comment-orphaned-badge";
      orphanBadge.textContent = "orphaned";
      meta.appendChild(orphanBadge);
    }
    const anchorBadge = document.createElement("span");
    anchorBadge.className = "review-comment-anchor";
    anchorBadge.textContent = formatAnchorSummary(comment.anchor);
    meta.appendChild(anchorBadge);
    if (comment.snapshot_sha) {
      const sha = document.createElement("code");
      sha.className = "review-comment-sha";
      sha.textContent = comment.snapshot_sha.slice(0, 7);
      meta.appendChild(sha);
    }
    return meta;
  }
  function buildDraftActions(ctx, comment, editKey) {
    const actions = document.createElement("div");
    actions.className = "review-comment-actions";
    const activeBridge = ctx.getBridge();
    const frozen = activeBridge ? activeBridge.getBranchFrozen() : false;
    const editBtn = document.createElement("button");
    editBtn.type = "button";
    editBtn.className = "review-comment-btn";
    editBtn.dataset.commentWriteControl = "1";
    editBtn.textContent = "Edit";
    editBtn.disabled = frozen;
    editBtn.addEventListener("click", () => {
      ctx.openDraftEditors.set(editKey, {
        draftKey: editKey,
        commentId: comment.id,
        path: commentAnchorPath(comment),
        anchor: comment.anchor,
        severity: comment.severity,
        body: comment.body
      });
      ctx.onRerender();
    });
    actions.appendChild(editBtn);
    const deleteBtn = document.createElement("button");
    deleteBtn.type = "button";
    deleteBtn.className = "review-comment-btn";
    deleteBtn.dataset.commentWriteControl = "1";
    deleteBtn.textContent = "Delete";
    deleteBtn.disabled = frozen;
    deleteBtn.addEventListener("click", async () => {
      const bridge2 = ctx.getBridge();
      if (!bridge2 || bridge2.getBranchFrozen()) return;
      const ok = await deleteDraft(ctx, comment.id);
      if (ok) {
        ctx.openDraftEditors.delete(editKey);
        await ctx.onRefresh();
      }
    });
    actions.appendChild(deleteBtn);
    const publishBtn = document.createElement("button");
    publishBtn.type = "button";
    publishBtn.className = "review-comment-btn review-comment-btn-primary";
    publishBtn.dataset.commentWriteControl = "1";
    publishBtn.textContent = "Publish for Agent";
    publishBtn.disabled = frozen;
    publishBtn.addEventListener("click", async () => {
      const bridge2 = ctx.getBridge();
      if (!bridge2 || bridge2.getBranchFrozen()) return;
      const ok = await publishDraft(ctx, comment.id);
      if (ok) {
        await ctx.onRefresh();
      }
    });
    actions.appendChild(publishBtn);
    return actions;
  }
  function buildPublishedActions(ctx, comment) {
    const actions = document.createElement("div");
    actions.className = "review-comment-actions";
    const activeBridge = ctx.getBridge();
    const frozen = activeBridge ? activeBridge.getBranchFrozen() : false;
    const isResolved = Boolean(comment.resolved);
    const toggleBtn = document.createElement("button");
    toggleBtn.type = "button";
    toggleBtn.className = "review-comment-btn";
    toggleBtn.dataset.commentWriteControl = "1";
    toggleBtn.dataset.resolveToggle = isResolved ? "reopen" : "resolve";
    toggleBtn.textContent = isResolved ? "Reopen" : "Resolve";
    toggleBtn.disabled = frozen;
    toggleBtn.addEventListener("click", async () => {
      const bridge2 = ctx.getBridge();
      if (!bridge2 || bridge2.getBranchFrozen()) return;
      toggleBtn.disabled = true;
      const ok = await setCommentResolved(ctx, comment.id, !isResolved);
      if (ok) {
        await ctx.onRefresh();
      } else {
        toggleBtn.disabled = bridge2.getBranchFrozen();
      }
    });
    actions.appendChild(toggleBtn);
    return actions;
  }
  function buildCommentCard(ctx, comment) {
    const editKey = draftKeyForEdit(comment.id);
    if (comment.state === "draft" && ctx.openDraftEditors.has(editKey)) {
      const wrap = document.createElement("div");
      wrap.className = "review-comment-card review-comment-editing";
      wrap.dataset.commentId = comment.id;
      wrap.appendChild(
        buildEditorForm(
          ctx,
          editKey,
          {
            commentId: comment.id,
            path: commentAnchorPath(comment),
            anchor: comment.anchor,
            severity: comment.severity,
            body: comment.body
          },
          { onClose: ctx.onRerender }
        )
      );
      return wrap;
    }
    const card = document.createElement("article");
    card.className = "review-comment-card";
    if (comment.orphaned) card.classList.add("is-orphaned");
    if (comment.resolved) card.classList.add("is-resolved");
    card.dataset.commentId = comment.id;
    card.dataset.commentState = comment.state;
    card.dataset.commentResolved = comment.resolved ? "true" : "false";
    card.dataset.commentSeverity = comment.severity;
    card.appendChild(buildCommentMeta(comment));
    if (comment.snippet && comment.orphaned) {
      const snippet = document.createElement("pre");
      snippet.className = "review-comment-snippet";
      snippet.textContent = comment.snippet;
      card.appendChild(snippet);
    }
    const body = document.createElement("p");
    body.className = "review-comment-body";
    body.textContent = comment.body;
    card.appendChild(body);
    if (comment.state === "draft") {
      card.appendChild(buildDraftActions(ctx, comment, editKey));
    } else if (comment.state === "published") {
      card.appendChild(buildPublishedActions(ctx, comment));
    }
    return card;
  }

  // web/src/review/comments/comment-render.ts
  function clearRenderedCommentNodes(root) {
    const selector = ".review-section-comments, .review-file-comments, .review-orphaned-panel, .review-resolved-panel, .review-line-comments-row";
    for (const node of root.querySelectorAll(selector)) {
      node.remove();
    }
  }
  function matchingNewDraftEditors(openDraftEditors2, activePath, kind, predicate) {
    return Array.from(openDraftEditors2.values()).filter(
      (entry) => !entry.commentId && entry.path === activePath && entry.anchor !== null && entry.anchor.kind === kind && (!predicate || predicate(entry))
    );
  }
  function renderFileComments(ctx, root, activePath, activeComments) {
    const openNewFileEditors = matchingNewDraftEditors(ctx.openDraftEditors, activePath, "file");
    const fileComments = activeComments.filter((comment) => comment.anchor.kind === "file");
    if (fileComments.length === 0 && openNewFileEditors.length === 0) return;
    const container = document.createElement("div");
    container.className = "review-file-comments";
    for (const comment of fileComments) {
      container.appendChild(buildCommentCard(ctx, comment));
    }
    for (const entry of openNewFileEditors) {
      container.appendChild(buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender }));
    }
    root.insertBefore(container, root.firstChild);
  }
  function renderSectionComments(ctx, root, activePath, activeComments) {
    for (const sectionEl of root.querySelectorAll("section.review-section")) {
      const rawKey = sectionEl.dataset.sectionKey;
      const matching = activeComments.filter(
        (comment) => comment.anchor.kind === "section" && sectionKeyIdFromAnchor(comment.anchor) === rawKey
      );
      const matchingEditors = matchingNewDraftEditors(
        ctx.openDraftEditors,
        activePath,
        "section",
        (entry) => sectionKeyIdFromAnchor(entry.anchor) === rawKey
      );
      if (matching.length === 0 && matchingEditors.length === 0) continue;
      const container = document.createElement("div");
      container.className = "review-section-comments";
      for (const comment of matching) {
        container.appendChild(buildCommentCard(ctx, comment));
      }
      for (const entry of matchingEditors) {
        container.appendChild(
          buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender })
        );
      }
      const footer = sectionEl.querySelector(".review-section-footer");
      if (footer && footer.nextSibling) {
        sectionEl.insertBefore(container, footer.nextSibling);
      } else {
        sectionEl.appendChild(container);
      }
    }
  }
  function renderLineComments(ctx, root, activePath, activeComments) {
    for (const tbody of root.querySelectorAll(".source-table tbody")) {
      const byEndLine = /* @__PURE__ */ new Map();
      const bucketFor = (lineNo) => {
        let bucket = byEndLine.get(lineNo);
        if (!bucket) {
          bucket = { comments: [], editors: [] };
          byEndLine.set(lineNo, bucket);
        }
        return bucket;
      };
      for (const comment of activeComments) {
        if (comment.anchor.kind !== "lines") continue;
        bucketFor(comment.anchor.end_line).comments.push(comment);
      }
      for (const entry of matchingNewDraftEditors(ctx.openDraftEditors, activePath, "lines")) {
        if (entry.anchor && entry.anchor.kind === "lines") {
          bucketFor(entry.anchor.end_line).editors.push(entry);
        }
      }
      const lineNumbers = Array.from(byEndLine.keys()).sort((a, b) => a - b);
      for (const lineNo of lineNumbers) {
        const row = tbody.querySelector(`tr[data-commentable-line="${lineNo}"]`);
        if (!row || !row.parentNode) continue;
        const bucket = byEndLine.get(lineNo);
        if (!bucket) continue;
        const tr = document.createElement("tr");
        tr.className = "review-line-comments-row";
        const td = document.createElement("td");
        td.colSpan = Math.max(1, row.cells ? row.cells.length : 2);
        for (const comment of bucket.comments) {
          td.appendChild(buildCommentCard(ctx, comment));
        }
        for (const entry of bucket.editors) {
          td.appendChild(buildEditorForm(ctx, entry.draftKey, entry, { onClose: ctx.onRerender }));
        }
        tr.appendChild(td);
        row.parentNode.insertBefore(tr, row.nextSibling);
      }
    }
  }
  function renderOrphanedComments(ctx, root, orphanedComments) {
    if (orphanedComments.length === 0) return;
    const panel = document.createElement("section");
    panel.className = "review-orphaned-panel";
    const heading = document.createElement("h2");
    heading.className = "review-orphaned-title";
    heading.textContent = `Orphaned Comments (${orphanedComments.length})`;
    panel.appendChild(heading);
    for (const comment of orphanedComments) {
      panel.appendChild(buildCommentCard(ctx, comment));
    }
    root.appendChild(panel);
  }
  function renderResolvedComments(ctx, root, activePath, resolvedComments) {
    if (resolvedComments.length === 0) {
      ctx.showResolvedByPath.delete(activePath);
      return;
    }
    const panel = document.createElement("section");
    panel.className = "review-resolved-panel";
    panel.dataset.resolvedPanel = "1";
    const isOpen = ctx.showResolvedByPath.has(activePath);
    const toggleBtn = document.createElement("button");
    toggleBtn.type = "button";
    toggleBtn.className = "review-resolved-toggle";
    toggleBtn.dataset.showResolvedToggle = "1";
    toggleBtn.setAttribute("aria-expanded", isOpen ? "true" : "false");
    toggleBtn.textContent = `Show Resolved (${resolvedComments.length})`;
    const list = document.createElement("div");
    list.className = "review-resolved-list";
    list.dataset.resolvedList = "1";
    list.hidden = !isOpen;
    for (const comment of resolvedComments) {
      list.appendChild(buildCommentCard(ctx, comment));
    }
    toggleBtn.addEventListener("click", () => {
      const nextOpen = !ctx.showResolvedByPath.has(activePath);
      if (nextOpen) {
        ctx.showResolvedByPath.add(activePath);
      } else {
        ctx.showResolvedByPath.delete(activePath);
      }
      toggleBtn.setAttribute("aria-expanded", nextOpen ? "true" : "false");
      list.hidden = !nextOpen;
    });
    panel.appendChild(toggleBtn);
    panel.appendChild(list);
    root.appendChild(panel);
  }
  function renderActiveComments(ctx, allComments2, root) {
    const bridge2 = ctx.getBridge();
    if (!root || !bridge2) return;
    clearRenderedCommentNodes(root);
    const activePath = bridge2.getActivePath();
    if (!activePath) return;
    const pathComments = allComments2.filter((comment) => commentAnchorPath(comment) === activePath);
    const unresolvedComments = pathComments.filter((comment) => !comment.resolved);
    const resolvedComments = pathComments.filter((comment) => Boolean(comment.resolved));
    const activeComments = unresolvedComments.filter((comment) => !comment.orphaned);
    const orphanedComments = unresolvedComments.filter((comment) => Boolean(comment.orphaned));
    renderFileComments(ctx, root, activePath, activeComments);
    renderSectionComments(ctx, root, activePath, activeComments);
    renderLineComments(ctx, root, activePath, activeComments);
    renderOrphanedComments(ctx, root, orphanedComments);
    renderResolvedComments(ctx, root, activePath, resolvedComments);
  }

  // web/src/review/review-comments.ts
  var preservation = window.LensReviewPreservation;
  var exportModal = window.LensReviewExportModal || null;
  var bridge = null;
  var allComments = [];
  var lastClickedLine = null;
  var openDraftEditors = /* @__PURE__ */ new Map();
  var showResolvedByPath = /* @__PURE__ */ new Set();
  function rerenderActiveComments() {
    if (bridge && bridge.docRoot) {
      renderActiveComments(renderCtx, allComments, bridge.docRoot);
    }
  }
  async function publishAllDrafts() {
    if (!bridge || bridge.getBranchFrozen()) return;
    const ok = await publishAllDraftsRequest(renderCtx);
    if (ok) {
      await refreshComments();
    }
  }
  var renderCtx = {
    getBridge: () => bridge,
    preservation,
    openDraftEditors,
    showResolvedByPath,
    onRerender: rerenderActiveComments,
    onRefresh: refreshComments
  };
  function openNewDraftEditor(draftKey, path, anchor) {
    if (!openDraftEditors.has(draftKey)) {
      openDraftEditors.set(draftKey, {
        draftKey,
        path,
        anchor,
        severity: "Question",
        body: "",
        commentId: null
      });
    }
    rerenderActiveComments();
  }
  function openExportModal() {
    if (exportModal) exportModal.open();
  }
  function mountToolbar() {
    const activeBridge = bridge;
    const header = activeBridge ? activeBridge.sidebarHeader : null;
    if (!header || !activeBridge || header.querySelector(".review-global-actions")) return;
    const bar = document.createElement("div");
    bar.className = "review-global-actions";
    const publishAllBtn = document.createElement("button");
    publishAllBtn.type = "button";
    publishAllBtn.className = "review-comment-btn";
    publishAllBtn.dataset.publishAllDrafts = "1";
    publishAllBtn.dataset.commentWriteControl = "1";
    publishAllBtn.textContent = "Publish All Drafts";
    publishAllBtn.disabled = activeBridge.getBranchFrozen();
    publishAllBtn.addEventListener("click", () => {
      publishAllDrafts().catch(() => {
        activeBridge.showTransientError("Could not publish all drafts.");
      });
    });
    bar.appendChild(publishAllBtn);
    const exportBtn = document.createElement("button");
    exportBtn.type = "button";
    exportBtn.className = "review-comment-btn review-comment-btn-primary";
    exportBtn.dataset.openExport = "1";
    exportBtn.textContent = "Export Review for Agent";
    exportBtn.addEventListener("click", openExportModal);
    bar.appendChild(exportBtn);
    header.appendChild(bar);
  }
  function decorateHeader(metaWrap, data) {
    const activeBridge = bridge;
    if (!metaWrap || !data || !activeBridge) return;
    if (metaWrap.querySelector("[data-add-file-comment]")) return;
    if (data.kind !== "source" && data.kind !== "plantuml") return;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "review-comment-btn";
    btn.dataset.addFileComment = "1";
    btn.dataset.commentWriteControl = "1";
    btn.textContent = "Add File Comment";
    btn.disabled = activeBridge.getBranchFrozen();
    btn.addEventListener("click", () => {
      const path = activeBridge.getActivePath();
      if (!path) return;
      openNewDraftEditor(draftKeyForNewFile(path), path, { kind: "file", path });
    });
    metaWrap.appendChild(btn);
  }
  function findCommentForm(sectionEl, draftKey) {
    for (const form of sectionEl.querySelectorAll("form[data-comment-form]")) {
      if (form.dataset.commentForm === draftKey) return form;
    }
    return null;
  }
  function scrollAndFocusDraftEditor(sectionEl, draftKey) {
    if (bridge && typeof bridge.revealStickyHeader === "function") {
      bridge.revealStickyHeader();
    }
    const form = findCommentForm(sectionEl, draftKey);
    if (!form) return;
    const stickyOffset = preservation ? preservation.readStickyOffset(96) : 96;
    const rect = form.getBoundingClientRect();
    if (rect.top < stickyOffset || rect.bottom > window.innerHeight) {
      if (bridge && typeof bridge.beginProgrammaticScroll === "function") {
        bridge.beginProgrammaticScroll(450);
      }
      const targetTop = Math.max(0, window.scrollY + rect.top - stickyOffset);
      window.scrollTo({ top: targetTop, behavior: "auto" });
    }
    const textarea = form.querySelector("textarea");
    if (textarea && typeof textarea.focus === "function") {
      textarea.focus({ preventScroll: true });
    }
  }
  function openSectionDraftEditor(sectionEl, path, rawKey, parsedKey) {
    const draftKey = draftKeyForNewSection(path, rawKey);
    if (!findCommentForm(sectionEl, draftKey)) {
      openNewDraftEditor(draftKey, path, {
        kind: "section",
        path,
        heading_path: parsedKey.heading_path,
        occurrence: parsedKey.occurrence
      });
    }
    scrollAndFocusDraftEditor(sectionEl, draftKey);
  }
  function mountAddCommentButton(slot, position, sectionEl, path, rawKey, parsedKey) {
    if (!slot || slot.querySelector("[data-add-section-comment]")) return;
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "review-comment-btn";
    btn.dataset.addSectionComment = position;
    btn.dataset.commentWriteControl = "1";
    btn.textContent = "Add Comment";
    btn.disabled = bridge ? bridge.getBranchFrozen() : false;
    btn.addEventListener("click", () => {
      openSectionDraftEditor(sectionEl, path, rawKey, parsedKey);
    });
    slot.appendChild(btn);
  }
  function bindSectionButtons(root, path) {
    if (!preservation) return;
    for (const sectionEl of root.querySelectorAll("section.review-section")) {
      const rawKey = sectionEl.dataset.sectionKey;
      const parsedKey = preservation.parseSectionKey(sectionEl);
      if (!rawKey || !parsedKey) continue;
      const topSlot = sectionEl.querySelector("[data-section-top-actions]");
      const footerSlot = sectionEl.querySelector("[data-section-footer-actions]");
      mountAddCommentButton(topSlot, "top", sectionEl, path, rawKey, parsedKey);
      mountAddCommentButton(footerSlot, "bottom", sectionEl, path, rawKey, parsedKey);
    }
  }
  function bindSourceLineButtons(root, path) {
    for (const table of root.querySelectorAll(".source-table")) {
      if (table.dataset.lineCommentsBound) continue;
      table.dataset.lineCommentsBound = "1";
      table.addEventListener("click", (event) => {
        const target = event.target instanceof Element ? event.target : null;
        const link = target ? target.closest("td.line-num a") : null;
        if (!link || !bridge || bridge.getBranchFrozen()) return;
        const row = link.closest("tr[data-commentable-line]");
        if (!row || !row.dataset.commentableLine) return;
        const clicked = Number.parseInt(row.dataset.commentableLine, 10);
        if (!Number.isFinite(clicked) || clicked < 1) return;
        event.preventDefault();
        let start = clicked;
        let end = clicked;
        if (event.shiftKey && lastClickedLine && lastClickedLine.path === path) {
          start = Math.min(lastClickedLine.line, clicked);
          end = Math.max(lastClickedLine.line, clicked);
        }
        lastClickedLine = { path, line: clicked };
        openNewDraftEditor(draftKeyForNewLines(path, start, end), path, {
          kind: "lines",
          path,
          start_line: start,
          end_line: end
        });
      });
    }
  }
  async function refreshComments() {
    if (!bridge) return;
    const response = await fetch("/review/comments", {
      cache: "no-store",
      headers: bridge.authHeaders()
    });
    if (!response.ok) return;
    const data = await response.json();
    if (!Array.isArray(data)) return;
    const comments = data;
    allComments = comments;
    const draftIds = new Set(
      comments.filter((comment) => comment && comment.state === "draft").map((comment) => comment.id)
    );
    for (const [key, entry] of openDraftEditors.entries()) {
      if (key.startsWith("edit:") && (!entry || !entry.commentId || !draftIds.has(entry.commentId))) {
        openDraftEditors.delete(key);
      }
    }
    const docRoot = bridge.docRoot;
    if (!docRoot) return;
    if (!preservation) {
      renderActiveComments(renderCtx, allComments, docRoot);
      return;
    }
    const draftValues = preservation.captureDraftFields(docRoot);
    for (const [key, stored] of draftValues.entries()) {
      const editor = openDraftEditors.get(key);
      if (editor) editor.body = stored.value;
    }
    renderActiveComments(renderCtx, allComments, docRoot);
    preservation.restoreDraftFields(docRoot, draftValues);
  }
  function enhanceDocument(root) {
    if (!root || !bridge) return;
    const path = bridge.getActivePath();
    if (!path) return;
    const kind = bridge.getActiveKind();
    if (kind === "markdown") {
      bindSectionButtons(root, path);
    } else if (kind === "source" || kind === "plantuml") {
      bindSourceLineButtons(root, path);
    }
    renderActiveComments(renderCtx, allComments, root);
  }
  function syncControlStates(frozen) {
    if (!bridge) return;
    const containers = [bridge.sidebarHeader, bridge.headerEl, bridge.docRoot];
    for (const container of containers) {
      if (!container) continue;
      for (const control of container.querySelectorAll("[data-comment-write-control]")) {
        control.disabled = frozen;
      }
    }
  }
  function resetDraftContext() {
    allComments = [];
    lastClickedLine = null;
    openDraftEditors.clear();
    showResolvedByPath.clear();
    if (exportModal && typeof exportModal.reset === "function") exportModal.reset();
  }
  window.LensReviewComments = {
    attach(api) {
      bridge = api;
      if (exportModal) exportModal.attach(api);
      mountToolbar();
    },
    enhanceDocument,
    decorateHeader,
    refreshComments,
    syncControlStates,
    resetDraftContext
  };
})();
