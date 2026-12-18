import type { BreadcrumbItem, CollectionViewMode } from "../../../../components";
import type { DriveQueryOptions, FilesState, RequestScope } from "../types";
import { facetTitle } from "./state";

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
  // STU-B01 / BRW-B21 / BRW-B23: a sort or filter change supersedes any stale-query
  // in-flight request (bumping requestEpoch fences the old response) and paints the
  // local index under the new query at once; the hook schedules one silent network
  // revalidation after it settles, so a stalled reconcile can never blank the page.
  const next: FilesState = {
    ...state,
    query: { ...state.query, ...patch },
    selectedIds: [],
    selectionAnchorId: null,
    inFlight: null,
    localRefreshItems: undefined,
    seenCursors: [],
    nextCursor: null,
    paginationStatus: "idle",
  };
  if (state.loadStatus === "loading") {
    return beginRetryInitial(next);
  }
  return beginLocalRefresh(next, { localOnly: true, silent: true });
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
    restorableTrash: null,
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
  options?: { localOnly?: boolean; silent?: boolean; keepTailPages?: boolean },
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
      // BRW-B18-R2: a restore revalidation must not collapse already-loaded tail pages.
      keepTailPages: options?.keepTailPages,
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
        collectionEpoch: Math.max(current.collectionEpoch, snapshot.collectionEpoch, epochBase) + 1,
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

/**
 * BRW-B21a: re-clicking/resetting to the drive root paints its session snapshot and
 * runs one silent revalidation (same contract as restoreFacetList), so the sidebar
 * switch never renders an empty frame.
 */
export function restoreDriveRootList(current: FilesState, snapshot: FilesState): FilesState {
  const epochBase = Math.max(current.requestEpoch, snapshot.requestEpoch);
  return beginLocalRefresh(
    {
      ...snapshot,
      selectedIds: [],
      selectionAnchorId: null,
      inFlight: null,
      requestEpoch: epochBase,
      collectionEpoch: Math.max(current.collectionEpoch, snapshot.collectionEpoch, epochBase) + 1,
    },
    { localOnly: false, silent: true },
  );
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

