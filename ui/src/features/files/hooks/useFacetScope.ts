import { useEffect, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { createInitialFilesState } from "../state/reducer";
import { folderDisplayKey } from "../state/displayModeMemory";
import type { DriveFacet, DrivePortError, FilesState } from "../state/types";
import type { DriveDisplayModesController } from "../../../app/hooks/useDriveDisplayModes";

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
}: UseFacetScopeOptions) {
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) return;
    lastSessionPropRef.current = sessionId;
    lastFacetPropRef.current = facet;
    lastExecutedScopeRef.current = null;
    const resolved = displayModes?.resolve(folderDisplayKey(null, facet));
    setViewState({
      files: createInitialFilesState(sessionId, facet, resolved ? {
        query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
        viewMode: resolved.viewMode,
      } : undefined),
      sessionChangedError: null,
    });
  }, [displayModes, facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, sessionId, setViewState]);

  useEffect(() => {
    if (lastFacetPropRef.current === facet) return;
    lastFacetPropRef.current = facet;
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    const resolved = displayModes?.resolve(folderDisplayKey(null, facet));
    setViewState({
      files: createInitialFilesState(sessionId, facet, resolved ? {
        query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
        viewMode: resolved.viewMode,
      } : undefined),
      sessionChangedError: null,
    });
  }, [displayModes, facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, sessionId, setViewState]);
}
