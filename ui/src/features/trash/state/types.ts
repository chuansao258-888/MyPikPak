import type { BatchItemResult, DriveCategory, DrivePortError, ReconcileResult } from "../../../domain/drive";

export type { BatchItemResult, ReconcileResult } from "../../../domain/drive";

export interface TrashEntry {
  id: string;
  name: string;
  kind: "folder" | "file";
  category: DriveCategory;
  sizeBytes: number | null;
  purgeAt: string | null;
  originalParentId: string | null;
  originalPathLabel: string;
  retentionLabel: string | null;
}

export type TrashFilter = "all" | "folder" | "video" | "file";
export type TrashSortDirection = "asc" | "desc";

export interface TrashListInput {
  filterCategory?: TrashFilter | null;
  sortDirection?: TrashSortDirection | null;
  cursor?: string | null;
  /** TRH-B02: page-1 refresh reads rediscover the count instead of trusting the cached one. */
  rediscover?: boolean;
  expectedSessionId: string;
}

export interface TrashListOutput {
  items: TrashEntry[];
  nextCursor: string | null;
  discoveredTotalCount: number;
  scopeEpoch: number;
}

export interface TrashMoveInput {
  entryIds: string[];
  expectedSessionId: string;
  requestId: string;
}

export interface TrashRestoreInput {
  entryIds: string[];
  targetFolderId?: string | null;
  expectedSessionId: string;
  requestId: string;
}

export type TrashRestoreResult =
  | { status: "restored"; results: BatchItemResult[]; targetLabel: string }
  | { status: "original_parent_missing"; missingEntryIds: string[]; originalPathLabel: string };

export type ConfirmationScopeInput =
  | { kind: "delete_selected"; targetIds: string[] }
  | { kind: "empty_all" };

export type ConfirmationScope =
  | { kind: "delete_selected"; targetIds: string[] }
  | { kind: "empty_all"; discoveredTotalCount: number; scopeEpoch: number };

export interface ConfirmationTicket {
  confirmationToken: string;
  scope: ConfirmationScope;
}

export interface TrashTokenInput {
  confirmationToken: string;
  expectedSessionId: string;
}

export interface TrashDeleteResult {
  results: BatchItemResult[];
  newScopeEpoch: number;
  remainingTotalCount: number;
}

export interface TrashEmptyResult {
  deletedTotalCount: number;
  newScopeEpoch: number;
}

export interface TrashChangeEvent {
  accountScope: string;
}

export interface TrashPort {
  list(input: TrashListInput): Promise<TrashListOutput>;
  /** STU-B04: persisted first page painted before the silent server refresh. */
  loadSnapshot?(input: TrashListInput): Promise<TrashListOutput | null>;
  /** CLI-R13: subscribe to account-scoped trash changes. */
  subscribeChanges?(input: { expectedSessionId: string }, onEvent: (event: TrashChangeEvent) => void): () => void;
  moveToTrash?(input: TrashMoveInput): Promise<BatchItemResult[]>;
  restore?(input: TrashRestoreInput): Promise<TrashRestoreResult>;
  issueConfirmation?(input: { scope: ConfirmationScopeInput; expectedSessionId: string }): Promise<ConfirmationTicket>;
  deletePermanently?(input: TrashTokenInput): Promise<TrashDeleteResult>;
  empty?(input: TrashTokenInput): Promise<TrashEmptyResult>;
  reconcileMutation?(input: { mutationReceiptId: string; expectedSessionId: string }): Promise<ReconcileResult>;
}

export type TrashLoadStatus = "hydrating" | "loading" | "ready" | "empty" | "error";

export type TrashPaginationStatus =
  | "idle"
  | "loading_more"
  | "has_more"
  | "exhausted"
  | "append_error"
  | "reload_required"
  | "stopped_duplicate_cursor";

export interface TrashRequestScope {
  sessionId: string;
  epoch: number;
  cursor: string | undefined;
  kind: "initial" | "append";
  rediscover?: boolean;
  /** STU-B04: automatic snapshot revalidation; failures stay silent. */
  silent?: boolean;
}

export interface TrashState {
  sessionId: string;
  viewMode: "grid" | "list";
  items: TrashEntry[];
  selectedIds: string[];
  selectionAnchorId: string | null;
  requestEpoch: number;
  inFlight: TrashRequestScope | null;
  seenCursors: string[];
  nextCursor: string | null;
  loadStatus: TrashLoadStatus;
  paginationStatus: TrashPaginationStatus;
  error: DrivePortError | null;
  discoveredTotalCount: number;
  scopeEpoch: number;
}

/** Page-private dialog/panel state shapes (moved verbatim from TrashPage.tsx). */
export type TrashActionKind = "restore" | "delete" | "empty";

export interface MissingParentNotice {
  entryIds: string[];
  originalPathLabel: string;
}

export interface ConfirmState {
  mode: "delete_selected" | "empty_all";
  count: number;
  /** UI-62: the name, when it is one item. */
  name: string | null;
  confirmationToken: string;
  selection: string;
  origin: HTMLElement | null;
}

export interface BatchPanelState {
  key: number;
  kind: TrashActionKind;
  results: BatchItemResult[];
  receipt: string | null;
}
