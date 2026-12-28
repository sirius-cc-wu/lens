export type ReviewFileKind = 'markdown' | 'source' | 'plantuml' | 'deleted' | (string & {});

export type ReviewSectionStatus = 'reviewed' | 'updated' | 'unreviewed' | (string & {});

export type ReviewBaseStatus = 'added' | 'modified' | 'unchanged' | (string & {});

export type ReviewCommentSeverity = 'Blocker' | 'Question' | 'Nit' | (string & {});

export type ReviewCommentState = 'draft' | 'published' | (string & {});

export type ReviewExportFormat = 'markdown' | 'json';

export type ReviewDiffLineKind = 'added' | 'removed' | 'context' | (string & {});

export type ReviewSourceViewMode = 'diff' | 'full';

export interface SectionKey {
  heading_path: string[];
  occurrence: number;
}

export interface ErrorPayload {
  message?: string;
}

export interface DraftFieldSnapshot {
  value: string;
  focused: boolean;
  selectionStart: number | null;
  selectionEnd: number | null;
}

export interface OpenDetailsSnapshot {
  key: string;
  sectionKey: string;
  summaryText: string;
  index: number;
}

export interface LineAnchorSnapshot {
  kind: 'line';
  hash: string;
}

export interface SectionAnchorSnapshot {
  kind: 'section';
  heading_path: string[];
  occurrence: number;
  offsetTop: number;
}

export type PreservedAnchor = LineAnchorSnapshot | SectionAnchorSnapshot;

export interface PreservedViewState {
  scrollX: number;
  scrollY: number;
  openDetails: OpenDetailsSnapshot[];
  draftValues: Map<string, DraftFieldSnapshot>;
  anchor: PreservedAnchor | null;
}

export interface WorktreeUpdatedEventPayload {
  snapshot_id: number | string;
  head_sha?: string;
  short_head: string;
  head_changed?: boolean;
  changed_file_count: number;
  updated_section_count: number;
}

export interface BranchChangedEventPayload {
  old_branch?: string;
  new_branch?: string;
}

export type ReviewSseEventArgs =
  | [type: 'worktree_updated', data: WorktreeUpdatedEventPayload]
  | [type: 'branch_changed', data: BranchChangedEventPayload]
  | [type: 'state_synced', data: null]
  | [type: 'resync', data: null];

export interface ReviewSseConnectOptions {
  token?: string;
  onEvent?: (...args: ReviewSseEventArgs) => void;
  onReconnect?: () => void;
}

export interface ReviewSectionCounts {
  total: number;
  reviewed: number;
  updated: number;
}

export interface ReviewSidebarEntry {
  path: string;
  status: string;
  old_path?: string | null;
  section_counts?: ReviewSectionCounts | null;
  orphaned_count?: number | null;
}

export interface ReviewFilesResponse {
  snapshot_id: number | string;
  head_sha: string;
  short_head: string;
  branch: string;
  base: string;
  branch_frozen?: boolean;
  pending_branch?: string;
  specs_and_docs?: ReviewSidebarEntry[];
  code_and_tests?: ReviewSidebarEntry[];
}

export interface ReviewSectionStatusInput {
  status: ReviewSectionStatus;
}

export interface ReviewSectionStatusEntry {
  key_id: string;
  status: ReviewSectionStatus;
}

export interface ReviewSectionsResponse {
  sections: ReviewSectionStatusEntry[];
}

export interface ReviewDiffLine {
  kind?: ReviewDiffLineKind;
  old_line?: number | null;
  new_line?: number | null;
  text?: string;
}

export interface ReviewDiffHunk {
  old_start: number;
  old_count: number;
  new_start: number;
  new_count: number;
  lines?: ReviewDiffLine[];
}

export interface ReviewSectionComparison {
  base_status?: ReviewBaseStatus;
  hunks?: ReviewDiffHunk[];
}

export interface ReviewRemovedSection {
  heading_path?: string[];
  title?: string;
  occurrence: number;
  markdown?: string;
}

export interface ReviewMarkdownComparison {
  kind: 'markdown';
  sections?: Record<string, ReviewSectionComparison | null | undefined>;
  removed_sections?: ReviewRemovedSection[];
}

export interface ReviewSourceComparison {
  kind: 'source';
  has_changes?: boolean;
  changed_new_lines?: ReadonlyArray<number | string>;
  hunks?: ReviewDiffHunk[];
}

export interface ReviewUnavailableComparison {
  kind: 'unavailable';
  reason?: string;
  message?: string;
}

export type ReviewBaseComparison =
  | ReviewMarkdownComparison
  | ReviewSourceComparison
  | ReviewUnavailableComparison;

