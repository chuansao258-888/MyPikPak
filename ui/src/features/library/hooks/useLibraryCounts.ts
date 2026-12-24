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
  const [stateCounts, setStateCounts] = useState({ unscraped: 0, failed: 0, subtitled: 0 });
  useEffect(() => {
    let live = true;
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
      readTotal({ ...activeFilter, state: "unscraped" }),
      readTotal({ ...activeFilter, state: "failed" }),
      readTotal({ ...activeFilter, subtitle: true }),
    ])
      .then(([unscraped, failed, subtitled]) => {
        if (live) {
          setStateCounts({ unscraped, failed, subtitled });
        }
      })
      .catch(() => undefined);
    return () => {
      live = false;
    };
  }, [
    activeFilter.actorIds,
    activeFilter.tagIds,
    activeFilter.directorIds,
    activeFilter.seriesId,
    activeFilter.studioId,
    activeFilter.labelId,
    libraryPort,
    sessionId,
    revision,
    refresh,
  ]);
  return { counts: stateCounts, setCounts: setStateCounts, refreshCounts: () => setRefresh((value) => value + 1) };
}
