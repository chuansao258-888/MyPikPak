import { useEffect, useRef } from "react";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";

interface UseExternalMagnetHandoffOptions {
  enabled: boolean;
  sessionId: string | null;
  takePendingMagnet?: (input: { expectedSessionId: string }) => Promise<ClipboardMagnetHit | null>;
  /** MAG-1b: warm-start notification from the single-instance handoff. */
  subscribeExternalMagnet?: (onReceived: () => void) => () => void;
  onHit: (hit: ClipboardMagnetHit) => void;
}

/**
 * MAG-1c: hand `magnet:` links from the OS to the cloud dialog. A cold start is
 * picked up once the session is ready; a warm start arrives through the
 * single-instance event. The hit is a grant id only, so nothing is submitted
 * here — CloudCreateDialog shows it for confirmation.
 */
export function useExternalMagnetHandoff({
  enabled,
  sessionId,
  takePendingMagnet,
  subscribeExternalMagnet,
  onHit,
}: UseExternalMagnetHandoffOptions) {
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  const takeRef = useRef(takePendingMagnet);
  takeRef.current = takePendingMagnet;
  const hitRef = useRef(onHit);
  hitRef.current = onHit;
  const coldTakenRef = useRef<string | null>(null);

  useEffect(() => {
    if (!enabled || !sessionId || !takeRef.current) return;
    const activeSessionId = sessionId;
    const take = () => {
      if (!enabledRef.current || sessionIdRef.current !== activeSessionId) return;
      void takeRef.current!({ expectedSessionId: activeSessionId }).then((hit) => {
        // Gate on session identity rather than effect cancellation so React
        // StrictMode's dev double-mount never drops a cold-start pop.
        if (!hit || !enabledRef.current || sessionIdRef.current !== activeSessionId) return;
        hitRef.current(hit);
      }, () => undefined);
    };
    // Cold start: the queue was filled before the window existed. One attempt
    // per session, so a re-render cannot re-drain it.
    if (coldTakenRef.current !== activeSessionId) {
      coldTakenRef.current = activeSessionId;
      take();
    }
    const unsubscribe = subscribeExternalMagnet?.(take) ?? (() => undefined);
    return () => {
      unsubscribe();
    };
  }, [enabled, sessionId, subscribeExternalMagnet]);
}
