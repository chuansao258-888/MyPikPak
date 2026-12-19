import type { DrivePortError, FilesState, RequestScope } from "../types";
import { parseDriveListOutput, parseDrivePortError } from "../parse";
import { LOCAL_RECONCILE_CURSOR_PREFIX, dedupeEntries, projectPending, reconcileEntries, sortDriveEntries } from "./helpers";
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
      // BRW-B18-R2: a restore revalidation covers only the response's first page; rows the
      // listing already has past that coverage stay (in order) with the current cursor, so
      // loaded pages never collapse. Only in-range rows the server dropped are removed.
      let merged = reconciled;
      let mergedCursor = parsed.nextCursor;
      if (scope.keepTailPages && parsed.nextCursor !== null) {
        const responseIds = new Set(deduped.map((item) => item.id));
        let coveredTo = -1;
        state.items.forEach((item, index) => {
          if (responseIds.has(item.id)) coveredTo = index;
        });
        const tail = state.items.slice(coveredTo + 1).filter((item) => !responseIds.has(item.id));
        if (tail.length > 0) {
          merged = [...reconciled, ...tail];
          mergedCursor = state.nextCursor;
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
          seenCursors: [], nextCursor: mergedCursor,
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

  if (scope.cursor?.startsWith("lf1:") && state.localRefreshItems) {
    const accumulated = dedupeEntries(state.localRefreshItems, parsed.items);
    const seenCursors = [...state.seenCursors, scope.cursor];
    if (parsed.nextCursor) {
      return { state: { ...state, inFlight: null, localRefreshItems: accumulated, seenCursors,
        nextCursor: parsed.nextCursor, paginationStatus: "has_more", error: null }, notifySessionChanged: false };
    }
    const reconciled = reconcileEntries(state.items, accumulated);
    const floored = applyRecentCreatedFloor(state, reconciled);
    const flooredState = { ...state, ...floored };
    const projected = projectPending(flooredState, floored.items);
    const liveIds = new Set(projected.items.map(item => item.id));
    return { state: { ...flooredState, ...projected, inFlight: null, localRefreshItems: undefined,
      selectedIds: state.selectedIds.filter(id => liveIds.has(id)), seenCursors, nextCursor: null,
      loadStatus: floored.items.length ? "ready" : "empty", paginationStatus: "exhausted", error: null }, notifySessionChanged: false };
  }

  const nextSeen =
    scope.cursor && !state.seenCursors.includes(scope.cursor)
      ? [...state.seenCursors, scope.cursor]
      : state.seenCursors;
  if (scope.cursor?.startsWith(LOCAL_RECONCILE_CURSOR_PREFIX) || scope.cursor?.startsWith("ls1:")) {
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
  const duplicateCursor =
    parsed.nextCursor !== null && nextSeen.includes(parsed.nextCursor);

  if (duplicateCursor) {
    return {
      state: {
        ...floorState,
        inFlight: null,
        ...projectPending(floorState, flooredMerged),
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

