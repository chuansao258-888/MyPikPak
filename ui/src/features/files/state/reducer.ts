import type { BreadcrumbItem, CollectionViewMode } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { DEFAULT_QUERY } from "./types";
import type {
  DriveFacet,
  DrivePortError,
  DrivePreviewChild,
  DriveQueryOptions,
  DriveEntry,
  FilesState,
  RequestScope,
} from "./types";
import { parseDriveListOutput, parseDrivePortError } from "./parse";
import { applyPendingOverlay, dropResolvedUnknown, EMPTY_PENDING_OVERLAY, optimisticOverlay, settlePendingOverlay } from "../../../domain/pendingOverlay";

export { parseDriveDetail, parseDriveListOutput, parseDrivePortError } from "./parse";

function collectionOf(state: Pick<FilesState, "parentId" | "facet">) {
  return { parentId: state.parentId, facet: state.facet };
}

function projectPending(state: FilesState, authoritative: readonly DriveEntry[]): Pick<FilesState, "items" | "pendingOverlay"> {
  const collection = collectionOf(state);
  const pendingOverlay = dropResolvedUnknown(state.pendingOverlay, authoritative, collection);
  return { pendingOverlay, items: applyPendingOverlay(authoritative, pendingOverlay, collection) };
}

function categoryRank(category: DriveEntry["category"]): number {
  switch (category) {
    case "folder": return 0;
    case "video": return 1;
    case "image": return 2;
    case "audio": return 3;
    case "doc": return 4;
    case "archive": return 5;
    case "other": return 6;
  }
}

function naturalCaseInsensitiveCmp(left: string, right: string): number {
  const a = left.toLowerCase();
  const b = right.toLowerCase();
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    const da = a.charCodeAt(i) >= 48 && a.charCodeAt(i) <= 57;
    const db = b.charCodeAt(j) >= 48 && b.charCodeAt(j) <= 57;
    if (da && db) {
      let iEnd = i;
      while (iEnd < a.length && a.charCodeAt(iEnd) >= 48 && a.charCodeAt(iEnd) <= 57) iEnd += 1;
      let jEnd = j;
      while (jEnd < b.length && b.charCodeAt(jEnd) >= 48 && b.charCodeAt(jEnd) <= 57) jEnd += 1;
      const na = a.slice(i, iEnd).replace(/^0+/, "") || "0";
      const nb = b.slice(j, jEnd).replace(/^0+/, "") || "0";
      if (na.length !== nb.length) return na.length - nb.length;
      if (na !== nb) return na < nb ? -1 : 1;
      i = iEnd;
      j = jEnd;
    } else {
      if (a[i] !== b[j]) return a[i]! < b[j]! ? -1 : 1;
      i += 1;
      j += 1;
    }
  }
  return a.length - b.length;
}

function cmpNullable<T extends string | number>(a: T | null, b: T | null): number {
  if (a === b) return 0;
  if (a === null) return -1;
  if (b === null) return 1;
  return a < b ? -1 : 1;
}

function sortDriveEntries(entries: DriveEntry[], query: DriveQueryOptions): DriveEntry[] {
  return [...entries].sort((left, right) => {
    if (query.foldersFirst && left.kind !== right.kind) {
      return left.kind === "folder" ? -1 : 1;
    }
    let ord = 0;
    if (query.sortField === "name") ord = naturalCaseInsensitiveCmp(left.name, right.name);
    else if (query.sortField === "modifiedAt") ord = cmpNullable(left.modifiedAt, right.modifiedAt);
    else ord = cmpNullable(left.sizeBytes, right.sizeBytes);
    if (query.sortDirection === "desc") ord = -ord;
    if (ord !== 0) return ord;
    const cat = categoryRank(left.category) - categoryRank(right.category);
    if (cat !== 0) return cat;
    const byName = naturalCaseInsensitiveCmp(left.name, right.name);
    if (byName !== 0) return byName;
    return left.id < right.id ? -1 : left.id > right.id ? 1 : 0;
  });
}

function dedupeEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const incomingById = new Map(incoming.map((item) => [item.id, item]));
  const seen = new Set(existing.map((item) => item.id));
  const result = existing.map((item) => incomingById.get(item.id) ?? item);
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      result.push(item);
    }
  }
  return result;
}

const LOCAL_RECONCILE_CURSOR_PREFIX = "lr1:";

