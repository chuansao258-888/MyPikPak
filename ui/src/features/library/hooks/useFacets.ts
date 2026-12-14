import { useCallback, useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryFacetValue, LibraryPort } from "../../../domain/library";

const KINDS = ["actor", "tag", "director", "series", "studio", "label"];
export function useFacets(port: LibraryPort, sessionId: string, filter: LibraryFacetFilter, search: { kind: string | null; query: string }) {
  const [facets, setFacets] = useState<Record<string, LibraryFacetValue[]>>(() => Object.fromEntries(KINDS.map((kind) => [kind, []])));
  const [version, setVersion] = useState(0);
  const reload = useCallback(() => setVersion((value) => value + 1), []);
  useEffect(() => {
    let live = true;
    void Promise.all(KINDS.map(async (kind) => {
      const values = await port.facets({ expectedSessionId: sessionId, filter, kind, query: search.kind === kind ? search.query : "", limit: 200 });
      return [kind, values] as const;
    })).then((rows) => { if (live) setFacets(Object.fromEntries(rows)); }).catch(() => undefined);
    return () => { live = false; };
  }, [filter, port, search.kind, search.query, sessionId, version]);
  return { facets, reload };
}
