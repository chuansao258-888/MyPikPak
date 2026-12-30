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

const SCOPE_STALE_RESULT_MS = 200;

export function sameDuplicateScope(a: DuplicateScope, b: DuplicateScope): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "all") return true;
  if (a.kind === "folder" && b.kind === "folder") return a.id === b.id && a.recursive === b.recursive;
  if (a.kind === "entries" && b.kind === "entries") {
    return a.ids.length === b.ids.length && a.ids.every((id, index) => id === b.ids[index]);
  }
  return false;
}

function duplicateScopeKey(scope: DuplicateScope): string {
  if (scope.kind === "all") return "all";
  if (scope.kind === "folder") return `folder:${scope.id}:${scope.recursive ? "1" : "0"}`;
  return `entries:${scope.ids.join(",")}`;
}

export function useDuplicates(port: DuplicatesPort, sessionId: string, scope: DuplicateScope, categories: DuplicateCategory[], minSizeBytes: number) {
  const [result, setResult] = useState<DuplicatesResult | null>(null);
  const [rules, setRules] = useState<KeepRule[] | null>(null);
  const confirmedRules = useRef<KeepRule[] | null>(null);
  const saveRevision = useRef(0);
  const activeSearch = useRef<ActiveSearch | null>(null);
  const scopeRef = useRef(scope);
  scopeRef.current = scope;
  const scopeKey = duplicateScopeKey(scope);
  const resultScopeRef = useRef<DuplicateScope | null>(null);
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
    const requestedScope = scopeRef.current;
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
        port.find({ expectedSessionId: sessionId, searchId, scope: requestedScope, categories, minSizeBytes }),
        rulesRequest,
      ]);
      if (activeSearch.current?.searchId !== searchId) return;
      activeSearch.current = null;
      resultScopeRef.current = requestedScope;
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
  }, [cancelActive, categories, minSizeBytes, port, scopeKey, sessionId]);

  useEffect(() => { void load(); }, [load, reloadKey]);

  // LC-137 R2: never leave another scope's result standing past 200 ms.
  useEffect(() => {
    if (!loading || !result || !resultScopeRef.current) return;
    if (sameDuplicateScope(resultScopeRef.current, scopeRef.current)) return;
    const timer = window.setTimeout(() => {
      resultScopeRef.current = null;
      setResult(null);
    }, SCOPE_STALE_RESULT_MS);
    return () => window.clearTimeout(timer);
  }, [loading, result, scopeKey]);

  // Stop only on unmount or session switch; hiding a kept-alive page does not unmount.
  useEffect(() => () => { cancelActive(); }, [cancelActive, sessionId]);

  const stop = useCallback(() => {
    cancelActive();
    setLoading(false);
    setStopped(true);
    setError(null);
  }, [cancelActive]);

  const restoreResult = useCallback((next: DuplicatesResult) => {
    cancelActive();
    setLoading(false);
    setStopped(false);
    setError(null);
    resultScopeRef.current = scopeRef.current;
    setResult(next);
  }, [cancelActive]);

  const reload = useCallback(() => setReloadKey((key) => key + 1), []);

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
    reload,
    restoreResult,
    setResult,
    saveRules,
  };
}
