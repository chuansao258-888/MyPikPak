import { useEffect, useRef } from "react";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";

/** CLIP-2c: window-focus magnet reads are spaced by at least this interval. */
export const CLIPBOARD_MAGNET_INTERVAL_MS = 2_000;

interface UseClipboardMagnetDetectOptions {
  enabled: boolean;
  sessionId: string | null;
  detectMagnet?: (input: { expectedSessionId: string }) => Promise<ClipboardMagnetHit | null>;
  onFound: (hit: ClipboardMagnetHit) => void;
  /** Test seam: injectable clock; focus events are observed on the window. */
  now?: () => number;
  intervalMs?: number;
}

/**
 * CLIP-2c: on window focus (throttled), ask the desktop for a magnet hit. The
 * desktop owns the preference and its own throttle; this hook only adds the
 * per-fingerprint prompt memory, so an ignored or already-shown link never
 * interrupts again until the session changes.
 */
export function useClipboardMagnetDetect({
  enabled,
  sessionId,
  detectMagnet,
  onFound,
  now = () => Date.now(),
  intervalMs = CLIPBOARD_MAGNET_INTERVAL_MS,
}: UseClipboardMagnetDetectOptions) {
  const lastReadRef = useRef(0);
  const handledRef = useRef<string | null>(null);
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const detectRef = useRef(detectMagnet);
  detectRef.current = detectMagnet;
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
      if (!enabledRef.current || !sessionId || !detectRef.current) return;
      const stamp = nowRef.current();
      if (stamp - lastReadRef.current < intervalMs) return;
      lastReadRef.current = stamp;
      void detectRef.current({ expectedSessionId: sessionId }).then((hit) => {
        if (cancelled || !enabledRef.current || !hit) return;
        if (hit.fingerprint === handledRef.current) return;
        handledRef.current = hit.fingerprint;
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
