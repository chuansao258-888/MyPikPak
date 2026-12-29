import { useCallback, useEffect, useRef, useState } from "react";
import { duplicates as t } from "../../../locales/zh-CN/duplicates";
import type { DuplicateCategory, DuplicateScope, DuplicatesPort, DuplicatesResult } from "../../../domain/duplicates";
import { defaultKeepRules, type KeepRule } from "../../../domain/keepRules";

export function useDuplicates(port: DuplicatesPort, sessionId: string, scope: DuplicateScope, categories: DuplicateCategory[], minSizeBytes: number) {
  const [result, setResult] = useState<DuplicatesResult | null>(null);
  const [rules, setRules] = useState<KeepRule[] | null>(null);
  const confirmedRules = useRef<KeepRule[] | null>(null);
  const saveRevision = useRef(0);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [reloadKey, setReloadKey] = useState(0);
  const load = useCallback(async () => {
    const readRevision = saveRevision.current;
    setLoading(true);
    setError(null);
    try {
      const rulesRequest = port.keepRules
        ? port.keepRules({ expectedSessionId: sessionId })
        : Promise.resolve(defaultKeepRules());
      const [next, nextRules] = await Promise.all([
        port.find({ expectedSessionId: sessionId, scope, categories, minSizeBytes }),
        rulesRequest,
      ]);
      setResult(next);
      if (readRevision === saveRevision.current) {
        confirmedRules.current = nextRules;
        setRules(nextRules);
      }
    } catch {
      setError(t.findFailed);
    } finally {
      setLoading(false);
    }
  }, [categories, minSizeBytes, port, scope, sessionId]);
  useEffect(() => { void load(); }, [load, reloadKey]);
  const saveRules = async (next: KeepRule[]): Promise<boolean | null> => {
    const revision = ++saveRevision.current;
    setRules(next);
    try {
      const saved = port.setKeepRules
        ? await port.setKeepRules({ expectedSessionId: sessionId, rules: next })
        : next;
      confirmedRules.current = Array.isArray(saved) ? saved : next;
      if (revision === saveRevision.current) setRules(confirmedRules.current);
      return revision === saveRevision.current ? true : null;
    } catch {
      if (revision !== saveRevision.current) return null;
      setRules(confirmedRules.current);
      return false;
    }
  };
  return {
    result,
    rules,
    error,
    loading,
    reload: () => setReloadKey((key) => key + 1),
    setResult,
    saveRules,
  };
}
