import { useEffect, useRef } from "react";
import type { ClipboardShareHit } from "../../../domain/clipboard";
import { shareHitKey } from "../../../domain/clipboard";

/** CLIP-1a: window-focus trigger, reads spaced by at least this interval. */
export const CLIPBOARD_SHARE_INTERVAL_MS = 2_000;

interface UseClipboardShareDetectOptions {
  enabled: boolean;
  sessionId: string | null;
  readShare?: (input: { expectedSessionId: string }) => Promise<ClipboardShareHit | null>;
  onFound: (hit: ClipboardShareHit) => void;
  /** Test seam: injectable clock; focus events are observed on the window. */
  now?: () => number;
  intervalMs?: number;
}

/**
 * CLIP-1: on window focus (throttled), ask the desktop for a share-link hit.
 * The prompt fires only for content different from the last shown/dismissed
 * hit; a disabled preference performs zero clipboard reads (CLIP-1c/1d).
 */
export function useClipboardShareDetect({
  enabled,
  sessionId,
  readShare,
  onFound,
  now = () => Date.now(),
  intervalMs = CLIPBOARD_SHARE_INTERVAL_MS,
}: UseClipboardShareDetectOptions) {
  const lastReadRef = useRef(0);
  const handledRef = useRef<string | null>(null);
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const readRef = useRef(readShare);
  readRef.current = readShare;
  const foundRef = useRef(onFound);
  foundRef.current = onFound;
  const nowRef = useRef(now);
  nowRef.current = now;

  useEffect(() => {
    handledRef.current = null;
    lastReadRef.current = 0;
  }, [sessionId]);

  useEffect(() => {
    let cancelled = false;
    const detect = () => {
      if (!enabledRef.current || !sessionId || !readRef.current) return;
      const stamp = nowRef.current();
      if (stamp - lastReadRef.current < intervalMs) return;
      lastReadRef.current = stamp;
      void readRef.current({ expectedSessionId: sessionId }).then((hit) => {
        if (cancelled || !enabledRef.current || !hit) return;
        const key = shareHitKey(hit);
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
