import { useEffect, useRef } from "react";
import { createInitialFilesState, settleFilesRequest } from "../state/reducer";
import { folderDisplayKey, type DriveDisplayModesController } from "../state/displayModeMemory";
import { peekFacetSnapshot, seedFacetSnapshot } from "../state/facetSnapshots";
import { DEFAULT_QUERY } from "../state/types";
import type { DriveFacet, DrivePort } from "../state/types";

interface UseFacetSnapshotPrefetchOptions {
  sessionId: string;
  drivePort: DrivePort;
  canList: boolean;
  displayModes?: DriveDisplayModesController;
}

const FACETS: DriveFacet[] = ["recent", "starred"];

/**
 * STU-B01: loads each facet's persisted first page once per session and seeds
 * the in-memory BRW-B15 snapshot, so the first Recent/Starred entry paints
 * rows with no loading state. The persisted read never touches the network.
 */
export function useFacetSnapshotPrefetch({
  sessionId,
  drivePort,
  canList,
  displayModes,
}: UseFacetSnapshotPrefetchOptions) {
  const inflight = useRef(new Set<string>());

  useEffect(() => {
    inflight.current.clear();
  }, [sessionId]);

  useEffect(() => {
    const read = drivePort.readFacetSnapshot;
    if (!read || !canList || !sessionId) return;
    if (displayModes && !displayModes.loaded) return;
    let cancelled = false;
    for (const facet of FACETS) {
      if (peekFacetSnapshot(sessionId, facet)) continue;
      const resolved = displayModes?.resolve(folderDisplayKey(null, facet));
      const query = {
        filterCategory: "all" as const,
        sortField: resolved?.sortField ?? DEFAULT_QUERY.sortField,
        sortDirection: resolved?.sortDirection ?? DEFAULT_QUERY.sortDirection,
        foldersFirst: resolved?.foldersFirst ?? DEFAULT_QUERY.foldersFirst,
      };
      const key = `${sessionId}|${facet}|${query.sortField}|${query.sortDirection}`;
      if (inflight.current.has(key)) continue;
      inflight.current.add(key);
      void read({
        facet,
        expectedSessionId: sessionId,
        filterCategory: query.filterCategory,
        sortField: query.sortField,
        sortDirection: query.sortDirection,
      })
        .then((snapshot) => {
          if (cancelled || !snapshot || snapshot.items.length === 0) return;
          if (peekFacetSnapshot(sessionId, facet)) return;
          const initial = createInitialFilesState(sessionId, facet, {
            query,
            viewMode: resolved?.viewMode ?? "grid",
          });
          const state = settleFilesRequest(initial, initial.inFlight!, {
            ok: true,
            data: snapshot,
          }).state;
          seedFacetSnapshot(state);
        })
        .catch(() => undefined)
        .finally(() => {
          inflight.current.delete(key);
        });
    }
    return () => {
      cancelled = true;
    };
  }, [canList, displayModes, displayModes?.loaded, displayModes?.version, drivePort, sessionId]);
}