function samePreviewChildren(
  a?: readonly DrivePreviewChild[],
  b?: readonly DrivePreviewChild[],
): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((item, idx) => {
    const other = b[idx]!;
    return item.id === other.id && item.category === other.category && (item.modifiedAt ?? null) === (other.modifiedAt ?? null);
  });
}

function reconcileEntries(existing: readonly DriveEntry[], incoming: readonly DriveEntry[]): DriveEntry[] {
  const previous = new Map(existing.map((item) => [item.id, item]));
  return dedupeEntries([], incoming).map((item) => {
    const old = previous.get(item.id);
    return old
      && old.name === item.name && old.kind === item.kind && old.category === item.category
      && old.sizeBytes === item.sizeBytes && old.modifiedAt === item.modifiedAt && old.starred === item.starred
      && samePreviewChildren(old.previewChildren, item.previewChildren)
      ? old
      : item;
  });
}

export function createInitialFilesState(
  sessionId: string,
  facet: DriveFacet | null = null,
  displayMode?: { query?: Partial<DriveQueryOptions>; viewMode?: CollectionViewMode },
): FilesState {
  const initialQuery: DriveQueryOptions = {
    ...DEFAULT_QUERY,
    ...displayMode?.query,
    filterCategory: "all",
  };
  const scope: RequestScope = {
    sessionId,
    parentId: null,
    facet,
    epoch: 1,
    cursor: undefined,
    kind: "initial",
    query: initialQuery,
  };
  return {
    sessionId,
    parentId: null,
    facet,
    breadcrumbs: facet ? [{ id: null, name: facetTitle(facet) }] : [{ id: null, name: zhCN.files.rootAncestor }],
    viewMode: displayMode?.viewMode ?? "grid",
    query: initialQuery,
    collectionEpoch: 1,
    items: [],
    localRefreshItems: undefined,
    pendingOverlay: EMPTY_PENDING_OVERLAY as import("../../../domain/pendingOverlay").PendingOverlay<DriveEntry>,
    selectedIds: [],
    selectionAnchorId: null,
    requestEpoch: 1,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    error: null,
  };
}

export function facetTitle(facet: DriveFacet): string {
  return facet === "recent" ? zhCN.shell.navRecent : zhCN.shell.navStarred;
}

export function isMatchingRequestScope(state: FilesState, scope: RequestScope): boolean {
  return (
    state.inFlight !== null &&
    state.sessionId === scope.sessionId &&
    state.parentId === scope.parentId &&
    (state.facet ?? null) === (scope.facet ?? null) &&
    state.requestEpoch === scope.epoch &&
    state.inFlight.cursor === scope.cursor &&
    state.inFlight.kind === scope.kind
  );
}

export function beginDirectoryNavigation(
  state: FilesState,
  target: {
    parentId: string | null;
    breadcrumbs: BreadcrumbItem[];
    query?: Partial<DriveQueryOptions>;
    viewMode?: CollectionViewMode;
  },
): FilesState {
  const { parentId, breadcrumbs, query, viewMode } = target;
  return beginRetryInitial({
    ...state,
    parentId,
    breadcrumbs,
    viewMode: viewMode ?? state.viewMode,
    query: { ...state.query, ...query, filterCategory: "all" },
  });
}

export function changeDriveQuery(state: FilesState, patch: Partial<DriveQueryOptions>): FilesState {
  if (Object.entries(patch).every(([key, value]) => state.query[key as keyof DriveQueryOptions] === value)) {
    return state;
  }
  return beginRetryInitial({ ...state, query: { ...state.query, ...patch } });
}

export function beginRetryInitial(state: FilesState): FilesState {
  const nextEpoch = state.requestEpoch + 1;
  const scope: RequestScope = {
    sessionId: state.sessionId,
    parentId: state.parentId,
    facet: state.facet,
    epoch: nextEpoch,
    cursor: undefined,
    kind: "initial",
    query: state.query,
  };
  return {
    ...state,
    items: [],
    localRefreshItems: undefined,
    selectedIds: [],
    selectionAnchorId: null,
    requestEpoch: nextEpoch,
    collectionEpoch: nextEpoch,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    error: null,
  };
}

/** BRW-B12/B15: refresh an open scope without clearing UI state. */
export function beginLocalRefresh(
  state: FilesState,
  options?: { localOnly?: boolean; silent?: boolean },
): FilesState {
  if (state.inFlight !== null) return state;
  const nextEpoch = state.requestEpoch + 1;
  return {
    ...state,
    requestEpoch: nextEpoch,
    localRefreshItems: undefined,
    inFlight: {
      sessionId: state.sessionId, parentId: state.parentId, facet: state.facet,
      epoch: nextEpoch, cursor: undefined, kind: "initial", query: state.query,
      localOnly: options?.localOnly ?? true,
      preserveVisible: true,
      silent: options?.silent ?? false,
    },
    error: null,
  };
}

