import { useCallback, useEffect, useRef, useState } from "react";
import { duplicates as t } from "../../../locales/zh-CN/duplicates";
import type { DuplicateCategory, DuplicateScope, DuplicatesPort, DuplicatesResult } from "../../../domain/duplicates";
import { newRequestId } from "../../../domain/id";
import { isCancelledError } from "../../../domain/portError";
import { defaultKeepRules, type KeepRule } from "../../../domain/keepRules";

interface ActiveSearch {
  sessionId: string;
  searchId: string;
}

export function useDuplicates(port: DuplicatesPort, sessionId: string, scope: DuplicateScope, categories: DuplicateCategory[], minSizeBytes: number) {
  const [result, setResult] = useState<DuplicatesResult | null>(null);
  const [rules, setRules] = useState<KeepRule[] | null>(null);
  const confirmedRules = useRef<KeepRule[] | null>(null);
  const saveRevision = useRef(0);
  const activeSearch = useRef<ActiveSearch | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [stopped, setStopped] = useState(false);
  const [reloadKey, setReloadKey] = useState(0);

  const cancelActive = useCallback(() => {
    const active = activeSearch.current;
    if (!active) return;
    activeSearch.current = null;
    void port.cancel?.({ expectedSessionId: active.sessionId, searchId: active.searchId })?.catch?.(() => {});
  }, [port]);

  const load = useCallback(async () => {
    cancelActive();
    // Unique over all pages: the host remembers a stop that came before its search.
    const searchId = newRequestId();
    activeSearch.current = { sessionId, searchId };
    const readRevision = saveRevision.current;
    setLoading(true);
    setError(null);
    setStopped(false);
    try {
      const rulesRequest = port.keepRules
        ? port.keepRules({ expectedSessionId: sessionId })
        : Promise.resolve(defaultKeepRules());
      const [next, nextRules] = await Promise.all([
        port.find({ expectedSessionId: sessionId, searchId, scope, categories, minSizeBytes }),
        rulesRequest,
      ]);
      if (activeSearch.current?.searchId !== searchId) return;
      activeSearch.current = null;
      setResult(next);
      if (readRevision === saveRevision.current) {
        confirmedRules.current = nextRules;
        setRules(nextRules);
      }
      setLoading(false);
    } catch (caught) {
      if (activeSearch.current?.searchId !== searchId) return;
      activeSearch.current = null;
      setLoading(false);
      if (isCancelledError(caught)) {
        setStopped(true);
        setError(null);
        return;
      }
      setError(t.findFailed);
    }
  }, [cancelActive, categories, minSizeBytes, port, scope, sessionId]);

  useEffect(() => { void load(); }, [load, reloadKey]);

  // Stop only on unmount or session switch; hiding a kept-alive page does not unmount.
  useEffect(() => () => { cancelActive(); }, [cancelActive, sessionId]);

  const stop = useCallback(() => {
    cancelActive();
    setLoading(false);
    setStopped(true);
    setError(null);
  }, [cancelActive]);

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
    stopped,
    stop,
    reload: () => setReloadKey((key) => key + 1),
    setResult,
    saveRules,
  };
}
