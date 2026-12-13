import { useCallback, useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryPort, LibrarySort, LibraryWork } from "../../../domain/library";
import { worksSnapshot } from "../domain/snapshot";

/** STU-B01: paint the account-keyed snapshot at once, revalidate silently. */
export function useLibraryWorks(
  port: LibraryPort,
  sessionId: string,
  accountKey: string,
  filter: LibraryFacetFilter,
  sort: LibrarySort,
) {
  const [works, setWorks] = useState<LibraryWork[]>(() => worksSnapshot.read(accountKey));
  const [total, setTotal] = useState(works.length);
  const [loading, setLoading] = useState(false);
  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const page = await port.worksPage({ expectedSessionId: sessionId, filter, sort, limit: 96 });
      setWorks(page.works);
      setTotal(page.total);
      worksSnapshot.write(accountKey, page.works);
    } finally {
      setLoading(false);
    }
  }, [accountKey, filter, port, sessionId, sort]);
  useEffect(() => {
    void reload().catch(() => undefined);
  }, [reload]);
  return { works, total, loading, reload, setWorks };
}
