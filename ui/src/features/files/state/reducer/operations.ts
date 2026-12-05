import type { CollectionViewMode } from "../../../../components";
import type { DriveEntry, FilesState } from "../types";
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
  let items = state.items.filter((item) => !restore.some((operation) => operation.entry.id === item.id));
  for (const operation of [...restore].sort((left, right) => left.index - right.index)) {
    items.splice(Math.min(Math.max(operation.index, 0), items.length), 0, operation.entry);
  }
  return {
    ...state,
    pendingOverlay,
    items: applyPendingOverlay(items, pendingOverlay, collectionOf(state)),
  };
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
