import {
  appendSeenCursor,
  duplicateCursorError,
  failedAppendRequestState,
  failedInitialRequestState,
  isDuplicateCursor,
} from "../../../../domain/requestScope";
import type { DrivePortError, FilesState, RequestScope } from "../types";
import { parseDriveListOutput, parseDrivePortError } from "../parse";
import { listingContinuation, dedupeEntries, projectPending, reconcileEntries, sortDriveEntries } from "./helpers";
import { isMatchingRequestScope } from "./state";
import { applyRecentCreatedFloor } from "./operations";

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
            ...state, inFlight: null, paginationStatus: "refresh_error", error: parsedError,
          },
          notifySessionChanged: parsedError.code === "session_changed",
        };
      }
      return {
        state: { ...failedInitialRequestState(state, parsedError), localRefreshItems: undefined },
        notifySessionChanged: parsedError.code === "session_changed",
      };
    }

    return {
      state: failedAppendRequestState(
        state,
        {
          ...parsedError,
          messageKey:
            parsedError.messageKey === "drive.load_failed"
              ? "drive.append_failed"
              : parsedError.messageKey,
          // The inline append-error row always offers 重试; only a dead cursor falls back to 重新载入首屏.
          retry: reload ? parsedError.retry : "manual",
        },
        reload,
      ),
      notifySessionChanged: false,
    };
  }

  if (scope.kind === "initial") {
    const deduped = dedupeEntries([], parsed.items);
    if (scope.preserveVisible) {
      // Refreshes keep the current rows while collecting index pages. A reconcile
      // chain paints its index snapshot now and replaces it with the cloud result.
      const continuation = listingContinuation(parsed.nextCursor);
      if (continuation && (scope.localOnly || (scope.reconcileInPlace && continuation === "local"))) {
        return { state: { ...state, inFlight: null, localRefreshItems: deduped,
          seenCursors: [], nextCursor: parsed.nextCursor, paginationStatus: "has_more", error: null }, notifySessionChanged: false };
      }
      const reconciled = reconcileEntries(state.items, deduped);
      // BRW-B18-R2: a restore revalidation covers only the response's first page; rows the
      // listing already has past that coverage stay (in order) with the current cursor, so
      // loaded pages never collapse. Only in-range rows the server dropped are removed.
      let merged = reconciled;
      let mergedCursor = parsed.nextCursor;
      let mergedSeen: typeof state.seenCursors = [];
      // An opaque head cursor does not identify a replacement chain. Rows after
      // the last shared ID are outside the demonstrated coverage of that head.
      const partialServerHead = scope.reconcileInPlace && continuation === "server";
      if (partialServerHead || (scope.keepTailPages && continuation)) {
        const responseIds = new Set(deduped.map((item) => item.id));
        let coveredTo = -1;
        state.items.forEach((item, index) => {
          if (responseIds.has(item.id)) coveredTo = index;
        });
        const tail = state.items.slice(coveredTo + 1).filter((item) => !responseIds.has(item.id));
        if (tail.length > 0) {
          merged = [...reconciled, ...tail];
          mergedCursor = state.nextCursor;
          if (partialServerHead) mergedSeen = state.seenCursors;
        }
      }
      const floored = applyRecentCreatedFloor(state, merged);
      const flooredState = { ...state, ...floored };
      const projected = projectPending(flooredState, floored.items);
      const visible = projected.items;
      const liveIds = new Set(visible.map((item) => item.id));
      return {
        state: {
          ...flooredState, ...projected, inFlight: null, items: visible, localRefreshItems: undefined,
          selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
          selectionAnchorId: state.selectionAnchorId && liveIds.has(state.selectionAnchorId) ? state.selectionAnchorId : null,
          seenCursors: mergedSeen, nextCursor: mergedCursor,
          loadStatus: merged.length === 0 && mergedCursor === null ? "empty" : "ready",
          paginationStatus: mergedCursor === null ? "exhausted" : "has_more", error: null,
        }, notifySessionChanged: false,
      };
    }
    const floored = applyRecentCreatedFloor(state, deduped);
    const flooredState = { ...state, ...floored };
    return {
      state: {
        ...flooredState,
        inFlight: null,
        ...projectPending(flooredState, floored.items),
        selectedIds: [],
        selectionAnchorId: null,
        seenCursors: [],
        nextCursor: parsed.nextCursor,
        loadStatus: floored.items.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }

  const nextSeen = appendSeenCursor(state.seenCursors, scope.cursor);
  const replacesPage = listingContinuation(scope.cursor) === "reconcile";
  if (scope.localOnly && state.localRefreshItems) {
    if (isDuplicateCursor(parsed.nextCursor, nextSeen)) {
      return { state: { ...state, inFlight: null, localRefreshItems: undefined, seenCursors: nextSeen,
        nextCursor: null, paginationStatus: "stopped_duplicate_cursor", error: duplicateCursorError() },
        notifySessionChanged: false };
    }
    const accumulated = dedupeEntries(state.localRefreshItems, parsed.items);
    if (parsed.nextCursor) {
      return { state: { ...state, inFlight: null, localRefreshItems: accumulated, seenCursors: nextSeen,
        nextCursor: parsed.nextCursor, paginationStatus: "has_more", error: null }, notifySessionChanged: false };
    }
    const reconciled = reconcileEntries(state.items, accumulated);
    const floored = applyRecentCreatedFloor(state, reconciled);
    const flooredState = { ...state, ...floored };
    const projected = projectPending(flooredState, floored.items);
    const liveIds = new Set(projected.items.map(item => item.id));
    return { state: { ...flooredState, ...projected, inFlight: null, localRefreshItems: undefined,
      selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
      selectionAnchorId: state.selectionAnchorId && liveIds.has(state.selectionAnchorId) ? state.selectionAnchorId : null,
      seenCursors: nextSeen, nextCursor: null,
      loadStatus: floored.items.length ? "ready" : "empty", paginationStatus: "exhausted", error: null }, notifySessionChanged: false };
  }

  if (replacesPage) {
    const reconciled = reconcileEntries(state.items, parsed.items);
    const floored = applyRecentCreatedFloor(state, reconciled);
    const flooredState = { ...state, ...floored };
    const projected = projectPending(flooredState, floored.items);
    const visible = projected.items;
    const liveIds = new Set(visible.map((item) => item.id));
    return {
      state: {
        ...flooredState, ...projected,
        inFlight: null,
        items: visible,
        selectedIds: state.selectedIds.filter((id) => liveIds.has(id)),
        selectionAnchorId: state.selectionAnchorId && liveIds.has(state.selectionAnchorId) ? state.selectionAnchorId : null,
        seenCursors: nextSeen,
        nextCursor: parsed.nextCursor,
        loadStatus: floored.items.length === 0 ? "empty" : "ready",
        paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
        error: null,
      },
      notifySessionChanged: false,
    };
  }
  const merged = sortDriveEntries(dedupeEntries(state.items, parsed.items), state.query);
  const floorApplied = applyRecentCreatedFloor(state, merged);
  const flooredMerged = floorApplied.items;
  const floorState = { ...state, ...floorApplied };
  const duplicateCursor = isDuplicateCursor(parsed.nextCursor, nextSeen);

  if (duplicateCursor) {
    return {
      state: {
        ...floorState,
        inFlight: null,
        ...projectPending(floorState, flooredMerged),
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
      ...floorState,
      inFlight: null,
      ...projectPending(floorState, flooredMerged),
      loadStatus: flooredMerged.length === 0 && parsed.nextCursor === null ? "empty" : "ready",
      seenCursors: nextSeen,
      nextCursor: parsed.nextCursor,
      paginationStatus: parsed.nextCursor === null ? "exhausted" : "has_more",
      error: null,
    },
    notifySessionChanged: false,
  };
}