export interface ReviewViewResponse {
  snapshot_id: number | string;
  head_sha?: string;
  path: string;
  kind: ReviewFileKind;
  status?: string | null;
  old_path?: string | null;
  line_count?: number | null;
  byte_size?: number | null;
  html: string;
  sections?: ReviewSectionStatusEntry[];
  base_comparison?: ReviewBaseComparison | null;
}

export interface ReviewSectionCommentAnchor {
  kind: 'section';
  path: string;
  heading_path: string[];
  occurrence: number;
}

export interface ReviewLinesCommentAnchor {
  kind: 'lines';
  path: string;
  start_line: number;
  end_line: number;
}

export interface ReviewFileCommentAnchor {
  kind: 'file';
  path: string;
}

export type ReviewCommentAnchor =
  | ReviewSectionCommentAnchor
  | ReviewLinesCommentAnchor
  | ReviewFileCommentAnchor;

export interface ReviewComment {
  id: string;
  anchor: ReviewCommentAnchor;
  severity: ReviewCommentSeverity;
  state: ReviewCommentState;
  body: string;
  resolved?: boolean;
  orphaned?: boolean;
  snippet?: string | null;
  snapshot_sha?: string | null;
}

export interface ReviewDraftEditorEntry {
  draftKey: string;
  path: string;
  anchor: ReviewCommentAnchor | null;
  severity: string;
  body: string;
  commentId: string | null;
}

export interface ReviewDraftEditorInitialConfig {
  path?: string;
  anchor?: ReviewCommentAnchor | null;
  severity?: string;
  body?: string;
  commentId?: string | null;
}

export interface ReviewHeaderMeta {
  path: string;
  kind: ReviewFileKind;
}

export interface ReviewFileHeaderData {
  path: string;
  status?: string | null;
  old_path?: string | null;
  line_count?: number | null;
  byte_size?: number | null;
  kind: ReviewFileKind;
}

export interface ReviewButtonState {
  label: string;
  ariaPressed: 'true' | 'false';
  disabled: boolean;
}

export interface ReviewFileButtonState extends ReviewButtonState {
  allReviewed: boolean;
}

export interface ReviewDecorateSectionsOptions {
  frozen?: boolean;
  parseSectionKey: (sectionEl: HTMLElement) => SectionKey | null;
  onToggle: (sectionEl: HTMLElement, key: SectionKey) => void;
}

export interface ReviewBranchBannerOptions {
  activeBranch: string;
  pendingBranch: string;
  branchError?: string;
  onSwitch: () => void;
}

export interface ReviewUnreviewedControls {
  toggleBtn: HTMLButtonElement;
  nextBtn: HTMLButtonElement;
}

export interface ReviewUnreviewedControllerOptions {
  docRoot?: HTMLElement | null;
  hasActiveMarkdown?: () => boolean;
  readStickyOffset?: () => number;
  beginProgrammaticScroll?: ((durationMs?: number) => void) | null;
  syncStickyOffset?: (() => void) | null;
  clearChangedOnly?: (() => void) | null;
}

export interface ReviewUnreviewedController {
  syncControls(): void;
  setUnreviewedOnly(nextValue: boolean): void;
  showAllSections(): void;
  jumpToNextUnreviewed(): void;
  revealFragmentIfReviewedHidden(root: ParentNode | null, hash: string): void;
  reset(): void;
}

export interface ReviewExportModalBridge {
  token: string;
  authHeaders(extra?: Record<string, string>): Record<string, string>;
  showTransientError(message: string): void;
}

export interface ReviewCommentsBridge extends ReviewExportModalBridge {
  docRoot: HTMLElement | null;
  sidebarHeader: HTMLElement | null;
  headerEl: HTMLElement | null;
  getActivePath(): string;
  getActiveKind(): string;
  getActiveSnapshotId(): string;
  getBranchFrozen(): boolean;
  loadSidebar(): Promise<ReviewFilesResponse | null>;
  beginProgrammaticScroll?(durationMs?: number): void;
  revealStickyHeader?(): void;
}

export interface ReviewDiffBridge {
  beginProgrammaticScroll?(durationMs?: number): void;
  onSourceModeChanged?(): void;
  onFilterChanged?(): void;
}

export interface ReviewDiffDocumentMeta {
  kind?: string;
  status?: string;
}

export interface ReviewPendingUpdate {
  snapshot_id: number | string;
  head_sha?: string;
  short_head: string;
  head_changed: boolean;
  changed_file_count: number;
  updated_section_count: number;
}

