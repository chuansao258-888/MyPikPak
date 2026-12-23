import { useCallback, useEffect, useRef } from "react";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";

interface UseExternalMagnetHandoffOptions {
  enabled: boolean;
  sessionId: string | null;
  /** LNK-2: an in-page card is open; no take may run while busy. */
  busy?: boolean;
  takePendingMagnet?: (input: { expectedSessionId: string }) => Promise<ClipboardMagnetHit | null>;
  /** MAG-1b: warm-start notification from the single-instance handoff. */
  subscribeExternalMagnet?: (onReceived: () => void) => () => void;
  onHit: (hit: ClipboardMagnetHit) => void;
}

/**
 * LNK-2 (MAG-1c amendment): hand `magnet:` links from the OS to the in-page
 * preview card. The hook is idle only when no card is open and no take is
 * running; it takes once when it becomes idle with a session and on the
 * warm-start event while idle. An event while busy needs no memory because
 * closing the card makes the hook idle again.
 */
export function useExternalMagnetHandoff({
  enabled,
  sessionId,
  busy = false,
  takePendingMagnet,
  subscribeExternalMagnet,
  onHit,
}: UseExternalMagnetHandoffOptions) {
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;
  const busyRef = useRef(busy);
  busyRef.current = busy;
  const takeRef = useRef(takePendingMagnet);
  takeRef.current = takePendingMagnet;
  const hitRef = useRef(onHit);
  hitRef.current = onHit;
  const inFlightRef = useRef(false);
  const pendingTakeRef = useRef(false);
  const heldHitRef = useRef<ClipboardMagnetHit | null>(null);
  const coldTakenRef = useRef<string | null>(null);
  const seqRef = useRef(0);
  const previousSessionRef = useRef(sessionId);
  const requestTakeRef = useRef<() => void>(() => undefined);

  useEffect(() => {
    if (previousSessionRef.current === sessionId) return;
    previousSessionRef.current = sessionId;
    seqRef.current += 1;
    inFlightRef.current = false;
    pendingTakeRef.current = false;
    heldHitRef.current = null;
    coldTakenRef.current = null;
  }, [sessionId]);

  const requestTake = useCallback(() => {
    if (
      !enabledRef.current
      || !sessionIdRef.current
      || busyRef.current
      || heldHitRef.current
      || !takeRef.current
    ) {
      return;
    }
    if (inFlightRef.current) {
      pendingTakeRef.current = true;
      return;
    }
    const activeSessionId = sessionIdRef.current;
    const seq = ++seqRef.current;
    inFlightRef.current = true;
    const finish = () => {
      if (seq !== seqRef.current) return false;
      inFlightRef.current = false;
      return true;
    };
    const continueIfPending = () => {
      if (!pendingTakeRef.current) return;
      pendingTakeRef.current = false;
      requestTakeRef.current();
    };
    void takeRef.current({ expectedSessionId: activeSessionId }).then(
      (hit) => {
        if (!finish()) return;
        if (!hit || !enabledRef.current || sessionIdRef.current !== activeSessionId) {
          continueIfPending();
          return;
        }
        pendingTakeRef.current = false;
        if (busyRef.current) {
          heldHitRef.current = hit;
          return;
        }
        hitRef.current(hit);
      },
      () => {
        if (!finish()) return;
        if (coldTakenRef.current === activeSessionId) coldTakenRef.current = null;
        continueIfPending();
      },
    );
  }, []);
  requestTakeRef.current = requestTake;

  useEffect(() => {
    if (!enabled || !sessionId) return;
    const activeSessionId = sessionId;
    const unsubscribe = subscribeExternalMagnet?.(() => {
      if (!enabledRef.current || sessionIdRef.current !== activeSessionId) return;
      requestTakeRef.current();
    }) ?? (() => undefined);
    // Cold start: the queue was filled before the window existed. One attempt
    // per session, so React StrictMode's dev double-mount cannot re-drain it.
    if (coldTakenRef.current !== activeSessionId) {
      coldTakenRef.current = activeSessionId;
      requestTakeRef.current();
    }
    return () => {
      unsubscribe();
    };
  }, [enabled, sessionId, subscribeExternalMagnet]);

  const wasBusyRef = useRef(busy);
  useEffect(() => {
    const wasBusy = wasBusyRef.current;
    wasBusyRef.current = busy;
    if (busy || !wasBusy || !enabled || !sessionId) return;
    const held = heldHitRef.current;
    if (held && sessionIdRef.current === sessionId) {
      heldHitRef.current = null;
      hitRef.current(held);
      return;
    }
    requestTakeRef.current();
  }, [busy, enabled, sessionId]);
}
