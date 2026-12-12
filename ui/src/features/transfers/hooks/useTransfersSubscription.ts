import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { resolveMessage } from "../../../locales/zh-CN";
import {
  applyTransferEvent,
  applyTransferSnapshot,
  createInitialTransfersState,
  parseTransferEvent,
  parseTransferPortError,
  parseTransferSnapshot,
  settleTransfersFailure,
} from "../state/reducer";
import type { PageNotice, TransferFilter, TransferPort, TransferPortError, TransferStateName, TransferTask, TransfersState } from "../state/types";

type HubOptimisticMap = ReadonlyMap<string, { state: TransferStateName; since: number }>;

export interface TransfersSubscriptionParams {
  sessionId: string;
  transferPort: TransferPort;
  queueKind: "download" | "upload";
  hubTasks: TransferTask[];
  hubSnapshotReady: boolean;
  hubOptimistic: HubOptimisticMap;
  initialFilter?: TransferFilter;
  onSessionChanged: (error: TransferPortError, expectedSessionId: string) => void;
  setNotice: Dispatch<SetStateAction<PageNotice | null>>;
}

export function useTransfersSubscription({
  sessionId,
  transferPort,
  queueKind,
  hubTasks,
  hubSnapshotReady,
  hubOptimistic,
  initialFilter,
  onSessionChanged,
  setNotice,
}: TransfersSubscriptionParams) {
  const [state, setState] = useState<TransfersState>(() => ({
    ...createInitialTransfersState(sessionId),
    queueKind,
    tasks: hubTasks,
    revision: hubSnapshotReady ? 0 : -1,
    loadStatus: hubSnapshotReady ? "ready" : "loading",
    optimistic: new Map(hubOptimistic),
    ...(initialFilter ? { filter: initialFilter } : {}),
  }));
  const [syncEpoch, setSyncEpoch] = useState(0);
  const mountedRef = useRef(true);
  const portRef = useRef(transferPort);
  portRef.current = transferPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;

  const updateTransfers = useCallback((updater: (prev: TransfersState) => TransfersState) => {
    setState((prev) => updater(prev));
  }, []);

  // AUD-R07: Set-based pruning — a thousand-item hub refresh must stay O(n).
  useEffect(() => {
    updateTransfers((prev) => {
      const alive = new Set(hubTasks.map((task) => task.transferId));
      return {
        ...prev,
        tasks: hubTasks,
        selectedIds: prev.selectedIds.filter((id) => alive.has(id)),
        loadStatus: hubSnapshotReady ? "ready" : prev.loadStatus,
        optimistic: new Map(hubOptimistic),
      };
    });
  }, [hubTasks, hubSnapshotReady, hubOptimistic, updateTransfers]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const applySnapshot = useCallback((raw: unknown) => {
    const parsed = parseTransferSnapshot(raw);
    if (!parsed) {
      setNotice({ tone: "error", message: resolveMessage("transfer.invalid_response") });
      return;
    }
    if (parsed.sessionId !== sessionId) return;
    updateTransfers((prev) => applyTransferSnapshot(prev, parsed));
  }, [sessionId, updateTransfers]);

  useEffect(() => {
    let disposed = false;
    const report = (error: unknown) => {
      if (disposed) return;
      const parsed = parseTransferPortError(error);
      if (parsed.code === "session_changed") {
        onSessionChangedRef.current(parsed, sessionId);
        return;
      }
      updateTransfers((prev) => settleTransfersFailure(prev, parsed));
    };
    const unsubscribe = portRef.current.subscribe({
      expectedSessionId: sessionId,
      onError: report,
      onEvent: (raw) => {
        if (disposed) return;
        const event = parseTransferEvent(raw);
        if (!event) {
          report({ code: "transfer_invalid_response", messageKey: "transfer.invalid_response", retry: "manual" });
          return;
        }
        if (event.sessionId !== sessionId) return;
        if (event.kind === "resync_required") {
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
            (result) => { if (!disposed) applySnapshot(result); },
            report,
          );
          return;
        }
        updateTransfers((prev) => applyTransferEvent(prev, event).state);
      },
    });
    return () => {
      disposed = true;
      unsubscribe();
    };
  }, [sessionId, syncEpoch, applySnapshot, updateTransfers]);

  return {
    state,
    syncEpoch,
    setSyncEpoch,
    mountedRef,
    portRef,
    onSessionChangedRef,
    updateTransfers,
    applySnapshot,
  };
}
