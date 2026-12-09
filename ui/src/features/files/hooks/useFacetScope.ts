import { useEffect, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { beginLocalRefresh, createInitialFilesState } from "../state/reducer";
import { clearFacetSnapshots, readFacetSnapshot } from "../state/facetSnapshots";
import { folderDisplayKey } from "../state/displayModeMemory";
import type { DriveFacet, DrivePortError, FilesState } from "../state/types";
import type { DriveDisplayModesController } from "../state/displayModeMemory";

interface ViewState {
  files: FilesState;
  sessionChangedError: { error: DrivePortError; epoch: number } | null;
}

interface UseFacetScopeOptions {
  sessionId: string;
  facet: DriveFacet | null;
  lastExecutedScopeRef: MutableRefObject<string | null>;
  lastFacetPropRef: MutableRefObject<DriveFacet | null>;
  lastSessionPropRef: MutableRefObject<string>;
  setViewState: Dispatch<SetStateAction<ViewState>>;
  displayModes?: DriveDisplayModesController;
  restoreScrollTop?: (top: number, rows: number) => void;
}

/** Resets the collection exactly once when its session or recent/starred scope changes. */
export function useFacetScope({
  sessionId,
  facet,
  lastExecutedScopeRef,
  lastFacetPropRef,
  lastSessionPropRef,
  setViewState,
  displayModes,
  restoreScrollTop,
}: UseFacetScopeOptions) {
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) return;
    const previousSessionId = lastSessionPropRef.current;
    lastSessionPropRef.current = sessionId;
    lastFacetPropRef.current = facet;
    lastExecutedScopeRef.current = null;
    // A session transition must not evict another account's warm facet paints.
    clearFacetSnapshots(previousSessionId);
    const snapshot = readFacetSnapshot(sessionId, facet);
    if (snapshot) {
      restoreScrollTop?.(snapshot.scrollTop, snapshot.state.items.length);
      setViewState({
        files: beginLocalRefresh(
          { ...snapshot.state, selectedIds: [], selectionAnchorId: null, inFlight: null },
          { localOnly: false, silent: true },
        ),
        sessionChangedError: null,
      });
      return;
    }
    restoreScrollTop?.(0, 0);
    const resolved = displayModes?.resolve(folderDisplayKey(null, facet));
    setViewState({
      files: createInitialFilesState(sessionId, facet, resolved ? {
        query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
        viewMode: resolved.viewMode,
      } : undefined),
      sessionChangedError: null,
    });
  }, [displayModes, facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, restoreScrollTop, sessionId, setViewState]);

  useEffect(() => {
    if (lastFacetPropRef.current === facet) return;
    lastFacetPropRef.current = facet;
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    // BRW-B21a: every sidebar destination paints its snapshot while switching —
    // the drive root included — so a page switch never renders an empty frame.
    const snapshot = readFacetSnapshot(sessionId, facet);
    if (snapshot) {
      restoreScrollTop?.(snapshot.scrollTop, snapshot.state.items.length);
      setViewState({
        files: beginLocalRefresh(
          { ...snapshot.state, selectedIds: [], selectionAnchorId: null, inFlight: null },
          { localOnly: false, silent: true },
        ),
        sessionChangedError: null,
      });
      return;
    }
    restoreScrollTop?.(0, 0);
    const resolved = displayModes?.resolve(folderDisplayKey(null, facet));
    setViewState({
      files: createInitialFilesState(sessionId, facet, resolved ? {
        query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
        viewMode: resolved.viewMode,
      } : undefined),
      sessionChangedError: null,
    });
  }, [displayModes, facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, restoreScrollTop, sessionId, setViewState]);
}
