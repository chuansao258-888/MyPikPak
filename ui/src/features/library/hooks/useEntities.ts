import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useCursorPagination } from "../../../components";
import type { LibraryEntity, LibraryEntityKind, LibraryEntitySort, LibraryPort } from "../../../domain/library";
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
  const loadFirst = useCallback(async (force = false) => {
    if (!active && !force) return;
    setLoading(true);
    const writes = countWrites.current;
    await pagination.runFirst(
      () => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, limit: 200 }),
      { onPage: (page) => {
        setItems(page.items);
        setRowsQuery(debouncedQuery);
        if (page.total !== null) setTotal(page.total);
        setError("");
        setAppendFailedScope(null);
        if (kind === "actor" && !debouncedQuery && page.missingPhotos !== undefined && writes === countWrites.current) setMissingCount(page.missingPhotos);
      }, onError: () => setError(zhCN.library.entities.loadFailed) },
    );
    setLoading(false);
  }, [active, debouncedQuery, kind, pagination.runFirst, port, sessionId, sort]);
  const loadNext = useCallback(() => pagination.loadMore(
    (cursor) => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, cursor, limit: 200 }),
    { onPage: (page) => {
      setItems((previous) => [...previous, ...page.items.filter((item) => !previous.some((known) => known.entityId === item.entityId))]);
      if (page.total !== null) setTotal(page.total);
      setAppendFailedScope(null);
    }, onError: () => setAppendFailedScope(scopeKey) },
  ), [debouncedQuery, kind, pagination.loadMore, port, scopeKey, sessionId, sort]);
  useEffect(() => { void loadFirst(); }, [loadFirst]);
  // U3/U5: after a failure the rows and the number of another search text are not shown under this one.
  const foreign = error !== "" && rowsQuery !== debouncedQuery;
  const loaded = rowsQuery !== null && !foreign;
  const items = foreign ? NO_ITEMS : rows;
  return { items, total, loaded, missingPhotos, setMissingPhotos, loading: loading || pagination.inFlight, error, appendError: appendFailedScope === scopeKey, query, setQuery, nextCursor: pagination.nextCursor, reload: loadFirst, loadNext };
}
