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
  const rowsRef = useRef<LibraryEntity[]>(rows);
  rowsRef.current = rows;
  const removedIndexRef = useRef<Map<number, number>>(new Map());
  const confirmedNamesRef = useRef<Map<number, string>>(new Map());
  const rememberConfirmed = useCallback((items: readonly LibraryEntity[]) => {
    for (const item of items) confirmedNamesRef.current.set(item.entityId, item.name);
  }, []);
  const appendPage = useCallback((page: LibraryEntityPage) => {
    rememberConfirmed(page.items);
    setItems((previous) => [...previous, ...page.items.filter((item) => !previous.some((known) => known.entityId === item.entityId))]);
    if (page.total !== null) setTotal(page.total);
    setAppendFailedScope(null);
  }, [rememberConfirmed]);
  const loadFirst = useCallback(async (force = false) => {
    if (!active && !force) return;
    setLoading(true);
    const writes = countWrites.current;
    let firstLoaded = false;
    const first = pagination.runFirst(
      () => port.entitiesPage({ expectedSessionId: sessionId, kind, sort, query: debouncedQuery || null, limit }),
      { onPage: (page) => {
        firstLoaded = true;
        confirmedNamesRef.current.clear();
        rememberConfirmed(page.items);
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
  const renameLocal = useCallback((entityId: number, name: string) => {
    const next = rowsRef.current.map((item) => (item.entityId === entityId ? { ...item, name } : item));
    rowsRef.current = next;
    setItems(next);
  }, []);
  const confirmRenameLocal = useCallback((entityId: number, name: string) => {
    confirmedNamesRef.current.set(entityId, name);
  }, []);
  const rollbackRenameLocal = useCallback((entityId: number, attemptedName: string, fallbackOldName?: string) => {
    const current = rowsRef.current.find((item) => item.entityId === entityId);
    // FT-6: only roll back while the row still shows the name of this failed order.
    if (!current || current.name !== attemptedName) return;
    const targetName = confirmedNamesRef.current.get(entityId) ?? fallbackOldName;
    if (targetName === undefined || current.name === targetName) return;
    const next = rowsRef.current.map((item) => (item.entityId === entityId ? { ...item, name: targetName } : item));
    rowsRef.current = next;
    setItems(next);
  }, []);
  const removeLocal = useCallback((entityId: number) => {
    const index = rowsRef.current.findIndex((item) => item.entityId === entityId);
    if (index < 0) return;
    removedIndexRef.current.set(entityId, index);
    const next = rowsRef.current.filter((item) => item.entityId !== entityId);
    rowsRef.current = next;
    setItems(next);
    setTotal((prev) => Math.max(0, prev - 1));
  }, []);
  const restoreLocal = useCallback((entity: LibraryEntity) => {
    if (rowsRef.current.some((item) => item.entityId === entity.entityId)) return;
    const savedIndex = removedIndexRef.current.get(entity.entityId);
    removedIndexRef.current.delete(entity.entityId);
    const next = rowsRef.current.slice();
    const insertAt = savedIndex === undefined ? next.length : Math.min(Math.max(0, savedIndex), next.length);
    next.splice(insertAt, 0, entity);
    rowsRef.current = next;
    setItems(next);
    setTotal((prev) => prev + 1);
  }, []);
  // U3/U5: after a failure the rows and the number of another search text are not shown under this one.
  const foreign = error !== "" && rowsQuery !== debouncedQuery;
  const loaded = rowsQuery !== null && !foreign;
  const items = foreign ? NO_ITEMS : rows;
  return { items, total, loaded, missingPhotos, setMissingPhotos, loading: loading || pagination.inFlight, error, appendError: appendFailedScope === scopeKey, query, setQuery, nextCursor: pagination.nextCursor, reload: loadFirst, loadNext, renameLocal, confirmRenameLocal, rollbackRenameLocal, removeLocal, restoreLocal };
}
