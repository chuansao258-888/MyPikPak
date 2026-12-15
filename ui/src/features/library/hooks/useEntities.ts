import { useCallback, useEffect, useMemo, useState } from "react";
import { useCursorPagination } from "../../../components";
import type { LibraryEntity, LibraryEntityKind, LibraryEntitySort, LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

export function useEntities(port: LibraryPort, sessionId: string, kind: LibraryEntityKind, sort: LibraryEntitySort = "count", active = true) {
  const [items, setItems] = useState<LibraryEntity[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  useEffect(() => { const timer = window.setTimeout(() => setDebouncedQuery(query.trim()), 150); return () => window.clearTimeout(timer); }, [query]);
  const scopeKey = useMemo(() => JSON.stringify([sessionId, kind, sort, debouncedQuery, active]), [active, debouncedQuery, kind, sessionId, sort]);
  const pagination = useCursorPagination({ scopeKey });
  const loadFirst = useCallback(async (force = false) => {
    if (!active && !force) return;
    setLoading(true);
    await pagination.runFirst(
      () => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, limit: 200 }),
      { onPage: (page) => { setItems(page.items); if (page.total !== null) setTotal(page.total); setError(""); }, onError: () => setError(zhCN.library.entities.loadFailed) },
    );
    setLoading(false);
  }, [active, debouncedQuery, kind, pagination.runFirst, port, sessionId, sort]);
  const loadNext = useCallback(() => pagination.loadMore(
    (cursor) => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, cursor, limit: 200 }),
    { onPage: (page) => { setItems((previous) => [...previous, ...page.items.filter((item) => !previous.some((known) => known.entityId === item.entityId))]); if (page.total !== null) setTotal(page.total); } },
  ), [debouncedQuery, kind, pagination.loadMore, port, sessionId, sort]);
  useEffect(() => { void loadFirst(); }, [loadFirst]);
  return { items, total, loading: loading || pagination.inFlight, error, query, setQuery, nextCursor: pagination.nextCursor, reload: loadFirst, loadNext, setItems };
}
