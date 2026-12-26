import { useCallback, useEffect, useRef, useState, type MutableRefObject } from "react";
import type { QueueSummary } from "../../features/floating-bubble";
import type { TransferPort } from "../../features/transfers";
import type { LocalTransferCountResult } from "./useLocalTransferCount";

export type LogoutState = { kind: "confirm" | "unknown"; count: number | null; baseline: number | null };

interface UseLogoutGuardOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  transferPort?: TransferPort;
  queue: TransferPort | undefined;
  transferSnapshotReady: boolean;
  queueSummary: QueueSummary | null;
  readLocalTransferCount: () => Promise<LocalTransferCountResult>;
  logoutInFlightRef: MutableRefObject<boolean>;
  confirmZero?: boolean;
  onPerformLogout: () => void;
}

export function useLogoutGuard({
  sessionId,
  activeSessionIdRef,
  transferPort,
  queue,
  transferSnapshotReady,
  queueSummary,
  readLocalTransferCount,
  logoutInFlightRef,
  confirmZero = false,
  onPerformLogout,
}: UseLogoutGuardOptions) {
  // OQ-04/§2.8: confirm only while local transfers are active; cloud tasks keep running.
  const [logoutConfirm, setLogoutConfirm] = useState<LogoutState | null>(null);
  const [logoutPending, setLogoutPending] = useState(false);
  const [logoutRereading, setLogoutRereading] = useState(false);
  const [logoutOrigin, setLogoutOrigin] = useState<HTMLElement | null>(null);
  const logoutBusy = useRef(false);
  const logoutRequestToken = useRef(0);
  const handleLogoutRef = useRef<() => void>(onPerformLogout);
  handleLogoutRef.current = onPerformLogout;

  useEffect(() => {
    logoutRequestToken.current += 1;
    setLogoutConfirm(null);
    logoutBusy.current = false;
    setLogoutPending(false);
    setLogoutRereading(false);
  }, [sessionId]);

  const resetLogoutGuard = useCallback(() => {
    logoutRequestToken.current += 1;
    setLogoutConfirm(null);
    setLogoutPending(false);
    setLogoutRereading(false);
  }, []);

  const cancelLogout = useCallback(() => {
    if (logoutBusy.current) return;
    setLogoutConfirm(null);
    setLogoutOrigin(null);
  }, []);

  const abandonLogout = useCallback(() => {
    logoutRequestToken.current += 1;
    logoutBusy.current = false;
    setLogoutConfirm(null);
    setLogoutPending(false);
    setLogoutRereading(false);
    setLogoutOrigin(null);
  }, []);

  const requestLogout = useCallback((origin?: HTMLElement | null) => {
    if (logoutInFlightRef.current || logoutBusy.current) return;
    setLogoutOrigin(origin ?? null);
    if (!transferPort || !queue) {
      if (confirmZero) setLogoutConfirm({ kind: "confirm", count: 0, baseline: 0 });
      else handleLogoutRef.current();
      return;
    }
    if (transferSnapshotReady) {
      const active = (queueSummary?.download?.activeCount ?? 0) + (queueSummary?.upload?.activeCount ?? 0)
        + (queueSummary?.upload?.pausedSendingCount ?? 0);
      if (active > 0 || confirmZero) setLogoutConfirm({ kind: "confirm", count: active, baseline: active });
      else handleLogoutRef.current();
      return;
    }
    // Port present without a snapshot: wait ≤1 s for getSnapshot before deciding.
    logoutBusy.current = true;
    setLogoutPending(true);
    const expected = activeSessionIdRef.current;
    const requestToken = ++logoutRequestToken.current;
    void readLocalTransferCount().then((result) => {
      if (requestToken !== logoutRequestToken.current || activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutPending(false);
      if (result.kind === "late") return;
      if (result.kind !== "ok") {
        setLogoutConfirm({ kind: "unknown", count: null, baseline: null });
        return;
      }
      if (result.count > 0 || confirmZero) setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
      else handleLogoutRef.current();
    });
  }, [activeSessionIdRef, confirmZero, logoutInFlightRef, queue, queueSummary, readLocalTransferCount, transferPort, transferSnapshotReady]);

  const confirmLogout = useCallback(() => {
    const state = logoutConfirm;
    if (!state || state.kind !== "confirm" || logoutBusy.current) return;
    const expected = activeSessionIdRef.current;
    logoutBusy.current = true;
    setLogoutRereading(true);
    const requestToken = ++logoutRequestToken.current;
    void readLocalTransferCount().then((result) => {
      if (requestToken !== logoutRequestToken.current || activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutRereading(false);
      if (result.kind === "late") return;
      if (result.kind !== "ok") {
        setLogoutConfirm({ kind: "unknown", count: null, baseline: null });
        return;
      }
      if (result.count === state.baseline) {
        setLogoutConfirm(null);
        handleLogoutRef.current();
        return;
      }
      // N changed (including 0): update copy and require a fresh explicit confirmation.
      setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
    });
  }, [activeSessionIdRef, logoutConfirm, readLocalTransferCount]);

  const confirmUnknownLogout = useCallback(() => {
    if (logoutBusy.current) return;
    const expected = activeSessionIdRef.current;
    logoutBusy.current = true;
    setLogoutRereading(true);
    const requestToken = ++logoutRequestToken.current;
    void readLocalTransferCount().then((result) => {
      if (requestToken !== logoutRequestToken.current || activeSessionIdRef.current !== expected) return;
      logoutBusy.current = false;
      setLogoutRereading(false);
      if (result.kind === "late") return;
      if (result.kind === "ok") {
        setLogoutConfirm({ kind: "confirm", count: result.count, baseline: result.count });
        return;
      }
      setLogoutConfirm(null);
      handleLogoutRef.current();
    });
  }, [activeSessionIdRef, readLocalTransferCount]);

  return {
    logoutConfirm,
    logoutPending,
    logoutRereading,
    logoutOrigin,
    requestLogout,
    confirmLogout,
    confirmUnknownLogout,
    cancelLogout,
    abandonLogout,
    resetLogoutGuard,
  };
}
