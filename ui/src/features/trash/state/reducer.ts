import type { CollectionViewMode } from "../../../components";
import type {
  BatchItemResult,
  TrashEntry,
  TrashListOutput,
  TrashRequestScope,
  TrashState,
} from "./types";
import type { DriveCategory, DrivePortError } from "../../../domain/drive";

const VALID_CATEGORIES = new Set<DriveCategory>([
  "folder",
  "video",
  "image",
  "audio",
  "doc",
  "archive",
  "other",
]);

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function parseTrashPortError(raw: unknown): DrivePortError {
  if (!isRecord(raw)) {
    return {
      code: "trash_error",
      messageKey: "trash.load_failed",
      retry: "manual",
    };
  }
  const code = typeof raw.code === "string" && raw.code.length > 0 ? raw.code : "trash_error";
  const messageKey =
    typeof raw.messageKey === "string" && raw.messageKey.length > 0
      ? raw.messageKey
      : "trash.load_failed";
  const retry =
    raw.retry === "none" || raw.retry === "manual" || raw.retry === "reconcile"
      ? raw.retry
      : "manual";
  const operationId = typeof raw.operationId === "string" ? raw.operationId : undefined;
  return operationId ? { code, messageKey, retry, operationId } : { code, messageKey, retry };
}

function parseTrashEntry(raw: unknown): TrashEntry | null {
  if (!isRecord(raw)) {
    return null;
  }
  if (
    typeof raw.id !== "string" ||
    raw.id.trim().length === 0 ||
    typeof raw.name !== "string" ||
    (raw.kind !== "folder" && raw.kind !== "file") ||
    typeof raw.category !== "string" ||
    !VALID_CATEGORIES.has(raw.category as DriveCategory)
  ) {
    return null;
  }

  let sizeBytes: number | null;
  if (raw.sizeBytes === null) {
    sizeBytes = null;
  } else if (typeof raw.sizeBytes === "number" && Number.isSafeInteger(raw.sizeBytes) && raw.sizeBytes >= 0) {
    sizeBytes = raw.sizeBytes;
  } else {
    return null;
  }

  let deletedAt: string | null;
  if (raw.deletedAt === null) {
    deletedAt = null;
  } else if (typeof raw.deletedAt === "string") {
    deletedAt = raw.deletedAt;
  } else {
    return null;
  }

  const optionalStringOrNull = (value: unknown): string | null => {
    if (value === null) return null;
    return typeof value === "string" ? value : null;
  };

  return {
    id: raw.id,
    name: raw.name,
    kind: raw.kind,
    category: raw.category as DriveCategory,
    sizeBytes,
    deletedAt,
    originalParentId: optionalStringOrNull(raw.originalParentId),
    originalPathLabel: typeof raw.originalPathLabel === "string" ? raw.originalPathLabel : "",
    retentionLabel: optionalStringOrNull(raw.retentionLabel),
  };
}

export function parseTrashListOutput(raw: unknown): TrashListOutput | null {
  if (!isRecord(raw) || !Array.isArray(raw.items)) {
    return null;
  }
  if (raw.nextCursor !== null && typeof raw.nextCursor !== "string") {
    return null;
  }
  if (typeof raw.nextCursor === "string" && raw.nextCursor.trim().length === 0) {
    return null;
  }
  if (
    typeof raw.discoveredTotalCount !== "number" ||
    !Number.isSafeInteger(raw.discoveredTotalCount) ||
    raw.discoveredTotalCount < 0 ||
    typeof raw.scopeEpoch !== "number" ||
    !Number.isSafeInteger(raw.scopeEpoch)
  ) {
    return null;
  }

  const parsedItems: TrashEntry[] = [];
  for (const item of raw.items) {
    const entry = parseTrashEntry(item);
    if (!entry) {
      return null;
    }
    parsedItems.push(entry);
  }

  return {
    items: parsedItems,
    nextCursor: raw.nextCursor,
    discoveredTotalCount: raw.discoveredTotalCount,
    scopeEpoch: raw.scopeEpoch,
  };
}

export function createInitialTrashState(sessionId: string): TrashState {
  return {
    sessionId,
    viewMode: "list",
    items: [],
    selectedIds: [],
    selectionAnchorId: null,
    requestEpoch: 1,
    inFlight: null,
    seenCursors: [],
    nextCursor: null,
    // STU-B04: wait for the persisted snapshot before deciding between
    // snapshot paint and the regular loading state.
    loadStatus: "hydrating",
    paginationStatus: "idle",
    error: null,
    discoveredTotalCount: 0,
    scopeEpoch: 0,
  };
}

export function isMatchingTrashScope(state: TrashState, scope: TrashRequestScope): boolean {
  return (
    state.inFlight !== null &&
    state.sessionId === scope.sessionId &&
    state.requestEpoch === scope.epoch &&
    state.inFlight.cursor === scope.cursor &&
    state.inFlight.kind === scope.kind
  );
}

