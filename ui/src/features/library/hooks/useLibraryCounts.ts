import { useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryPort } from "../../../domain/library";

interface Options {
  libraryPort: LibraryPort;
  sessionId: string;
  activeFilter: LibraryFacetFilter;
  revision: number;
}

// reuse-ignore: hook that takes a LibraryFacetFilter; the match is its own parameter type
export function useLibraryCounts({ libraryPort, sessionId, activeFilter, revision }: Options) {
  const [refresh, setRefresh] = useState(0);
  // U5: a count is shown only for the place whose read has succeeded, never as a 0 that nobody has read.
  const place = JSON.stringify([
    activeFilter.actorIds, activeFilter.tagIds, activeFilter.directorIds, activeFilter.seriesId, activeFilter.studioId, activeFilter.labelId,
    activeFilter.query,
  ]);
  const [stateCounts, setStateCounts] = useState({ all: 0, unscraped: 0, failed: 0, subtitled: 0 });
  const [countedPlace, setCountedPlace] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    // V9: the numbers of the place, also when they are read while one of its states is chosen.
    const placeFilter: LibraryFacetFilter = { ...activeFilter, state: null, subtitle: null };
    const readTotal = (filter: LibraryFacetFilter) =>
      libraryPort
        .worksPage({
          expectedSessionId: sessionId,
          filter,
          sort: "added",
          limit: 1,
        })
        .then((page) => page.total ?? 0);
    void Promise.all([
      readTotal(placeFilter),
      readTotal({ ...placeFilter, state: "unscraped" }),
      readTotal({ ...placeFilter, state: "failed" }),
      readTotal({ ...placeFilter, subtitle: true }),
    ])
      .then(([all, unscraped, failed, subtitled]) => {
        if (live) {
          setStateCounts({ all, unscraped, failed, subtitled });
          setCountedPlace(place);
        }
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [
    place,
    libraryPort,
    sessionId,
    revision,
    refresh,
  ]);
  return { counts: stateCounts, countsKnown: countedPlace === place, setCounts: setStateCounts, refreshCounts: () => setRefresh((value) => value + 1) };
}
