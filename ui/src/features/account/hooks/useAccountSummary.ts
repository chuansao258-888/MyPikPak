import { useCallback, useEffect, useRef, useState } from "react";
import type { AccountPort, AccountQuotaSummary, AccountSecuritySummary } from "../state/types";

interface InFlight {
  sessionId: string;
  promise: Promise<void>;
}

const hasQuotaParts = (quota: AccountQuotaSummary | null | undefined): quota is AccountQuotaSummary =>
  quota !== null && quota !== undefined && Object.values(quota).some((part) => part !== null && part !== undefined);

/** ACC-Q03: a refresh that came back without the quota figures keeps the ones already on screen. */
function mergeQuota(
  previous: AccountQuotaSummary | null | undefined,
  next: AccountQuotaSummary | null | undefined,
): AccountQuotaSummary | null {
  if (!next) return hasQuotaParts(previous) ? previous : null;
  if (!previous) return next;
  const storage = next.storage ?? previous.storage ?? null;
  const transfer = next.transfer ?? previous.transfer ?? null;
  if (storage === next.storage && transfer === next.transfer) return next;
  return { ...next, storage, transfer };
}

function mergeSummary(
  previous: AccountSecuritySummary | null,
  next: AccountSecuritySummary,
): AccountSecuritySummary {
  if (!previous) return next;
  const quota = mergeQuota(previous.quota, next.quota);
  return quota === next.quota ? next : { ...next, quota };
}

const CACHE_PREFIX = "mypikpak:account-summary:v1:";

function readCachedSummary(cacheKey?: string): AccountSecuritySummary | null {
  if (!cacheKey || typeof localStorage === "undefined") return null;
  try {
    const raw = localStorage.getItem(`${CACHE_PREFIX}${cacheKey}`);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<AccountSecuritySummary> | null;
    if (!parsed || typeof parsed !== "object" || typeof parsed.accountLabel !== "string") return null;
    return parsed as AccountSecuritySummary;
  } catch {
    return null;
  }
}

function writeCachedSummary(cacheKey: string | undefined, summary: AccountSecuritySummary) {
  if (!cacheKey || typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(`${CACHE_PREFIX}${cacheKey}`, JSON.stringify(summary));
  } catch {
    // Storage quota or restricted webview — ignore safely.
  }
}

export function useAccountSummary(
  port: AccountPort | undefined,
  sessionId: string,
  enabled = true,
  cacheKey?: string,
) {
  const [summary, setSummary] = useState<AccountSecuritySummary | null>(() => readCachedSummary(cacheKey));
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);
  const activeSessionRef = useRef(sessionId);
  activeSessionRef.current = sessionId;
  const cacheKeyRef = useRef(cacheKey);
  cacheKeyRef.current = cacheKey;
  const inFlightRef = useRef<InFlight | null>(null);
  const fencedSessionRef = useRef(sessionId);

  const loadSummary = useCallback((): Promise<void> => {
    const expected = sessionId;
    // ACC-Q02: one request per session — a caller that arrives while it runs shares it.
    if (inFlightRef.current?.sessionId === expected) return inFlightRef.current.promise;

    const entry: InFlight = { sessionId: expected, promise: Promise.resolve() };
    inFlightRef.current = entry;
    setLoading(true);
    setError(false);

    entry.promise = (async () => {
      try {
        if (!port) return;
        const result = await port.getSecuritySummary({ expectedSessionId: expected });
        if (activeSessionRef.current !== expected) return;
        setSummary((previous) => {
          const merged = mergeSummary(previous, result);
          writeCachedSummary(cacheKeyRef.current, merged);
          return merged;
        });
      } catch {
        if (activeSessionRef.current === expected) setError(true);
      }
    })().finally(() => {
      if (inFlightRef.current === entry) inFlightRef.current = null;
      if (activeSessionRef.current === expected) setLoading(false);
    });
    return entry.promise;
  }, [port, sessionId]);

  useEffect(() => {
    // Only a real session switch clears; on mount this must not drop the shared in-flight read.
    if (fencedSessionRef.current === sessionId) return;
    fencedSessionRef.current = sessionId;
    inFlightRef.current = null;
    setSummary(readCachedSummary(cacheKey));
    setError(false);
    setLoading(false);
  }, [cacheKey, sessionId]);

  useEffect(() => {
    if (enabled && port) void loadSummary();
  }, [enabled, loadSummary, port]);

  return { summary, loading, error, loadSummary };
}
