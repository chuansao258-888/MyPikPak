import { useCallback, useEffect, useState } from "react";
import type { LibraryEntity, LibraryEntityKind, LibraryEntitySort, LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

export function useEntities(
  port: LibraryPort,
  sessionId: string,
  kind: LibraryEntityKind,
  sort: LibraryEntitySort = "count",
  active = true,
) {
  const [items, setItems] = useState<LibraryEntity[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const reload = useCallback(async () => {
    if (!active) return;
    setLoading(true);
    try {
      const page = await port.entitiesPage({ expectedSessionId: sessionId, kind, sort, limit: 200 });
      setItems(page.items);
      setTotal(page.total);
      setError("");
    } catch {
      setError(zhCN.library.entities.loadFailed);
    } finally {
      setLoading(false);
    }
  }, [active, kind, port, sessionId, sort]);
  useEffect(() => {
    void reload();
  }, [reload]);
  return { items, total, loading, error, reload, setItems };
}