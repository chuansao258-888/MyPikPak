import type { DriveCategory, DrivePortError } from "../../../domain/drive";
import type { UploadFolderStreamEvent } from "./folderJobs";

export type { DriveCategory } from "../../../domain/drive";
export type TransferPortError = DrivePortError;

export type TransferStateName =
  | "preparing"
  | "notAdded"
  | "queued"
  | "running"
  | "pausing"
  | "paused"
  | "completed"
  | "failed";

export interface TransferTask {
  transferId: string;
  queueKind?: "download" | "upload";
  hashing?: boolean;
  targetFolderId?: string | null;
  sourceReverifyRequired?: boolean;
  sourceEntryId: string;
  name: string;
  category: DriveCategory;
  transferredBytes: number;
  totalBytes: number | null;
  speedBytesPerSec: number | null;
  state: TransferStateName;
  destinationLabel: string;
  completedAt: string | null;
  canDeleteLocalFile: boolean;
  error?: TransferPortError;
  pendingKind?: "preparing" | "notAdded" | "rejected";
  pendingRequestId?: string;
  pendingEntryIds?: string[];
}

export interface TransferSnapshot {
  sessionId: string;
  revision: number;
  tasks: TransferTask[];
}

export type TransferUpdate =
  | { type: "task"; task: TransferTask }
  | { type: "removed"; transferId: string };

export type TransferEvent =
  | { kind: "snapshot"; sessionId: string; revision: number; tasks: TransferTask[] }
  | { kind: "delta"; sessionId: string; revision: number; update: TransferUpdate }
  | { kind: "resync_required"; sessionId: string; revision: number }
  | UploadFolderStreamEvent;

export interface DestinationDescriptor {
  destinationGrant: string;
  destinationLabel: string;
  fellBack?: boolean;
}

export interface PartialFailure {
  entryId: string;
  name: string;
  code: string;
}

export interface EnqueueResult {
  acceptedTransferIds: string[];
  snapshot: TransferSnapshot;
  partialFailures: PartialFailure[];
  /** FB-24: files skipped because the final destination already exists. */
  skippedExistingCount?: number;
}

export interface ControlResult {
  snapshot: TransferSnapshot;
  skippedCount: number;
}

export interface FailedFileDelete {
  transferId: string;
  name: string;
  code: string;
}

export interface RemoveResult {
  snapshot: TransferSnapshot;
  missingLocalFileNames: string[];
  failedFileDeletes: FailedFileDelete[];
}

export interface RevealResult {
  status: "revealed" | "missing_or_replaced";
  targetName: string;
}

export type TransferControlAction = "pause" | "resume" | "retry" | "cancel";

export interface TransferPort {
  getSnapshot(input: { expectedSessionId: string }): Promise<TransferSnapshot>;
  subscribe(input: {
    expectedSessionId: string;
    onEvent: (event: TransferEvent) => void;
    onError?: (error: TransferPortError) => void;
  }): () => void;
  prepareDestination(input: { expectedSessionId: string }): Promise<DestinationDescriptor>;
  pickDestination(input: { expectedSessionId: string })
    : Promise<{ cancelled: true } | { cancelled: false; destination: DestinationDescriptor }>;
  enqueueDownload(input: {
    entryIds: string[]; destinationGrant: string;
    expectedSessionId: string; requestId: string;
  }): Promise<EnqueueResult>;
  controlTask(input: {
    transferIds: string[]; action: TransferControlAction;
    expectedSessionId: string;
  }): Promise<ControlResult>;
  removeRecords(input: {
    transferIds: string[]; deleteLocalFiles: boolean;
    expectedSessionId: string;
  }): Promise<RemoveResult>;
  reveal(input: { transferId: string; expectedSessionId: string }): Promise<RevealResult>;
}

export type TransferFilter = "all" | "active" | "completed" | "failed";

export type TransfersLoadStatus = "loading" | "ready" | "error";

export interface TransfersState {
  sessionId: string;
  filter: TransferFilter;
  queueKind?: "download" | "upload";
  revision: number;
  tasks: TransferTask[];
  selectedIds: string[];
  loadStatus: TransfersLoadStatus;
  error: TransferPortError | null;
  optimistic: Map<string, { state: TransferStateName; since: number }>;
  /** CON-P-2 (CONS-R7): ids hidden by an in-flight cancel/remove; the row stays in
   * `tasks` so a failed command can simply un-hide it (UX-01 rollback). */
  optimisticRemoving: Map<string, number>;
}

export const ACTIVE_STATES: readonly TransferStateName[] = ["preparing", "queued", "running", "pausing"];
export const TERMINAL_STATES: readonly TransferStateName[] = ["paused", "failed", "completed"];

export function isActiveState(state: TransferStateName): boolean {
  return state === "queued" || state === "running" || state === "pausing";
}

export interface PageNotice {
  tone: "info" | "error";
  message: string;
  retry?: () => void;
}