/**
 * BRW-B16.3: leaving a folder back to the facet list. With the BRW-B15 snapshot the
 * rows paint instantly, then one silent revalidation runs; without it the facet list
 * re-requests page 1. Epochs keep advancing from the live state, never the snapshot.
 */
export function restoreFacetList(
  current: FilesState,
  snapshot: FilesState | null,
  fallbackDisplay?: { query?: Partial<DriveQueryOptions>; viewMode?: CollectionViewMode },
): FilesState {
  if (!current.facet) return current;
  if (snapshot && snapshot.facet === current.facet) {
    const epochBase = Math.max(current.requestEpoch, snapshot.requestEpoch);
    return beginLocalRefresh(
      {
        ...snapshot,
        selectedIds: [],
        selectionAnchorId: null,
        inFlight: null,
        requestEpoch: epochBase,
        collectionEpoch: Math.max(current.collectionEpoch, snapshot.collectionEpoch, epochBase),
      },
      { localOnly: false, silent: true },
    );
  }
  return beginDirectoryNavigation(current, {
    parentId: null,
    breadcrumbs: [{ id: null, name: facetTitle(current.facet) }],
    ...fallbackDisplay,
  });
}

export function beginLoadMore(state: FilesState, retry = false): FilesState {
  if (
    state.inFlight !== null ||
    state.nextCursor === null ||
    (retry ? state.paginationStatus !== "append_error" || state.error?.retry !== "manual" : state.paginationStatus !== "has_more")
  ) {
    return state;
  }

  const cursor = state.nextCursor;
  if (state.seenCursors.includes(cursor)) {
    return {
      ...state,
      nextCursor: null,
      paginationStatus: "stopped_duplicate_cursor",
      error: {
        code: "duplicate_cursor",
        messageKey: "drive.duplicate_cursor",
        retry: "none",
      },
    };
  }

  const nextEpoch = state.requestEpoch + 1;
  const scope: RequestScope = {
    sessionId: state.sessionId,
    parentId: state.parentId,
    facet: state.facet,
    epoch: nextEpoch,
    cursor,
    kind: "append",
    localOnly: cursor.startsWith("lf1:"),
    query: state.query,
  };
  return {
    ...state,
    requestEpoch: nextEpoch,
    inFlight: scope,
    paginationStatus: "loading_more",
    error: null,
  };
}

export type FilesOutcome =
  | { ok: true; data: unknown }
  | { ok: false; error: unknown };

