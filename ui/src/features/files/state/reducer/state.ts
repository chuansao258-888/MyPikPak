import type { CollectionViewMode } from "../../../../components";
import { zhCN } from "../../../../locales/zh-CN";
import { DEFAULT_QUERY } from "../types";
import { EMPTY_PENDING_OVERLAY } from "../../../../domain/pendingOverlay";
import type { DriveFacet, DriveQueryOptions, DriveEntry, FilesState, RequestScope } from "../types";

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
    pendingOverlay: EMPTY_PENDING_OVERLAY as import("../../../../domain/pendingOverlay").PendingOverlay<DriveEntry>,
    restorableTrash: null,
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

