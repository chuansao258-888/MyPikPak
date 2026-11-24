import { useEffect, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import { createInitialFilesState } from "../state/reducer";
import type { DriveFacet, DrivePortError, FilesState } from "../state/types";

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
}

/** Resets the collection exactly once when its session or recent/starred scope changes. */
export function useFacetScope({
  sessionId,
  facet,
  lastExecutedScopeRef,
  lastFacetPropRef,
  lastSessionPropRef,
  setViewState,
}: UseFacetScopeOptions) {
  useEffect(() => {
    if (lastSessionPropRef.current === sessionId) return;
    lastSessionPropRef.current = sessionId;
    lastFacetPropRef.current = facet;
    lastExecutedScopeRef.current = null;
    setViewState({
      files: createInitialFilesState(sessionId, facet),
      sessionChangedError: null,
    });
  }, [facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, sessionId, setViewState]);

  useEffect(() => {
    if (lastFacetPropRef.current === facet) return;
    lastFacetPropRef.current = facet;
    lastSessionPropRef.current = sessionId;
    lastExecutedScopeRef.current = null;
    setViewState({
      files: createInitialFilesState(sessionId, facet),
      sessionChangedError: null,
    });
  }, [facet, lastExecutedScopeRef, lastFacetPropRef, lastSessionPropRef, sessionId, setViewState]);
}
