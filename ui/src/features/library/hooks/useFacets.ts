import { useCallback, useEffect, useRef, useState } from "react";
import type { LibraryFacetFilter, LibraryFacetValue, LibraryPort } from "../../../domain/library";

const KINDS = ["actor", "tag", "director", "series", "studio", "label"];

/** L27: fetch only the kind whose picker is open; cached kinds stay for chip labels. */
export function useFacets(port: LibraryPort, sessionId: string, filter: LibraryFacetFilter, search: { kind: string | null; query: string }) {
  const [facets, setFacets] = useState<Record<string, LibraryFacetValue[]>>(() => Object.fromEntries(KINDS.map((kind) => [kind, []])));
  const [version, setVersion] = useState(0);
  const timer = useRef<number | null>(null);
  // L31: coalesce a burst of library://changed reloads into one trailing fetch.
  const reload = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      timer.current = null;
      setVersion((value) => value + 1);
    }, 250);
  }, []);
  useEffect(() => () => {
    if (timer.current !== null) window.clearTimeout(timer.current);
  }, []);
  const kind = search.kind;
  useEffect(() => {
    if (!kind) return;
    let live = true;
    void port.facets({ expectedSessionId: sessionId, filter, kind, query: search.query, limit: 200 })
      .then((values) => { if (live) setFacets((previous) => ({ ...previous, [kind]: values })); })
      .catch(() => undefined);
    return () => { live = false; };
  }, [filter, kind, port, search.query, sessionId, version]);
  return { facets, reload };
}
