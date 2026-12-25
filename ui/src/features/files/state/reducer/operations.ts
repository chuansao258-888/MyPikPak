import type { CollectionViewMode } from "../../../../components";
import type { DriveEntry, FilesState, RecentCreatedEntry } from "../types";
import type { RestoreRecord, RestorableEntry } from "../restoreRecords";
import { applyPendingOverlay, optimisticOverlay, samePendingCollection, settlePendingOverlay } from "../../../../domain/pendingOverlay";
import { collectionOf, sortDriveEntries } from "./helpers";

/** FB-03: a just-created entry stays visible for this long despite stale responses. */
export const RECENT_CREATED_FLOOR_MS = 5_000;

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
  patch: Partial<Omit<DriveEntry, "id">>,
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
  // FB-03: a new folder is previewed at its sorted position under the current query.
  const baseItems = operation.kind === "add" && index < 0
    ? sortDriveEntries([...state.items, operation.entry], state.query)
    : state.items;
  const sortedIndex = operation.kind === "add" && index < 0
    ? Math.max(0, baseItems.findIndex((item) => item.id === operation.entry.id))
    : index < 0 ? state.items.length : index;
  const pendingOverlay = optimisticOverlay(state.pendingOverlay, operationId, operation, collectionOf(state), sortedIndex);
  const items = applyPendingOverlay(baseItems, pendingOverlay, collectionOf(state));
  const ids = new Set(items.map((item) => item.id));
  return { ...state, pendingOverlay, items, selectedIds: state.selectedIds.filter((id) => ids.has(id)) };
}

/** FB-03: replaces an optimistic row and inserts the settled entry at its sorted index. */
export function replaceOptimisticFilesEntry(state: FilesState, entryId: string, entry: DriveEntry): FilesState {
  const pendingIndex = state.items.findIndex((item) => item.id === entryId);
  if (pendingIndex < 0) {
    return state;
  }
  const remaining = state.items.filter((item, index) => index !== pendingIndex && item.id !== entry.id);
  const items = sortDriveEntries([...remaining, entry], state.query);
  return { ...state, items };
}

/** FB-03: records a short-lived floor for an entry just created in this scope. */
export function recordRecentCreatedEntry(state: FilesState, entry: DriveEntry): FilesState {
  const now = Date.now();
  const kept = (state.recentlyCreatedEntries ?? []).filter(
    (item) => item.expiresAtMs > now && item.entry.id !== entry.id,
  );
  const record: RecentCreatedEntry = {
    entry,
    sessionId: state.sessionId,
    parentId: state.parentId,
    facet: state.facet,
    expiresAtMs: now + RECENT_CREATED_FLOOR_MS,
  };
  return { ...state, recentlyCreatedEntries: [...kept, record] };
}

/** FB-03: re-applies active created-entry floors onto an authoritative page. */
export function applyRecentCreatedFloor(
  state: FilesState,
  items: DriveEntry[],
): { items: DriveEntry[]; recentlyCreatedEntries: RecentCreatedEntry[] } {
  const now = Date.now();
  const active = (state.recentlyCreatedEntries ?? []).filter(
    (item) =>
      item.expiresAtMs > now &&
      item.sessionId === state.sessionId &&
      item.parentId === state.parentId &&
      (item.facet ?? null) === (state.facet ?? null),
  );
  if (active.length === 0) {
    return { items, recentlyCreatedEntries: (state.recentlyCreatedEntries ?? []).filter((item) => item.expiresAtMs > now) };
  }
  const known = new Set(items.map((item) => item.id));
  const missing = active.map((item) => item.entry).filter((entry) => !known.has(entry.id));
  const next = missing.length > 0 ? sortDriveEntries([...items, ...missing], state.query) : items;
  return { items: next, recentlyCreatedEntries: active };
}

/** FB-03: settles the create dialog's optimistic row and records the floor in one update. */
export function settleCreatedFilesEntry(
  state: FilesState,
  pendingEntryId: string,
  operationId: string,
  entry: DriveEntry,
): FilesState {
  const settled = settleOptimisticFilesOperation(
    replaceOptimisticFilesEntry(state, pendingEntryId, entry),
    [operationId],
  );
  return recordRecentCreatedEntry(settled, entry);
}

/** Drops settled intents; failed intents restore their original snapshot via the next overlay projection. */
export function settleOptimisticFilesOperation(state: FilesState, operationIds: readonly string[]): FilesState {
  const pendingOverlay = settlePendingOverlay(state.pendingOverlay, operationIds);
  return { ...state, pendingOverlay, items: applyPendingOverlay(state.items, pendingOverlay, collectionOf(state)) };
}

export function rollbackOptimisticFilesOperation(state: FilesState, operationIds: readonly string[]): FilesState {
  const pendingOverlay = settlePendingOverlay(state.pendingOverlay, operationIds);
  const wanted = new Set(operationIds);
  const collection = collectionOf(state);
  const operations = state.pendingOverlay.filter((operation) =>
    wanted.has(operation.id) && samePendingCollection(operation.collection, collection));
  if (operations.length === 0) return { ...state, pendingOverlay };
  const earliest = new Map<string, (typeof operations)[number]>();
  for (const operation of operations) {
    // Later operations can already include changes from the first one.
    if (!earliest.has(operation.entry.id)) earliest.set(operation.entry.id, operation);
  }
  const items = state.items.filter((item) => !earliest.has(item.id));
  const restore = [...earliest.values()].filter((operation) => operation.kind !== "add");
  for (const operation of restore.sort((left, right) => left.index - right.index)) {
    items.splice(Math.min(Math.max(operation.index, 0), items.length), 0, operation.entry);
  }
  return {
    ...state,
    pendingOverlay,
    items: applyPendingOverlay(items, pendingOverlay, collection),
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