export function beginTrashRetryInitial(state: TrashState): TrashState {
  const nextEpoch = state.requestEpoch + 1;
  const scope: TrashRequestScope = {
    sessionId: state.sessionId,
    epoch: nextEpoch,
    cursor: undefined,
    kind: "initial",
  };
  return {
    ...state,
    items: [],
    selectedIds: [],
    selectionAnchorId: null,
    requestEpoch: nextEpoch,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    loadStatus: "loading",
    paginationStatus: "idle",
    error: null,
  };
}

/** TRH-B01: re-entry/refresh keeps the visible rows and settles page 1 in place. */
export function beginTrashRefresh(state: TrashState, silent = false): TrashState {
  const nextEpoch = state.requestEpoch + 1;
  const scope: TrashRequestScope = {
    sessionId: state.sessionId,
    epoch: nextEpoch,
    cursor: undefined,
    kind: "initial",
    rediscover: true,
    silent,
  };
  return {
    ...state,
    requestEpoch: nextEpoch,
    inFlight: scope,
    seenCursors: [],
    nextCursor: null,
    paginationStatus: "idle",
    error: null,
  };
}

/** STU-B04: paints the persisted first page, then revalidates silently. */
export function hydrateTrashSnapshot(state: TrashState, snapshot: TrashListOutput): TrashState {
  const items = dedupeTrashEntries([], snapshot.items);
  return beginTrashRefresh(
    {
      ...state,
      items,
      selectedIds: [],
      selectionAnchorId: null,
      discoveredTotalCount: snapshot.discoveredTotalCount,
      scopeEpoch: snapshot.scopeEpoch,
      loadStatus: items.length === 0 ? "empty" : "ready",
    },
    true,
  );
}

export function beginTrashLoadMore(state: TrashState, retry = false): TrashState {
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
  const scope: TrashRequestScope = {
    sessionId: state.sessionId,
    epoch: nextEpoch,
    cursor,
    kind: "append",
  };
  return {
    ...state,
    requestEpoch: nextEpoch,
    inFlight: scope,
    paginationStatus: "loading_more",
    error: null,
  };
}

export type TrashOutcome =
  | { ok: true; data: unknown }
  | { ok: false; error: unknown };

function dedupeTrashEntries(existing: readonly TrashEntry[], incoming: readonly TrashEntry[]): TrashEntry[] {
  const seen = new Set(existing.map((item) => item.id));
  const result = [...existing];
  for (const item of incoming) {
    if (!seen.has(item.id)) {
      seen.add(item.id);
      result.push(item);
    }
  }
  return result;
}

