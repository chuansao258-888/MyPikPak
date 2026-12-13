import { useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryFacetValue, LibraryPort } from "../../../domain/library";

const KINDS = ["actor", "tag", "series", "studio", "label"];

/** LIB-B05 facet candidates per dimension; entity pickers activate in LIB-1b. */
export function useFacets(port: LibraryPort, sessionId: string, filter: LibraryFacetFilter) {
  const [facets, setFacets] = useState<Record<string, LibraryFacetValue[]>>(() =>
    Object.fromEntries(KINDS.map((kind) => [kind, []])),
  );
  useEffect(() => {
    let live = true;
    const load = async () => {
      const rows = await Promise.all(
        KINDS.map(async (kind) => {
          const values = await port.facets({ expectedSessionId: sessionId, filter, kind, limit: 200 });
          return [kind, values] as const;
        }),
      );
      if (live) {
        setFacets(Object.fromEntries(rows));
      }
    };
    void load().catch(() => undefined);
    return () => {
      live = false;
    };
  }, [filter, port, sessionId]);
  return facets;
}
