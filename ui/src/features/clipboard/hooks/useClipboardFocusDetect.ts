import { useEffect, useRef } from "react";

interface UseClipboardFocusDetectOptions<THit> {
  enabled: boolean;
  sessionId: string | null;
  read?: (input: { expectedSessionId: string }) => Promise<THit | null>;
  onFound: (hit: THit) => void;
  fingerprint: (hit: THit) => string;
  /** Marks a hit surfaced by another trigger (e.g. native push) as already handled. */
  seenKey?: string | null;
  /** Test seam: injectable clock; focus events are observed on the window. */
  now?: () => number;
  intervalMs: number;
}

/**
 * Shared clipboard focus trigger: window focus/visibility reads are throttled,
 * fenced by session, and deduped by fingerprint until the session changes.
 */
export function useClipboardFocusDetect<THit>({
  enabled,
  sessionId,
  read,
  onFound,
  fingerprint,
  seenKey = null,
  now = () => Date.now(),
  intervalMs,
}: UseClipboardFocusDetectOptions<THit>): void {
  const lastReadRef = useRef(0);
  const handledRef = useRef<string | null>(null);
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const readRef = useRef(read);
  readRef.current = read;
  const foundRef = useRef(onFound);
  foundRef.current = onFound;
  const fingerprintRef = useRef(fingerprint);
  fingerprintRef.current = fingerprint;
  const nowRef = useRef(now);
  nowRef.current = now;

  useEffect(() => {
    handledRef.current = null;
    lastReadRef.current = 0;
  }, [sessionId]);

  useEffect(() => {
    if (seenKey) handledRef.current = seenKey;
  }, [seenKey]);

  useEffect(() => {
    let cancelled = false;
    const detect = () => {
      if (!enabledRef.current || !sessionId || !readRef.current) return;
      const stamp = nowRef.current();
      if (stamp - lastReadRef.current < intervalMs) return;
      lastReadRef.current = stamp;
      void readRef.current({ expectedSessionId: sessionId }).then((hit) => {
        if (cancelled || !enabledRef.current || !hit) return;
        const key = fingerprintRef.current(hit);
        if (key === handledRef.current) return;
        handledRef.current = key;
        foundRef.current(hit);
      }, () => undefined);
    };
    const onFocus = () => detect();
    const onVisibility = () => {
      if (document.visibilityState === "visible") detect();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      cancelled = true;
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [sessionId, intervalMs]);
}