export function settleTrashRequest(
  state: TrashState,
  scope: TrashRequestScope,
  outcome: TrashOutcome,
): { state: TrashState; notifySessionChanged: boolean } {
  if (!isMatchingTrashScope(state, scope)) {
    return { state, notifySessionChanged: false };
  }

  const parsed = outcome.ok ? parseTrashListOutput(outcome.data) : null;
  if (!parsed) {
    const parsedError: DrivePortError = outcome.ok
      ? { code: "trash_invalid_response", messageKey: "trash.invalid_response", retry: "none" }
      : parseTrashPortError(outcome.error);
    const reload = ["session_changed", "invalid_input", "drive_pagination_limit", "trash_scope_limit"].includes(parsedError.code);
    if (scope.kind === "initial") {
      // STU-B04: a failed revalidation keeps the snapshot/visible rows and
      // shows no error. Only an initial read with nothing to paint fails loudly.
      if (state.loadStatus === "ready" || state.loadStatus === "empty") {
        return {
          state: {
            ...state,
            inFlight: null,
            paginationStatus: "idle",
            error: scope.silent ? null : parsedError,
          },
          notifySessionChanged: parsedError.code === "session_changed",
        };
      }
      return {
        state: {
          ...state,
          inFlight: null,
          items: [],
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
            parsedError.messageKey === "trash.load_failed"
              ? "trash.append_failed"
              : parsedError.messageKey,
        },
      },
      notifySessionChanged: parsedError.code === "session_changed",
    };
  }

  if (scope.kind === "initial") {
    const deduped = dedupeTrashEntries([], parsed.items);
    const surviving = new Set(deduped.map((item) => item.id));
    const silent = scope.silent === true;
    return {
      state: {
        ...state,
        inFlight: null,
        items: deduped,
        selectedIds: silent ? state.selectedIds.filter((id) => surviving.has(id)) : [],
        selectionAnchorId:
          silent && state.selectionAnchorId !== null && surviving.has(state.selectionAnchorId)
            ? state.selectionAnchorId
            : null,
        seenCursors: [],
        nextCursor: parsed.nextCursor,
        loadStatus: deduped.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
        discoveredTotalCount: parsed.discoveredTotalCount,
        scopeEpoch: parsed.scopeEpoch,
      },
      notifySessionChanged: false,
    };
  }

  const nextSeen =
    scope.cursor && !state.seenCursors.includes(scope.cursor)
      ? [...state.seenCursors, scope.cursor]
      : state.seenCursors;
  const merged = dedupeTrashEntries(state.items, parsed.items);
  const duplicateCursor =
    parsed.nextCursor !== null && nextSeen.includes(parsed.nextCursor);

  if (duplicateCursor) {
    return {
      state: {
        ...state,
        inFlight: null,
        items: merged,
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
      items: merged,
      loadStatus: merged.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
      seenCursors: nextSeen,
      nextCursor: parsed.nextCursor,
      paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
      error: null,
      discoveredTotalCount: parsed.discoveredTotalCount,
      scopeEpoch: parsed.scopeEpoch,
    },
    notifySessionChanged: false,
  };
}

export function setTrashViewMode(state: TrashState, viewMode: CollectionViewMode): TrashState {
  if (state.viewMode === viewMode) {
    return state;
  }
  return { ...state, viewMode };
}

export function selectTrashEntry(
  state: TrashState,
  entryId: string,
  modifiers: { additive: boolean; range: boolean },
): TrashState {
  const target = state.items.findIndex((item) => item.id === entryId);
  if (target < 0) {
    return state;
  }
  const anchor = state.selectionAnchorId === null ? -1 : state.items.findIndex((item) => item.id === state.selectionAnchorId);
  if (modifiers.range && anchor >= 0) {
    const ids = state.items.slice(Math.min(anchor, target), Math.max(anchor, target) + 1).map((item) => item.id);
    return { ...state, selectedIds: modifiers.additive ? [...new Set([...state.selectedIds, ...ids])] : ids };
  }
  if (!modifiers.additive) {
    return { ...state, selectedIds: [entryId], selectionAnchorId: entryId };
  }
  const exists = state.selectedIds.includes(entryId);
  return {
    ...state,
    selectedIds: exists
      ? state.selectedIds.filter((id) => id !== entryId)
      : [...state.selectedIds, entryId],
    selectionAnchorId: entryId,
  };
}

export function toggleSelectAllTrash(state: TrashState): TrashState {
  if (state.items.length === 0) {
    return state;
  }
  const allSelected =
    state.selectedIds.length === state.items.length &&
    state.items.every((item) => state.selectedIds.includes(item.id));
  return {
    ...state,
    selectedIds: allSelected ? [] : state.items.map((item) => item.id),
  };
}

export function removeTrashEntries(state: TrashState, entryIds: readonly string[]): TrashState {
  if (entryIds.length === 0) {
    return state;
  }
  const removed = new Set(entryIds);
  const items = state.items.filter((item) => !removed.has(item.id));
  const empty = items.length === 0 && state.nextCursor === null;
  return {
    ...state,
    items,
    selectedIds: empty ? [] : state.selectedIds.filter((id) => !removed.has(id)),
    selectionAnchorId:
      empty || (state.selectionAnchorId !== null && removed.has(state.selectionAnchorId))
        ? null
        : state.selectionAnchorId,
    loadStatus: empty ? "empty" : state.loadStatus,
    paginationStatus: empty ? "exhausted" : state.paginationStatus,
  };
}

/** B13: failed optimistic departures return only their original rows. */
export function restoreTrashEntries(state: TrashState, entries: readonly (TrashEntry & { optimisticIndex?: number })[]): TrashState {
  const existing = new Set(state.items.map((item) => item.id));
  const originals = entries.filter((item) => !existing.has(item.id));
  // Callers snapshot selected rows in the rendered order.  Restore their positions rather
  // than imposing a client-side name order that differs from the authoritative trash list.
  const positions = new Map(entries.map((item, index) => [item.id, item.optimisticIndex ?? index]));
  const items = [...state.items];
  for (const item of originals.sort((left, right) => (positions.get(left.id) ?? 0) - (positions.get(right.id) ?? 0))) {
    const index = Math.min(Math.max(positions.get(item.id) ?? items.length, 0), items.length);
    items.splice(index, 0, item);
  }
  return {
    ...state,
    items,
    loadStatus: originals.length > 0 ? "ready" : state.loadStatus,
  };
}

export function applyTrashDeleteResult(
  state: TrashState,
  results: readonly BatchItemResult[],
  newScopeEpoch: number,
  remainingTotalCount: number,
): TrashState {
  const removed = results
    .filter((item) => item.outcome === "succeeded")
    .map((item) => item.entryId);
  const afterRemove = removeTrashEntries(state, removed);
  if (remainingTotalCount === 0) {
    return {
      ...afterRemove,
      items: [],
      selectedIds: [],
      selectionAnchorId: null,
      loadStatus: "empty",
      paginationStatus: "exhausted",
      nextCursor: null,
      scopeEpoch: newScopeEpoch,
      discoveredTotalCount: 0,
    };
  }
  return {
    ...afterRemove,
    scopeEpoch: newScopeEpoch,
    discoveredTotalCount: remainingTotalCount,
  };
}

export function applyTrashEmptyResult(state: TrashState, newScopeEpoch: number): TrashState {
  return {
    ...state,
    items: [],
    selectedIds: [],
    selectionAnchorId: null,
    loadStatus: "empty",
    paginationStatus: "exhausted",
    nextCursor: null,
    seenCursors: [],
    inFlight: null,
    requestEpoch: state.requestEpoch + 1,
    scopeEpoch: newScopeEpoch,
    discoveredTotalCount: 0,
  };
}
