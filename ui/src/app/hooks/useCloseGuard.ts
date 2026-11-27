import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { CloseRequest, WindowClosePort } from "../../domain/windowClose";
import type { LocalTransferCountResult } from "./useLocalTransferCount";

export type CloseConfirmState = CloseRequest & { kind: "confirm" | "unknown" };

interface UseCloseGuardOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  windowClosePort?: WindowClosePort;
  readLocalTransferCount: () => Promise<LocalTransferCountResult>;
  abandonLogout: () => void;
}

function errorCode(error: unknown): string | undefined {
  return typeof error === "object" && error !== null && "code" in error
    ? String((error as { code?: unknown }).code) : undefined;
}

export function useCloseGuard({
  sessionId, activeSessionIdRef, windowClosePort, readLocalTransferCount, abandonLogout,
}: UseCloseGuardOptions) {
  const [closeConfirm, setCloseConfirm] = useState<CloseConfirmState | null>(null);
  const [rereading, setRereading] = useState(false);
  const generationRef = useRef<number | null>(null);
  const busyRef = useRef(false);
  const abandonLogoutRef = useRef(abandonLogout);
  abandonLogoutRef.current = abandonLogout;

  useEffect(() => {
    generationRef.current = null;
    busyRef.current = false;
    setCloseConfirm(null);
    setRereading(false);
    if (!sessionId || !windowClosePort) return;
    const expectedSession = sessionId;
    const onRequest = (request: CloseRequest) => {
      if (activeSessionIdRef.current !== expectedSession) return;
      // The native close guard normally permits an idle window directly.  If a
      // late/duplicate bridge event still reaches the UI, acknowledge it but
      // never manufacture a zero-task confirmation dialog.
      if (request.activeCount === 0) {
        void windowClosePort.ack(request.generation).catch(() => undefined);
        return;
      }
      if (generationRef.current === request.generation) {
        void windowClosePort.ack(request.generation).catch(() => undefined);
        return;
      }
      void windowClosePort.ack(request.generation).catch(() => undefined);
      generationRef.current = request.generation;
      busyRef.current = false;
      abandonLogoutRef.current();
      setCloseConfirm({ ...request, kind: "confirm" });
      setRereading(false);
    };
    const unsubscribe = windowClosePort.subscribe(onRequest);
    return () => {
      unsubscribe();
      generationRef.current = null;
      busyRef.current = false;
      setCloseConfirm(null);
      setRereading(false);
    };
  }, [activeSessionIdRef, sessionId, windowClosePort]);

  const cancelClose = useCallback(() => {
    const state = closeConfirm;
    const expectedSession = activeSessionIdRef.current;
    if (!state || !expectedSession || busyRef.current) return;
    generationRef.current = null;
    setCloseConfirm(null);
    void windowClosePort?.cancel(state.generation).catch(() => undefined);
  }, [activeSessionIdRef, closeConfirm, windowClosePort]);

  const submitConfirm = useCallback((generation: number, expectedSession: string, state: CloseConfirmState) => {
    if (!windowClosePort) return;
    busyRef.current = true;
    setRereading(true);
    void windowClosePort.confirm(generation).then(() => {
      if (activeSessionIdRef.current !== expectedSession || generationRef.current !== generation) return;
      busyRef.current = false;
      setRereading(false);
      generationRef.current = null;
      setCloseConfirm(null);
    }, (error: unknown) => {
      if (activeSessionIdRef.current !== expectedSession || generationRef.current !== generation) return;
      busyRef.current = false;
      setRereading(false);
      if (errorCode(error) === "stale_request") {
        generationRef.current = null;
        setCloseConfirm(null);
      } else {
        setCloseConfirm({ ...state, kind: "unknown" });
      }
    });
  }, [activeSessionIdRef, windowClosePort]);

  const confirmClose = useCallback(() => {
    const state = closeConfirm;
    const expectedSession = activeSessionIdRef.current;
    if (!state || !expectedSession || busyRef.current || !windowClosePort) return;
    const generation = state.generation;
    if (state.kind === "unknown") {
      submitConfirm(generation, expectedSession, state);
      return;
    }
    busyRef.current = true;
    setRereading(true);
    void readLocalTransferCount().then((result) => {
      if (activeSessionIdRef.current !== expectedSession || generationRef.current !== generation) return;
      if (result.kind === "late") { busyRef.current = false; setRereading(false); return; }
      if (result.kind !== "ok") {
        busyRef.current = false;
        setRereading(false);
        setCloseConfirm({ ...state, kind: "unknown" });
        return;
      }
      if (result.count > 0 && result.count !== state.activeCount) {
        busyRef.current = false;
        setRereading(false);
        setCloseConfirm({ generation, activeCount: result.count, kind: "confirm" });
        return;
      }
      submitConfirm(generation, expectedSession, state);
    });
  }, [activeSessionIdRef, closeConfirm, readLocalTransferCount, submitConfirm, windowClosePort]);

  return { closeConfirm, rereading, cancelClose, confirmClose };
}
