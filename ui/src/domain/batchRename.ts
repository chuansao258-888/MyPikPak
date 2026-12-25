import type { DriveEntry } from "./drive";

/** BRN-01/BRN-05: the minimum row shape a batch rename source hands over. */
export interface BatchRenameEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  /** Known parent for search hits/collections; the sibling lookup is authoritative. */
  parentId?: string | null;
}

/** BRN-PR-03: one row of `search_sibling_names`. */
export interface SiblingNamesEntry {
  entryId: string;
  parentId: string | null;
  siblingNames: string[];
}

export interface BatchRenameRenameInput {
  expectedSessionId: string;
  requestId: string;
  entryId: string;
  newName: string;
}

export type BatchRenameRenameOutcome =
  | { status: "renamed"; entry: DriveEntry }
  | { status: "name_conflict"; suggestedName: string };

/** BRN-PR-10: injected by the App layer; the feature never imports `src/ipc/**`. */
export interface BatchRenamePort {
  rename(input: BatchRenameRenameInput): Promise<BatchRenameRenameOutcome>;
  siblingNames(input: { expectedSessionId: string; entryIds: string[] }): Promise<SiblingNamesEntry[]>;
  getEntry(input: { expectedSessionId: string; entryId: string }): Promise<DriveEntry>;
}

/** BRN-08/BRN-12: source-view callbacks owned by the page that opened the dialog. */
export interface BatchRenameOpenRequest {
  entries: BatchRenameEntry[];
  /** Per-item in-place update (rename to a list, search hit, collection row). */
  onRenamed: (entryId: string, newName: string, entry: DriveEntry) => void;
  /** One coalesced refresh after the whole batch (never one per item). */
  onFinished?: () => void;
}

export interface BatchRunItem {
  entryId: string;
  originalName: string;
  newName: string;
  parentId?: string | null;
}

/** BRN-07: a failure row reopened for retry, carrying why it failed. */
export interface BatchRenameFailedTarget extends BatchRunItem {
  error: string;
  retryable: boolean;
}

export interface BatchRenameResultItem extends BatchRunItem {
  outcome: "succeeded" | "failed" | "skipped";
  direction: BatchRenameRunKind;
  error?: string;
}

export type BatchRenameRunKind = "rename" | "undo";

export interface BatchRenameSummary {
  id: number;
  kind: BatchRenameRunKind;
  results: BatchRenameResultItem[];
}

export interface BatchRenameProgress {
  kind: BatchRenameRunKind;
  /** Completed items so far (0..total). */
  index: number;
  total: number;
  currentName: string | null;
  running: boolean;
  stopped: boolean;
}

/** App-level executor surface consumed by the dialog and the bottom status. */
export interface BatchRenameController {
  /** The injected port (null when the drive write surface is unavailable). */
  port: BatchRenamePort | null;
  request: BatchRenameOpenRequest | null;
  dialogOpen: boolean;
  /** The dialog was opened for a new batch while a task runs: it shows that task and says so. */
  busyNotice: boolean;
  progress: BatchRenameProgress | null;
  summary: BatchRenameSummary | null;
  failedTargets: BatchRenameFailedTarget[] | null;
  canUndo: boolean;
  open(request: BatchRenameOpenRequest): void;
  closeDialog(): void;
  stop(): void;
  startRename(items: BatchRunItem[]): void;
  startUndo(): void;
  retryFailed(): void;
  showFailed(): void;
  dismissSummary(): void;
}
