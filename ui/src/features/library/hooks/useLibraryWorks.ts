import { useCallback, useEffect, useState } from "react";
import type { LibraryFacetFilter, LibraryPort, LibraryWork, LibrarySort } from "../../../domain/library";

export function useLibraryWorks(port: LibraryPort, sessionId: string, accountKey: string, filter: LibraryFacetFilter, sort: LibrarySort) {
  const key = `mypikpak:library:works:${accountKey}`;
  const [works, setWorks] = useState<LibraryWork[]>(() => { try { return JSON.parse(localStorage.getItem(key) ?? "[]") as LibraryWork[]; } catch { return []; } });
  const [total, setTotal] = useState(works.length);
  const [loading, setLoading] = useState(false);
  const reload = useCallback(async () => {
    setLoading(true);
    try {
      const page = await port.worksPage({ expectedSessionId: sessionId, filter, sort, limit: 96 });
      setWorks(page.works); setTotal(page.total);
      try { localStorage.setItem(key, JSON.stringify(page.works)); } catch { /* snapshot is best effort */ }
    } finally { setLoading(false); }
  }, [filter, key, port, sessionId, sort]);
  useEffect(() => { void reload().catch(() => undefined); }, [reload]);
  return { works, total, loading, reload, setWorks };
}
