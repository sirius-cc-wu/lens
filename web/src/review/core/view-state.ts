import type { ReviewFilesResponse, ReviewPendingUpdate } from '../types';

export type ReviewScope =
  | { kind: 'section'; heading_path: string[]; occurrence: number }
  | { kind: 'file' };

export interface ReviewViewState {
  readonly snapshotId: string;
  readonly headSha: string;
  readonly base: string;
  readonly branch: string;
  readonly branchFrozen: boolean;
  readonly pendingBranch: string;
  readonly activePath: string;
  readonly activeKind: string;
  readonly activeStatus: string;
  readonly pendingUpdate: ReviewPendingUpdate | null;
  commitSnapshot(snapshotId: number | string, headSha?: string): void;
  acceptSnapshot(snapshotId: number | string, headSha?: string): void;
  setPendingUpdate(next: ReviewPendingUpdate | null): void;
  setHeadSha(headSha?: string): void;
  setContext(branch: string, base: string): void;
  setBranch(branch: string): void;
  setBase(base: string): void;
  setBranchFrozen(frozen: boolean, nextPendingBranch?: string): void;
  setActiveKind(kind?: string): void;
  setActiveStatus(status?: string): void;
  setActiveFile(path?: string, kind?: string, status?: string): void;
  clearActiveFile(): void;
  isActiveMarkdown(path: string, snapshotId: number | string): boolean;
  hasActiveMarkdown(): boolean;
}

export function buildPendingUpdate(
  data: ReviewFilesResponse,
  previous: ReviewPendingUpdate | null,
  currentHeadSha: string,
): ReviewPendingUpdate {
  const existingSame = Boolean(
    previous && String(previous.snapshot_id) === String(data.snapshot_id),
  );
  return {
    snapshot_id: data.snapshot_id,
    head_sha: data.head_sha,
    short_head: data.short_head,
    head_changed: Boolean(data.head_sha && data.head_sha !== currentHeadSha),
    changed_file_count:
      (data.specs_and_docs ? data.specs_and_docs.length : 0) +
      (data.code_and_tests ? data.code_and_tests.length : 0),
    updated_section_count: existingSame && previous ? previous.updated_section_count : 0,
  };
}

export function createViewState(shell: HTMLElement): ReviewViewState {
  const state: {
    snapshotId: string;
    headSha: string;
    base: string;
    branch: string;
    branchFrozen: boolean;
    pendingBranch: string;
    activePath: string;
    activeKind: string;
    activeStatus: string;
    pendingUpdate: ReviewPendingUpdate | null;
  } = {
    snapshotId: shell.dataset.snapshotId || '1',
    headSha: shell.dataset.headSha || '',
    base: shell.dataset.base || '',
    branch: shell.dataset.branch || '',
    branchFrozen: shell.dataset.branchFrozen === 'true',
    pendingBranch: shell.dataset.pendingBranch || '',
    activePath: shell.dataset.activePath || '',
    activeKind: shell.dataset.activeKind || '',
    activeStatus: shell.dataset.activeStatus || '',
    pendingUpdate: null,
  };

  function writeDataset(key: string, value: string): void {
    if (value) {
      shell.dataset[key] = value;
    } else {
      delete shell.dataset[key];
    }
  }

  function commitSnapshot(snapshotId: number | string, headSha?: string): void {
    state.snapshotId = String(snapshotId);
    state.headSha = headSha || state.headSha;
    shell.dataset.snapshotId = state.snapshotId;
    shell.dataset.headSha = state.headSha;
  }

  return {
    get snapshotId(): string { return state.snapshotId; },
    get headSha(): string { return state.headSha; },
    get base(): string { return state.base; },
    get branch(): string { return state.branch; },
    get branchFrozen(): boolean { return state.branchFrozen; },
    get pendingBranch(): string { return state.pendingBranch; },
    get activePath(): string { return state.activePath; },
    get activeKind(): string { return state.activeKind; },
    get activeStatus(): string { return state.activeStatus; },
    get pendingUpdate(): ReviewPendingUpdate | null { return state.pendingUpdate; },
    commitSnapshot,
    acceptSnapshot(snapshotId: number | string, headSha?: string): void {
      commitSnapshot(snapshotId, headSha);
      state.pendingUpdate = null;
    },
    setPendingUpdate(next: ReviewPendingUpdate | null): void {
      state.pendingUpdate = next;
    },
    setHeadSha(headSha?: string): void {
      state.headSha = headSha || state.headSha;
      shell.dataset.headSha = state.headSha;
    },
    setContext(branch: string, base: string): void {
      state.branch = branch;
      state.base = base;
      shell.dataset.branch = branch;
      shell.dataset.base = base;
    },
    setBranch(branch: string): void {
      state.branch = branch;
      shell.dataset.branch = branch;
    },
    setBase(base: string): void {
      state.base = base;
      shell.dataset.base = base;
    },
    setBranchFrozen(frozen: boolean, nextPendingBranch?: string): void {
      state.branchFrozen = Boolean(frozen);
      state.pendingBranch = state.branchFrozen ? nextPendingBranch || '' : '';
      shell.dataset.branchFrozen = state.branchFrozen ? 'true' : 'false';
      writeDataset('pendingBranch', state.pendingBranch);
    },
    setActiveKind(kind?: string): void {
      state.activeKind = kind || '';
      shell.dataset.activeKind = state.activeKind;
    },
    setActiveStatus(status?: string): void {
      state.activeStatus = status || '';
      writeDataset('activeStatus', state.activeStatus);
    },
    setActiveFile(path?: string, kind?: string, status?: string): void {
      state.activePath = path || '';
      state.activeKind = kind || '';
      state.activeStatus = status || '';
      shell.dataset.activePath = state.activePath;
      shell.dataset.activeKind = state.activeKind;
      writeDataset('activeStatus', state.activeStatus);
      delete shell.dataset.activeRevision;
    },
    clearActiveFile(): void {
      state.activePath = '';
      state.activeKind = '';
      state.activeStatus = '';
      delete shell.dataset.activePath;
      delete shell.dataset.activeKind;
      delete shell.dataset.activeStatus;
      delete shell.dataset.activeRevision;
    },
    isActiveMarkdown(path: string, snapshotId: number | string): boolean {
      return (
        state.activePath === path &&
        state.activeKind === 'markdown' &&
        state.snapshotId === String(snapshotId)
      );
    },
    hasActiveMarkdown(): boolean {
      return Boolean(state.activePath) && state.activeKind === 'markdown';
    },
  };
}
