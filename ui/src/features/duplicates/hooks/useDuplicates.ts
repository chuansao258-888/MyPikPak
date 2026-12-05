import { useCallback, useEffect, useState } from "react";
import type { DuplicateCategory, DuplicateScope, DuplicatesPort, DuplicatesResult } from "../../../domain/duplicates";

export function useDuplicates(port: DuplicatesPort, sessionId: string, scope: DuplicateScope, categories: DuplicateCategory[], minSizeBytes: number) {
  const [result, setResult] = useState<DuplicatesResult | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [reloadKey, setReloadKey] = useState(0);
  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const next = await port.find({ expectedSessionId: sessionId, scope, categories, minSizeBytes });
      setResult(next);
    } catch {
      setError("查找重复文件失败");
    } finally {
      setLoading(false);
    }
  }, [categories, minSizeBytes, port, scope, sessionId]);
  useEffect(() => { void load(); }, [load, reloadKey]);
  return { result, error, loading, reload: () => setReloadKey((key) => key + 1), setResult };
}
