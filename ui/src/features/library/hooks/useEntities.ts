import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useCursorPagination } from "../../../components";
import type { LibraryEntity, LibraryEntityKind, LibraryEntityPage, LibraryEntitySort, LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const NO_ITEMS: LibraryEntity[] = [];

export function useEntities(port: LibraryPort, sessionId: string, kind: LibraryEntityKind, sort: LibraryEntitySort = "count", active = true) {
  const [rows, setItems] = useState<LibraryEntity[]>([]);
  /** The search text of the rows; null before the first answer of this session. */
  const [rowsQuery, setRowsQuery] = useState<string | null>(null);
  const [total, setTotal] = useState(0);
  const [missingPhotos, setMissingCount] = useState<number | null>(null);
  /** A page that was asked for before the count changed does not bring the old count back. */
  const countWrites = useRef(0);
  const setMissingPhotos = useCallback((count: number | null) => { countWrites.current += 1; setMissingCount(count); }, []);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [appendFailedScope, setAppendFailedScope] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  useEffect(() => { const timer = window.setTimeout(() => setDebouncedQuery(query.trim()), 150); return () => window.clearTimeout(timer); }, [query]);
  const scopeKey = useMemo(() => JSON.stringify([sessionId, kind, sort, debouncedQuery, active]), [active, debouncedQuery, kind, sessionId, sort]);
  const pagination = useCursorPagination({ scopeKey });
  const limit = kind === "tag" ? 500 : 200;
  const appendPage = useCallback((page: LibraryEntityPage) => {
    setItems((previous) => [...previous, ...page.items.filter((item) => !previous.some((known) => known.entityId === item.entityId))]);
    if (page.total !== null) setTotal(page.total);
    setAppendFailedScope(null);
  }, []);
  const loadFirst = useCallback(async (force = false) => {
    if (!active && !force) return;
    setLoading(true);
    const writes = countWrites.current;
    let firstLoaded = false;
    const first = pagination.runFirst(
      () => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, limit }),
      { onPage: (page) => {
        firstLoaded = true;
        setItems(page.items);
        setRowsQuery(debouncedQuery);
        if (page.total !== null) setTotal(page.total);
        setError("");
        setAppendFailedScope(null);
        if (kind === "actor" && !debouncedQuery && page.missingPhotos !== undefined && writes === countWrites.current) setMissingCount(page.missingPhotos);
      }, onError: () => setError(zhCN.library.entities.loadFailed) },
    );
    const epoch = pagination.currentEpoch();
    await first;
    if (kind === "tag" && firstLoaded && pagination.currentEpoch() === epoch) {
      let cursor = pagination.getCursor();
      while (cursor !== null && pagination.currentEpoch() === epoch) {
        await pagination.loadMore(
          (next) => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, cursor: next, limit }),
          { onPage: appendPage, onError: () => setAppendFailedScope(scopeKey) },
        );
        if (pagination.currentEpoch() !== epoch) return;
        const next = pagination.getCursor();
        if (next === cursor) break;
        cursor = next;
      }
    }
    if (pagination.currentEpoch() === epoch) setLoading(false);
  }, [active, appendPage, debouncedQuery, kind, limit, pagination.currentEpoch, pagination.getCursor, pagination.loadMore, pagination.runFirst, port, scopeKey, sessionId, setMissingPhotos, sort]);
  const loadNext = useCallback(() => pagination.loadMore(
    (cursor) => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, cursor, limit }),
    { onPage: appendPage, onError: () => setAppendFailedScope(scopeKey) },
  ), [appendPage, debouncedQuery, kind, limit, pagination.loadMore, port, scopeKey, sessionId, sort]);
  useEffect(() => { void loadFirst(); }, [loadFirst]);
  // U3/U5: after a failure the rows and the number of another search text are not shown under this one.
  const foreign = error !== "" && rowsQuery !== debouncedQuery;
  const loaded = rowsQuery !== null && !foreign;
  const items = foreign ? NO_ITEMS : rows;
  return { items, total, loaded, missingPhotos, setMissingPhotos, loading: loading || pagination.inFlight, error, appendError: appendFailedScope === scopeKey, query, setQuery, nextCursor: pagination.nextCursor, reload: loadFirst, loadNext };
}
