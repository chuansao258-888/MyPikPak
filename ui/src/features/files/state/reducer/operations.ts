import type { CollectionViewMode } from "../../../../components";
import type { DriveEntry, FilesState } from "../types";
import type { RestoreRecord, RestorableEntry } from "../restoreRecords";
import { applyPendingOverlay, optimisticOverlay, settlePendingOverlay } from "../../../../domain/pendingOverlay";
import { collectionOf } from "./helpers";

export function setFilesViewMode(state: FilesState, viewMode: CollectionViewMode): FilesState {
  if (state.viewMode === viewMode) {
    return state;
  }
  return {
    ...state,
    viewMode,
  };
}

export function patchFilesEntry(
  state: FilesState,
  entryId: string,
  patch: Partial<Pick<DriveEntry, "name" | "starred">>,
): FilesState {
  if (!state.items.some((item) => item.id === entryId)) {
    return state;
  }
  return {
    ...state,
    items: state.items.map((item) => (item.id === entryId ? { ...item, ...patch } : item)),
  };
}

export function removeFilesEntries(state: FilesState, entryIds: readonly string[]): FilesState {
  if (entryIds.length === 0) {
    return state;
  }
  const removed = new Set(entryIds);
  return {
    ...state,
    items: state.items.filter((item) => !removed.has(item.id)),
    selectedIds: state.selectedIds.filter((id) => !removed.has(id)),
    selectionAnchorId: removed.has(state.selectionAnchorId ?? "") ? null : state.selectionAnchorId,
  };
}

export function beginOptimisticFilesOperation(
  state: FilesState,
  operationId: string,
  operation: import("../../../../domain/pendingOverlay").PendingOperationInput<DriveEntry>,
): FilesState {
  const index = state.items.findIndex((item) => item.id === operation.entry.id);
  const pendingOverlay = optimisticOverlay(state.pendingOverlay, operationId, operation, collectionOf(state), index < 0 ? state.items.length : index);
  const items = applyPendingOverlay(state.items, pendingOverlay, collectionOf(state));
  const ids = new Set(items.map((item) => item.id));
  return { ...state, pendingOverlay, items, selectedIds: state.selectedIds.filter((id) => ids.has(id)) };
}

/** Replaces an optimistic row in place (keeps its position) with the settled entry. */
export function replaceOptimisticFilesEntry(state: FilesState, entryId: string, entry: DriveEntry): FilesState {
  const pendingIndex = state.items.findIndex((item) => item.id === entryId);
  if (pendingIndex < 0) {
    return state;
  }
  const duplicate = state.items.some((item, index) => index !== pendingIndex && item.id === entry.id);
  const items = duplicate
    ? state.items.filter((_, index) => index !== pendingIndex)
    : state.items.map((item, index) => (index === pendingIndex ? entry : item));
  return { ...state, items };
}

/** Drops settled intents; failed intents restore their original snapshot via the next overlay projection. */
export function settleOptimisticFilesOperation(state: FilesState, operationIds: readonly string[]): FilesState {
  const pendingOverlay = settlePendingOverlay(state.pendingOverlay, operationIds);
  return { ...state, pendingOverlay, items: applyPendingOverlay(state.items, pendingOverlay, collectionOf(state)) };
}

export function rollbackOptimisticFilesOperation(state: FilesState, operationIds: readonly string[]): FilesState {
  const pendingOverlay = settlePendingOverlay(state.pendingOverlay, operationIds);
  const wanted = new Set(operationIds);
  const operations = state.pendingOverlay.filter((operation) => wanted.has(operation.id));
  const restore = operations.filter((operation) => operation.kind !== "add");
  const added = new Set(operations.filter((operation) => operation.kind === "add").map((operation) => operation.entry.id));
  let items = state.items.filter((item) => !added.has(item.id) && !restore.some((operation) => operation.entry.id === item.id));
  for (const operation of [...restore].sort((left, right) => left.index - right.index)) {
    items.splice(Math.min(Math.max(operation.index, 0), items.length), 0, operation.entry);
  }
  return {
    ...state,
    pendingOverlay,
    items: applyPendingOverlay(items, pendingOverlay, collectionOf(state)),
  };
}

/**
 * BRW-B18b: remembers the rows a successful move-to-trash removed so a later undo can put them
 * back. App owns the single undo target, so the newest batch replaces the previous record.
 */
export function recordTrashedEntries(state: FilesState, record: RestoreRecord | null): FilesState {
  if (state.restorableTrash === record) return state;
  return { ...state, restorableTrash: record };
}

/**
 * BRW-B18-R5: claims ids for a completed restore. The rows are re-inserted, any still-pending
 * optimistic remove for them is dropped (the restore wins over the late settle), and the record
 * keeps the claimed ids so a trash settle arriving afterwards cannot remove them again.
 */
export function markRestoredEntries(state: FilesState, entryIds: readonly string[]): FilesState {
  if (entryIds.length === 0) return state;
  const claimed = new Set(entryIds);
  const pendingOverlay = state.pendingOverlay.filter(
    (operation) => !(operation.kind === "remove" && claimed.has(operation.entry.id)),
  );
  const restorableTrash = state.restorableTrash
    ? { ...state.restorableTrash, restoredIds: [...new Set([...state.restorableTrash.restoredIds, ...entryIds])] }
    : state.restorableTrash;
  return { ...state, pendingOverlay, restorableTrash };
}

/**
 * BRW-B18b: re-inserts restored rows at their pre-delete index (clamped to the current length),
 * in their original relative order, skipping ids the list already has. Pure; the silent
 * revalidation that follows settles the authoritative order.
 */
export function reinsertRestoredEntries(state: FilesState, entries: readonly RestorableEntry[]): FilesState {
  const present = new Set(state.items.map((item) => item.id));
  const wanted = entries.filter((item) => !present.has(item.entry.id));
  if (wanted.length === 0) return state;
  const items = [...state.items];
  for (const { entry, snapshotIndex } of wanted) {
    const at = Math.min(Math.max(snapshotIndex, 0), items.length);
    items.splice(at, 0, entry);
  }
  return { ...state, items };
}

/** Applies per-item final names for same-directory moves/copies without dropping entries. */
export function applyFilesFinalNames(
  state: FilesState,
  results: readonly { entryId: string; finalName?: string | null }[],
): FilesState {
  const byId = new Map(results.map((item) => [item.entryId, item.finalName ?? null]));
  if (!state.items.some((item) => byId.has(item.id))) {
    return state;
  }
  return {
    ...state,
    items: state.items.map((item) => {
      const finalName = byId.get(item.id);
      return finalName ? { ...item, name: finalName } : item;
    }),
  };
}
