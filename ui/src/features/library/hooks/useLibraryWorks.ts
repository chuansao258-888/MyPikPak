import { useCallback, useEffect, useMemo, useState } from "react";
import { useCursorPagination, type CursorAppendStatus } from "../../../components";
import type { LibraryFacetFilter, LibraryPort, LibrarySort, LibraryWork } from "../../../domain/library";
import { worksSnapshot } from "../domain/snapshot";
import { zhCN } from "../../../locales/zh-CN";
import { EMPTY_LIBRARY_FILTER, sameFilter } from "./useWorkRoute";

const NO_WORKS: LibraryWork[] = [];
const isWholeLibrary = (filter: LibraryFacetFilter) => sameFilter(filter, EMPTY_LIBRARY_FILTER);

/** The state chips narrow the works of one place; every other facet is another place (an actor, a series). */
const placeOf = (filter: LibraryFacetFilter) => JSON.stringify({ ...filter, state: null, subtitle: null });
const isWholePlace = (filter: LibraryFacetFilter) => filter.state === null && filter.subtitle === null;

/** STU-B01/LIB-B26: the cache contains only the first page; later pages append in memory.
 *  LC-49: `error` is a failed first page of the current filter; `appendError` a failed later page.
 *  U3/U5/V12: `works` are the rows of the current filter and sort only, `loaded` means that they were
 *  answered in this session, `countsKnown` that `total` belongs to what the page names.
 *  `knownWorks` are the last rows of any filter, `rowsFilter` is theirs (see useWallRows).
 *  `reads` counts the answered first pages: a list that was read again, not one that only changed (G2, G3). */
export function useLibraryWorks(port: LibraryPort, sessionId: string, accountKey: string, filter: LibraryFacetFilter, sort: LibrarySort) {
  const filterKey = useMemo(() => JSON.stringify(filter), [filter]);
  const scopeKey = useMemo(() => JSON.stringify([sessionId, filterKey, sort]), [filterKey, sessionId, sort]);
  const pagination = useCursorPagination({ scopeKey });
  const [knownWorks, setWorks] = useState<LibraryWork[]>(() => worksSnapshot.read(accountKey));
  // The snapshot is the whole library, so it belongs to the page only while no filter is set.
  const [rowsOf, setRowsOf] = useState(() => knownWorks.length > 0 && isWholeLibrary(filter) ? { scopeKey, filter } : null);
  const [answered, setAnswered] = useState<{ scopeKey: string; filterKey: string; place: string; reads: number } | null>(null);
  const [total, setTotal] = useState(0);
  const [failedScope, setFailedScope] = useState<string | null>(null);
  const [appendFailedScope, setAppendFailedScope] = useState<string | null>(null);
  const [loadingFirst, setLoadingFirst] = useState(false);
  const reload = useCallback(async () => {
    setLoadingFirst(true);
    await pagination.runFirst(
      () => port.worksPage({ expectedSessionId: sessionId, filter, sort, limit: 96 }),
      {
        onPage: (page) => {
          setWorks(page.works);
          setRowsOf({ scopeKey, filter });
          if (page.total !== null) setTotal(page.total);
          if (isWholeLibrary(filter)) worksSnapshot.write(accountKey, page.works);
          setFailedScope(null);
          setAppendFailedScope(null);
          setAnswered((last) => ({ scopeKey, filterKey, place: placeOf(filter), reads: (last?.reads ?? 0) + 1 }));
        },
        onError: () => setFailedScope(scopeKey),
      },
    );
    setLoadingFirst(false);
  }, [accountKey, filter, filterKey, pagination.runFirst, port, scopeKey, sessionId, sort]);
  const loadNext = useCallback(() => pagination.loadMore(
    (cursor) => port.worksPage({ expectedSessionId: sessionId, filter, sort, cursor, limit: 96 }),
    {
      onPage: (page) => {
        setWorks((current) => [...current, ...page.works.filter((item) => !current.some((known) => known.folderId === item.folderId))]);
        if (page.total !== null) setTotal(page.total);
        setAppendFailedScope(null);
      },
      onError: () => setAppendFailedScope(scopeKey),
    },
  ), [filter, pagination.loadMore, port, scopeKey, sessionId, sort]);
  const works = rowsOf?.scopeKey === scopeKey ? knownWorks : NO_WORKS;
  const loaded = answered?.scopeKey === scopeKey;
  // The number of a list does not depend on its order.
  const counted = answered?.filterKey === filterKey;
  const error = failedScope === scopeKey ? zhCN.library.loadErrorDesc : "";
  const appendStatus: CursorAppendStatus = pagination.appendStatus;
  const appendError = appendFailedScope === scopeKey;
  const onVisible = useCallback((start: number, end: number) => {
    const visibleCount = Math.max(1, end - start + 1);
    if (pagination.nextCursor && !appendError && works.length - 1 - end <= visibleCount * 2) void loadNext();
  }, [appendError, loadNext, pagination.nextCursor, works.length]);
  useEffect(() => { void reload(); }, [reload]);
  return {
    scopeKey, works, knownWorks, rowsFilter: rowsOf?.filter ?? filter, total, loading: loadingFirst || pagination.inFlight, nextCursor: pagination.nextCursor,
    loaded, reads: answered?.reads ?? 0, countsKnown: counted || (answered?.place === placeOf(filter) && !error),
    /** V9: the number of all works of the place, when the first page has just given it. */
    placeTotal: counted && isWholePlace(filter) ? total : null,
    error, appendStatus, appendError, reload, loadNext, onVisible, setWorks, setTotal,
  };
}
