import type { DriveCategory } from "../../../domain/drive";
import { parsePortError } from "../../../domain/portError";
import type {
  TransferEvent,
  TransferFilter,
  TransferPortError,
  TransferSnapshot,
  TransferStateName,
  TransferTask,
  TransfersState,
} from "./types";
import { isActiveState } from "./types";

const VALID_CATEGORIES = new Set<DriveCategory>([
  "folder", "video", "image", "audio", "doc", "archive", "other",
]);
const VALID_STATES = new Set<TransferStateName>([
  "queued", "running", "pausing", "paused", "completed", "failed",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSafeCount(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}

export function parseTransferPortError(raw: unknown): TransferPortError {
  return parsePortError(raw, { code: "ipc_failed", messageKey: "ipc.failed" });
}

function parseTransferTask(raw: unknown): TransferTask | null {
  if (!isRecord(raw)) return null;
  if (
    typeof raw.transferId !== "string" || raw.transferId.trim().length === 0 ||
    typeof raw.sourceEntryId !== "string" ||
    typeof raw.name !== "string" ||
    typeof raw.category !== "string" || !VALID_CATEGORIES.has(raw.category as DriveCategory) ||
    typeof raw.state !== "string" || !VALID_STATES.has(raw.state as TransferStateName) ||
    typeof raw.destinationLabel !== "string" ||
    typeof raw.canDeleteLocalFile !== "boolean" ||
    !isSafeCount(raw.transferredBytes)
  ) {
    return null;
  }
  if (raw.totalBytes !== null && raw.totalBytes !== undefined && !isSafeCount(raw.totalBytes)) return null;
  if (raw.speedBytesPerSec !== null && raw.speedBytesPerSec !== undefined && !isSafeCount(raw.speedBytesPerSec)) return null;
  if (raw.completedAt !== null && raw.completedAt !== undefined && typeof raw.completedAt !== "string") return null;
  if (raw.queueKind !== undefined && raw.queueKind !== "upload" && raw.queueKind !== "download") return null;
  if (raw.targetFolderId != null && typeof raw.targetFolderId !== "string") return null;
  if (raw.sourceReverifyRequired !== undefined && typeof raw.sourceReverifyRequired !== "boolean") return null;
  const error = raw.error === undefined || raw.error === null ? undefined : parseTransferPortError(raw.error);
  return {
    transferId: raw.transferId,
    ...(raw.queueKind !== undefined ? { queueKind: raw.queueKind } : {}),
    ...(raw.targetFolderId != null ? { targetFolderId: raw.targetFolderId } : {}),
    ...(raw.sourceReverifyRequired ? { sourceReverifyRequired: true } : {}),
    sourceEntryId: raw.sourceEntryId,
    name: raw.name,
    category: raw.category as DriveCategory,
    transferredBytes: raw.transferredBytes,
    totalBytes: raw.totalBytes ?? null,
    speedBytesPerSec: raw.speedBytesPerSec ?? null,
    state: raw.state as TransferStateName,
    destinationLabel: raw.destinationLabel,
    completedAt: raw.completedAt ?? null,
    canDeleteLocalFile: raw.canDeleteLocalFile,
    ...(error ? { error } : {}),
  };
}

export function parseTransferSnapshot(raw: unknown): TransferSnapshot | null {
  if (!isRecord(raw) || typeof raw.sessionId !== "string" || !isSafeCount(raw.revision) || !Array.isArray(raw.tasks)) {
    return null;
  }
  const tasks: TransferTask[] = [];
  const seen = new Set<string>();
  for (const item of raw.tasks) {
    const task = parseTransferTask(item);
    if (!task || seen.has(task.transferId)) return null;
    seen.add(task.transferId);
    tasks.push(task);
  }
  return { sessionId: raw.sessionId, revision: raw.revision, tasks };
}

export function parseTransferEvent(raw: unknown): TransferEvent | null {
  if (!isRecord(raw) || typeof raw.sessionId !== "string" || !isSafeCount(raw.revision)) return null;
  if (raw.kind === "snapshot") {
    const snapshot = parseTransferSnapshot(raw);
    return snapshot ? { kind: "snapshot", ...snapshot } : null;
  }
  if (raw.kind === "resync_required") {
    return { kind: "resync_required", sessionId: raw.sessionId, revision: raw.revision };
  }
  if (raw.kind === "delta" && isRecord(raw.update)) {
    if (raw.update.type === "removed" && typeof raw.update.transferId === "string") {
      return {
        kind: "delta", sessionId: raw.sessionId, revision: raw.revision,
        update: { type: "removed", transferId: raw.update.transferId },
      };
    }
    if (raw.update.type === "task") {
      const task = parseTransferTask(raw.update.task);
      if (task) {
        return { kind: "delta", sessionId: raw.sessionId, revision: raw.revision, update: { type: "task", task } };
      }
    }
  }
  return null;
}

export function transferFailureMessageKey(code: string): string {
  switch (code) {
    case "drive_not_found": return "drive.not_found";
    case "network_failed": return "transfer.source_failed";
    case "transfer_folder_limit": return "transfer.folder_limit";
    case "transfer_source_expired": return "transfer.source_expired";
    case "transfer_source_mismatch": return "transfer.source_mismatch";
    case "rate_limited": return "transfer.rate_limited";
    case "storage_failed": return "transfer.storage_failed";
    case "file_failed": return "transfer.file_failed";
    default: return "ipc.failed";
  }
}

export function createInitialTransfersState(sessionId: string): TransfersState {
  return {
    sessionId,
    filter: "active",
    revision: -1,
    tasks: [],
    selectedIds: [],
    loadStatus: "loading",
    error: null,
    optimistic: new Map(),
  };
}

function pruneSelection(selectedIds: string[], tasks: TransferTask[]): string[] {
  const ids = new Set(tasks.map((task) => task.transferId));
  return selectedIds.filter((id) => ids.has(id));
}

export function applyTransferSnapshot(state: TransfersState, snapshot: TransferSnapshot): TransfersState {
  if (snapshot.sessionId !== state.sessionId || snapshot.revision < state.revision ||
      (snapshot.revision === state.revision && state.loadStatus === "ready")) return state;
  const tasks = snapshot.tasks.map((task) => {
    const optimistic = state.optimistic.get(task.transferId);
    return optimistic ? { ...task, state: optimistic.state } : task;
  });
  return {
    ...state,
    revision: snapshot.revision,
    tasks,
    selectedIds: pruneSelection(state.selectedIds, tasks),
    loadStatus: "ready",
    error: null,
  };
}

export function applyTransferEvent(
  state: TransfersState,
  event: TransferEvent,
): { state: TransfersState; notifySessionChanged: boolean } {
  if (event.sessionId !== state.sessionId) return { state, notifySessionChanged: false };
  if (event.kind === "resync_required") return { state, notifySessionChanged: false };
  if (event.kind === "snapshot") {
    return { state: applyTransferSnapshot(state, event), notifySessionChanged: false };
  }
  if (state.revision < 0 || event.revision !== state.revision + 1) {
    return { state, notifySessionChanged: false };
  }
  const { update } = event;
  const incoming = update.type === "task" && state.optimistic.has(update.task.transferId)
    ? { ...update.task, state: state.optimistic.get(update.task.transferId)!.state } : update.type === "task" ? update.task : null;
  const tasks = update.type === "removed"
    ? state.tasks.filter((task) => task.transferId !== update.transferId)
    : state.tasks.some((task) => task.transferId === update.task.transferId)
      ? state.tasks.map((task) => task.transferId === update.task.transferId ? incoming! : task)
      : [...state.tasks, incoming!];
  return {
    state: {
      ...state,
      revision: event.revision,
      tasks,
      selectedIds: pruneSelection(state.selectedIds, tasks),
      loadStatus: "ready",
      error: null,
    },
    notifySessionChanged: false,
  };
}

// AUD-R07: one batch Map so a 2500-item 全部暂停 stays a single O(tasks) pass.
export function setOptimisticTransferStates(state: TransfersState, changes: ReadonlyMap<string, TransferStateName>, since = Date.now()): TransfersState {
  if (changes.size === 0) return state;
  const optimistic = new Map(state.optimistic);
  const tasks = state.tasks.map((task) => {
    const nextState = changes.get(task.transferId);
    if (nextState === undefined) return task;
    optimistic.set(task.transferId, { state: nextState, since });
    return { ...task, state: nextState };
  });
  return { ...state, tasks, optimistic };
}

// AUD-R04: when `since` is given, only overrides from that call are cleared — an
// older command settling must not strand-clear a newer override on the same task.
// `restore` re-projects task states captured before the override (read-back failed).
export function clearOptimisticTransferStates(
  state: TransfersState,
  ids: readonly string[],
  since?: number,
  restore?: ReadonlyMap<string, TransferStateName>,
): TransfersState {
  const optimistic = new Map(state.optimistic);
  const cleared = new Set<string>();
  for (const id of ids) {
    const entry = optimistic.get(id);
    if (!entry || (since !== undefined && entry.since !== since)) continue;
    optimistic.delete(id);
    cleared.add(id);
  }
  if (!restore || cleared.size === 0) return { ...state, optimistic };
  const tasks = state.tasks.map((task) => {
    if (!cleared.has(task.transferId)) return task;
    const previous = restore.get(task.transferId);
    return previous !== undefined && previous !== task.state ? { ...task, state: previous } : task;
  });
  return { ...state, tasks, optimistic };
}

export function setTransferFilter(state: TransfersState, filter: TransferFilter): TransfersState {
  if (state.filter === filter) return state;
  return { ...state, filter, selectedIds: [] };
}

// TRF-UI-04: display order is newest-first; state.tasks keeps creation order, so
// progress and state deltas never move a row.
export function visibleTransferTasks(state: TransfersState): TransferTask[] {
  const current = state.tasks.filter((task) => {
    if ((task.queueKind ?? "download") !== (state.queueKind ?? "download")) return false;
    if (state.filter === "failed") return task.state === "failed" || task.state === "notAdded";
    return state.filter === "completed" ? task.state === "completed" : task.state !== "completed";
  }).reverse();
  if (state.filter !== "completed") return current;
  // Stable sort over the reversed list: completedAt descending, a missing time sorts
  // last; equal keys keep reverse creation order.
  return current.sort((a, b) => {
    const left = a.completedAt ?? "";
    const right = b.completedAt ?? "";
    return left === right ? 0 : left < right ? 1 : -1;
  });
}

export function selectTransferTask(state: TransfersState, transferId: string, additive: boolean): TransfersState {
  if (!state.tasks.some((task) => task.transferId === transferId)) return state;
  if (!additive) return { ...state, selectedIds: [transferId] };
  const exists = state.selectedIds.includes(transferId);
  return {
    ...state,
    selectedIds: exists
      ? state.selectedIds.filter((id) => id !== transferId)
      : [...state.selectedIds, transferId],
  };
}

export function toggleSelectAllVisible(state: TransfersState): TransfersState {
  const visible = visibleTransferTasks(state);
  if (visible.length === 0) return state;
  const selected = new Set(state.selectedIds);
  const allSelected = visible.every((task) => selected.has(task.transferId));
  if (!allSelected) {
    return { ...state, selectedIds: [...new Set([...state.selectedIds, ...visible.map((task) => task.transferId)])] };
  }
  const visibleIds = new Set(visible.map((task) => task.transferId));
  return { ...state, selectedIds: state.selectedIds.filter((id) => !visibleIds.has(id)) };
}

export function settleTransfersFailure(state: TransfersState, error: TransferPortError): TransfersState {
  return { ...state, loadStatus: "error", error };
}

export function beginTransfersReload(state: TransfersState): TransfersState {
  return { ...state, loadStatus: "loading", error: null };
}

export function partitionByActivity(tasks: TransferTask[]): { active: TransferTask[]; terminal: TransferTask[] } {
  const active: TransferTask[] = [];
  const terminal: TransferTask[] = [];
  for (const task of tasks) (isActiveState(task.state) ? active : terminal).push(task);
  return { active, terminal };
}