export interface LensReviewPreservationApi {
  parseSectionKey(sectionEl: HTMLElement | null | undefined): SectionKey | null;
  readErrorMessage(response: Response, fallback: string): Promise<string>;
  readStickyOffset(fallback: number): number;
  captureDraftFields(root: ParentNode | null | undefined): Map<string, DraftFieldSnapshot>;
  restoreDraftFields(
    root: ParentNode | null | undefined,
    draftValues: Map<string, DraftFieldSnapshot> | null | undefined,
  ): void;
  captureState(docRoot: ParentNode | null | undefined): PreservedViewState;
  restoreState(
    docRoot: ParentNode | null | undefined,
    saved: PreservedViewState | null | undefined,
    highlightSourceTarget?: ((docRoot: ParentNode, hash: string) => boolean) | null,
  ): void;
}

export interface LensReviewSseApi {
  connect(options?: ReviewSseConnectOptions): void;
}

export interface LensReviewExportModalApi {
  attach(api: ReviewExportModalBridge): void;
  open(): void;
  reset(): void;
}

export interface LensReviewCommentsApi {
  attach(api: ReviewCommentsBridge): void;
  enhanceDocument(root: ParentNode | null): void;
  decorateHeader(metaWrap: HTMLElement | null, data: ReviewHeaderMeta | null): void;
  refreshComments(): Promise<void>;
  syncControlStates(frozen: boolean): void;
  resetDraftContext(): void;
}

export interface LensReviewUiApi {
  encodeReviewPath(relativePath: string): string;
  computeFileButtonState(
    sections: ReadonlyArray<ReviewSectionStatusInput> | null | undefined,
    frozen?: boolean,
  ): ReviewFileButtonState;
  sectionStatusesFromDom(root: ParentNode | null | undefined): ReviewSectionStatusInput[];
  applyButtonState(button: HTMLButtonElement, state: ReviewButtonState): void;
  setPlantUmlMode(view: Element, mode: string): void;
  bindPlantUmlToggles(root: ParentNode, onModeChange?: (mode: string) => void): void;
  highlightSourceTarget(root: ParentNode, hash: string): boolean;
  scrollToFragment(root: ParentNode, hash: string, resetOnMissing?: boolean): void;
  buildEmptyHeaderNodes(): HTMLElement[];
  buildEmptyDocument(base: string): HTMLDivElement;
  buildFileHeaderNodes(data: ReviewFileHeaderData): HTMLElement[];
  setActiveSidebarPath(sidebarList: ParentNode | null, activePath: string): void;
  renderSidebarList(
    sidebarList: HTMLElement | null,
    data: ReviewFilesResponse,
    activePath: string,
    snapshotId: string,
    token: string,
  ): void;
  syncReviewedButtons(
    docRoot: ParentNode | null,
    sectionsOverride?: ReadonlyArray<ReviewSectionStatusInput> | null,
    frozen?: boolean,
  ): void;
  decorateSections(root: ParentNode, options: ReviewDecorateSectionsOptions): void;
  applySectionStatuses(
    root: ParentNode | null,
    sections: ReadonlyArray<ReviewSectionStatusEntry> | null | undefined,
    frozen?: boolean,
  ): boolean;
  resolveReviewLinkClick(event: MouseEvent, token: string): URL | null;
  buildErrorBanner(message: string, onDismiss: (banner: HTMLDivElement) => void): HTMLDivElement;
  buildBranchBanner(options: ReviewBranchBannerOptions): HTMLDivElement;
  buildUpdateBanner(pendingUpdate: ReviewPendingUpdate, onApply: () => void): HTMLDivElement;
  findNextSectionTarget(
    root: ParentNode | null,
    predicate: (sectionEl: HTMLElement) => boolean,
    lastKey: string,
    stickyOffset: number,
    preferFirst?: boolean,
  ): HTMLElement | null;
  scrollToSectionTarget(
    target: HTMLElement | null,
    stickyOffset: number,
    beginProgrammaticScroll?: ((durationMs?: number) => void) | null,
  ): void;
  buildUnreviewedControls(
    onToggle?: () => void,
    onNext?: () => void,
  ): ReviewUnreviewedControls;
  buildUnreviewedEmptyNotice(message: string, onShowAll?: () => void): HTMLDivElement;
  createUnreviewedController(
    options?: ReviewUnreviewedControllerOptions,
  ): ReviewUnreviewedController;
}

export interface LensReviewDiffApi {
  attach(options: ReviewDiffBridge | null): void;
  readEmbeddedComparison(): ReviewBaseComparison | null;
  enhanceDocument(
    root: HTMLElement,
    comparison: ReviewBaseComparison | null | undefined,
    meta?: ReviewDiffDocumentMeta | null,
  ): void;
  revealFragmentTarget(root: ParentNode | null, hash: string): void;
  syncPlantUmlTab(mode: string): void;
  setChangedOnly(nextValue: boolean): void;
  clearComparison(): void;
}

export interface LensReviewLightboxApi {
  attach(docRoot: HTMLElement | null): void;
  enhanceDocument(root?: ParentNode | null): void;
  close(): void;
}
