import { useCallback, useRef, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { parseTransferPortError } from "../state/reducer";
import type { PageNotice } from "../state/types";
import type { TransferControlAction, TransferPort, TransferPortError, TransferStateName, TransferTask } from "../state/types";
import { clearOptimisticTransferStates, setOptimisticTransferStates } from "../state/reducer";
import type { TransfersState } from "../state/types";

export interface TransferControlsParams {
  sessionId: string;
  portRef: RefObject<TransferPort>;
  mountedRef: RefObject<boolean>;
  onSessionChangedRef: RefObject<(error: TransferPortError, expectedSessionId: string) => void>;
  applySnapshot: (raw: unknown) => void;
  updateTransfers: (updater: (prev: TransfersState) => TransfersState) => void;
  tasks: TransferTask[];
  onOptimisticControl: (ids: string[], state: TransferStateName) => void;
  onHubReconcile: (snapshot: { tasks: TransferTask[] }, settledIds?: string[]) => void;
  setNotice: Dispatch<SetStateAction<PageNotice | null>>;
  onReconcileUpload?: (id: string) => Promise<{ outcome: "confirmed" | "unknown" | "failed" }>;
}

export function useTransferControls({
  sessionId,
  portRef,
  mountedRef,
  onSessionChangedRef,
  applySnapshot,
  updateTransfers,
  tasks,
  onOptimisticControl,
  onHubReconcile,
  setNotice,
  onReconcileUpload,
}: TransferControlsParams) {
  const [busyIds, setBusyIds] = useState<string[]>([]);
  const controlInFlight = useRef(new Set<string>());
  const uploadLabels = zhCN.uploads;

  const runControl = useCallback((requestedIds: string[], action: TransferControlAction) => {
    const pending = controlInFlight.current;
    const transferIds = requestedIds.filter((id) => !pending.has(id));
    if (transferIds.length === 0) return;
    for (const id of transferIds) pending.add(id);
    const optimisticStates = transferIds.flatMap((id) => {
      const task = tasks.find((item) => item.transferId === id);
      if (!task || task.queueKind === "upload") return [];
      const optimisticState = action === "pause"
        ? task.state === "queued" || task.state === "running" ? "pausing" : null
        : action === "resume" && task.state === "paused" ? "queued"
          : action === "retry" && task.state === "failed" ? "queued" : null;
      return optimisticState ? [{ id, state: optimisticState as TransferStateName }] : [];
    });
    for (const item of optimisticStates) onOptimisticControl([item.id], item.state);
    updateTransfers((prev) => {
      let next = prev;
      for (const item of optimisticStates) next = setOptimisticTransferStates(next, [item.id], item.state);
      return next;
    });
    setBusyIds([...pending]);
    const release = () => {
      for (const id of transferIds) pending.delete(id);
      setBusyIds([...pending]);
    };
    void portRef.current.controlTask({ transferIds, action, expectedSessionId: sessionId }).then(
      (result) => {
        if (!mountedRef.current) return;
        release();
        updateTransfers((prev) => clearOptimisticTransferStates(prev, transferIds));
        applySnapshot(result.snapshot);
        onHubReconcile(result.snapshot, transferIds);
        if (result.skippedCount > 0) {
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then((snapshot) => {
            applySnapshot(snapshot);
            onHubReconcile(snapshot, transferIds);
          }, () => undefined);
          setNotice({ tone: "info", message: zhCN.transfers.skippedCount(result.skippedCount) });
        }
      },
      (error) => {
        if (!mountedRef.current) return;
        release();
        updateTransfers((prev) => clearOptimisticTransferStates(prev, transferIds));
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        setNotice({
          tone: "error",
          message: resolveMessage(parsed.messageKey),
          retry: parsed.retry === "manual" ? () => runControl(transferIds, action) : undefined,
        });
        void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then((snapshot) => {
          applySnapshot(snapshot);
          onHubReconcile(snapshot, transferIds);
        }, () => undefined);
      },
    );
  }, [sessionId, tasks, applySnapshot, updateTransfers, onHubReconcile, onOptimisticControl]);

  const handleReveal = (task: TransferTask) => {
    void portRef.current.reveal({ transferId: task.transferId, expectedSessionId: sessionId }).then(
      (result) => {
        if (!mountedRef.current) return;
        if (result.status === "missing_or_replaced") {
          setNotice({ tone: "error", message: zhCN.transfers.revealMissing(result.targetName) });
        } else {
          setNotice(null);
        }
      },
      (error) => {
        if (!mountedRef.current) return;
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") {
          onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        if (parsed.code === "transfer_not_found") {
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
            (raw) => { if (mountedRef.current) applySnapshot(raw); },
            () => undefined,
          );
        }
        setNotice({ tone: "error", message: resolveMessage(parsed.messageKey) });
      },
    );
  };

  const reconcile = (id: string) => {
    if (!onReconcileUpload || controlInFlight.current.has(id)) return;
    controlInFlight.current.add(id);
    setBusyIds([...controlInFlight.current]);
    void onReconcileUpload(id).then(
      ({ outcome }) => {
        if (!mountedRef.current) return;
        setNotice({ tone: "info", message: outcome === "confirmed" ? uploadLabels.reconcileConfirmed
          : outcome === "failed" ? uploadLabels.reconcileFailed : uploadLabels.reconcileUnknown });
      },
      (error: unknown) => {
        if (!mountedRef.current) return;
        const parsed = parseTransferPortError(error);
        if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
        else setNotice({ tone: "error", message: resolveMessage(parsed.messageKey) });
      },
    ).finally(() => {
      controlInFlight.current.delete(id);
      if (mountedRef.current) setBusyIds([...controlInFlight.current]);
    });
  };

  return { busyIds, controlInFlight, runControl, handleReveal, reconcile };
}
