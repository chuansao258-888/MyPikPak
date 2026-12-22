import type { CollectionViewMode } from "../../../components";
import type { DrivePortError } from "../../../domain/drive";
import {
  appendSeenCursor,
  beginAppendRequest,
  duplicateCursorError,
  failedAppendRequestState,
  failedInitialRequestState,
  isDuplicateCursor,
} from "../../../domain/requestScope";
import { toggleSelectAll } from "../../../domain/selection";
import { parseTrashListOutput, parseTrashPortError } from "./parse";
import type {
  BatchItemResult,
  TrashEntry,
  TrashListOutput,
  TrashRequestScope,
  TrashState,
} from "./types";

export { parseTrashListOutput, parseTrashPortError } from "./parse";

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
  return beginAppendRequest(state, retry, (current, epoch, cursor) => ({
    sessionId: current.sessionId,
    epoch,
    cursor,
    kind: "append",
  }));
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
        state: failedInitialRequestState(state, parsedError),
        notifySessionChanged: parsedError.code === "session_changed",
      };
    }

    return {
      state: failedAppendRequestState(
        state,
        {
          ...parsedError,
          messageKey:
            parsedError.messageKey === "trash.load_failed"
              ? "trash.append_failed"
              : parsedError.messageKey,
        },
        reload,
      ),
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

  const nextSeen = appendSeenCursor(state.seenCursors, scope.cursor);
  const merged = dedupeTrashEntries(state.items, parsed.items);
  const duplicateCursor = isDuplicateCursor(parsed.nextCursor, nextSeen);

  if (duplicateCursor) {
    return {
      state: {
        ...state,
        inFlight: null,
        items: merged,
        seenCursors: nextSeen,
        nextCursor: null,
        paginationStatus: "stopped_duplicate_cursor",
        error: duplicateCursorError(),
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
  return toggleSelectAll(state);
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