export function settleFilesRequest(
  state: FilesState,
  scope: RequestScope,
  outcome: FilesOutcome,
): { state: FilesState; notifySessionChanged: boolean } {
  // FE-01-PR-04 fence: check active scope BEFORE handling ANY success or failure (including session_changed)
  if (!isMatchingRequestScope(state, scope)) {
    return { state, notifySessionChanged: false };
  }

  const parsed = outcome.ok ? parseDriveListOutput(outcome.data) : null;
  if (!parsed) {
    const parsedError: DrivePortError = outcome.ok
      ? { code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" }
      : parseDrivePortError(outcome.error);
    // R59-C: session_changed is NOT a reload trigger on an append; real session changes arrive
    // through the session channel, and a continuation failure must never wipe the loaded view.
    const reload = ["invalid_input", "invalid_cursor", "drive_pagination_limit"].includes(parsedError.code);
    if (scope.kind === "initial") {
      if (scope.preserveVisible) {
        if (scope.silent) {
          return {
            state: { ...state, inFlight: null },
            notifySessionChanged: parsedError.code === "session_changed",
          };
        }
        return {
          state: {
            ...state, inFlight: null, paginationStatus: "append_error", error: parsedError,
          },
          notifySessionChanged: parsedError.code === "session_changed",
        };
      }
      return {
        state: {
          ...state,
          inFlight: null,
          items: [],
    localRefreshItems: undefined,
          selectedIds: [],
          selectionAnchorId: null,
          nextCursor: null,
          loadStatus: "error",
          paginationStatus: "idle",
          error: parsedError,
        },
        notifySessionChanged: parsedError.code === "session_changed",
      };
    }

    return {
      state: {
        ...state,
        inFlight: null,
        paginationStatus: reload ? "reload_required" : "append_error",
        nextCursor: reload ? null : state.nextCursor,
        error: {
          ...parsedError,
          messageKey:
            parsedError.messageKey === "drive.load_failed"
              ? "drive.append_failed"
              : parsedError.messageKey,
          // The inline append-error row always offers 重试; only a dead cursor falls back to 重新载入首屏.
          retry: reload ? parsedError.retry : "manual",
        },
      },
      notifySessionChanged: false,
    };
  }

  if (scope.kind === "initial") {
    const deduped = dedupeEntries([], parsed.items);
    if (scope.preserveVisible) {
      if (scope.localOnly && parsed.nextCursor?.startsWith("lf1:")) {
        return { state: { ...state, inFlight: null, localRefreshItems: deduped,
          seenCursors: [], nextCursor: parsed.nextCursor, paginationStatus: "has_more", error: null }, notifySessionChanged: false };
      }
      const reconciled = reconcileEntries(state.items, deduped);
      const projected = projectPending(state, reconciled);
      const visible = projected.items;
      const liveIds = new Set(visible.map((item) => item.id));
      return {
        state: {
          ...state, ...projected, inFlight: null, items: visible, localRefreshItems: undefined,
          selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
          seenCursors: [], nextCursor: parsed.nextCursor,
          loadStatus: reconciled.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
          paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more", error: null,
        }, notifySessionChanged: false,
      };
    }
    return {
      state: {
        ...state,
        inFlight: null,
        ...projectPending(state, deduped),
        selectedIds: [],
        selectionAnchorId: null,
        seenCursors: [],
        nextCursor: parsed.nextCursor,
        loadStatus: deduped.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }

  if (scope.cursor?.startsWith("lf1:") && state.localRefreshItems) {
    const accumulated = dedupeEntries(state.localRefreshItems, parsed.items);
    const seenCursors = [...state.seenCursors, scope.cursor];
    if (parsed.nextCursor) {
      return { state: { ...state, inFlight: null, localRefreshItems: accumulated, seenCursors,
        nextCursor: parsed.nextCursor, paginationStatus: "has_more", error: null }, notifySessionChanged: false };
    }
    const reconciled = reconcileEntries(state.items, accumulated);
    const projected = projectPending(state, reconciled);
    const liveIds = new Set(projected.items.map(item => item.id));
    return { state: { ...state, ...projected, inFlight: null, localRefreshItems: undefined,
      selectedIds: state.selectedIds.filter(id => liveIds.has(id)), seenCursors, nextCursor: null,
      loadStatus: reconciled.length ? "ready" : "empty", paginationStatus: "exhausted", error: null }, notifySessionChanged: false };
  }

  const nextSeen =
    scope.cursor && !state.seenCursors.includes(scope.cursor)
      ? [...state.seenCursors, scope.cursor]
      : state.seenCursors;
  if (scope.cursor?.startsWith(LOCAL_RECONCILE_CURSOR_PREFIX) || scope.cursor?.startsWith("ls1:")) {
    const reconciled = reconcileEntries(state.items, parsed.items);
    const projected = projectPending(state, reconciled);
    const visible = projected.items;
    const liveIds = new Set(visible.map((item) => item.id));
    return {
      state: {
        ...state, ...projected,
        inFlight: null,
        items: visible,
        selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
        seenCursors: nextSeen,
        nextCursor: parsed.nextCursor,
        loadStatus: reconciled.length === 0 ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }
  const merged = sortDriveEntries(dedupeEntries(state.items, parsed.items), state.query);
  const duplicateCursor =
    parsed.nextCursor !== null && nextSeen.includes(parsed.nextCursor);

  if (duplicateCursor) {
    return {
      state: {
        ...state,
        inFlight: null,
        ...projectPending(state, merged),
        seenCursors: nextSeen,
        nextCursor: null,
        paginationStatus: "stopped_duplicate_cursor",
        error: {
          code: "duplicate_cursor",
          messageKey: "drive.duplicate_cursor",
          retry: "none",
        },
      },
      notifySessionChanged: false,
    };
  }

  return {
    state: {
      ...state,
      inFlight: null,
      ...projectPending(state, merged),
      loadStatus: merged.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
      seenCursors: nextSeen,
      nextCursor: parsed.nextCursor,
      paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
      error: null,
    },
    notifySessionChanged: false,
  };
}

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
  operation: import("../../../domain/pendingOverlay").PendingOperationInput<DriveEntry>,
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
