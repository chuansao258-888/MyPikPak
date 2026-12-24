import { useCallback, useEffect, useMemo, useState } from "react";
import { useCursorPagination } from "../../../components";
import type { LibraryFacetFilter, LibraryPort, LibrarySort, LibraryWork } from "../../../domain/library";
import { worksSnapshot } from "../domain/snapshot";

/** STU-B01/LIB-B26: the cache contains only the first page; later pages append in memory. */
export function useLibraryWorks(port: LibraryPort, sessionId: string, accountKey: string, filter: LibraryFacetFilter, sort: LibrarySort) {
  const scopeKey = useMemo(() => JSON.stringify([sessionId, filter, sort]), [filter, sessionId, sort]);
  const pagination = useCursorPagination({ scopeKey });
  const [works, setWorks] = useState<LibraryWork[]>(() => worksSnapshot.read(accountKey));
  const [total, setTotal] = useState(works.length);
  const [loadingFirst, setLoadingFirst] = useState(false);
  const reload = useCallback(async () => {
    setLoadingFirst(true);
    await pagination.runFirst(
      () => port.worksPage({ expectedSessionId: sessionId, filter, sort, limit: 96 }),
      { onPage: (page) => { setWorks(page.works); if (page.total !== null) setTotal(page.total); worksSnapshot.write(accountKey, page.works); } },
    );
    setLoadingFirst(false);
  }, [accountKey, filter, pagination.runFirst, port, sessionId, sort]);
  const loadNext = useCallback(() => pagination.loadMore(
    (cursor) => port.worksPage({ expectedSessionId: sessionId, filter, sort, cursor, limit: 96 }),
    { onPage: (page) => { setWorks((current) => [...current, ...page.works.filter((item) => !current.some((known) => known.folderId === item.folderId))]); if (page.total !== null) setTotal(page.total); } },
  ), [filter, pagination.loadMore, port, sessionId, sort]);
  const onVisible = useCallback((start: number, end: number) => {
    const visibleCount = Math.max(1, end - start + 1);
    if (pagination.nextCursor && works.length - 1 - end <= visibleCount * 2) void loadNext();
  }, [loadNext, pagination.nextCursor, works.length]);
  useEffect(() => { void reload(); }, [reload]);
  return { works, total, loading: loadingFirst || pagination.inFlight, nextCursor: pagination.nextCursor, reload, loadNext, onVisible, setWorks, setTotal };
}
