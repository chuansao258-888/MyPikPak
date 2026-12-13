import { useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryFacetValue, LibraryPort } from "../../../domain/library";
export function useFacets(port: LibraryPort, sessionId: string, filter: LibraryFacetFilter) {
  const [facets, setFacets] = useState<Record<string, LibraryFacetValue[]>>({ actor: [], tag: [], series: [], studio: [], label: [] });
  useEffect(() => { let live = true; const kinds = ["actor", "tag", "series", "studio", "label"];
    void Promise.all(kinds.map(async (kind) => [kind, await port.facets({ expectedSessionId: sessionId, filter, kind, limit: 200 })] as const))
      .then((rows) => { if (live) setFacets(Object.fromEntries(rows)); }).catch(() => undefined);
    return () => { live = false; };
  }, [filter, port, sessionId]);
  return facets;
}
