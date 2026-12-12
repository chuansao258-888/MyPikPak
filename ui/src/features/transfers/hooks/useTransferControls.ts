import { useCallback, useRef, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import { parseTransferPortError } from "../state/reducer";
import type { PageNotice } from "../state/types";
import type { TransferControlAction, TransferPort, TransferPortError, TransferStateName, TransferTask } from "../state/types";
import { clearOptimisticTransferStates, setOptimisticTransferStates } from "../state/reducer";
import type { TransfersState } from "../state/types";

// AUD-R04: the hub hands back the settlement for this exact optimistic batch;
// controls must call it on every command-completion path, mounted or not.
export type ControlSettlement = (snapshot: { tasks: TransferTask[]; revision?: number } | null) => void;

export interface TransferControlsParams {
  sessionId: string;
  portRef: RefObject<TransferPort>;
  mountedRef: RefObject<boolean>;
  onSessionChangedRef: RefObject<(error: TransferPortError, expectedSessionId: string) => void>;
  applySnapshot: (raw: unknown) => void;
  updateTransfers: (updater: (prev: TransfersState) => TransfersState) => void;
  tasks: TransferTask[];
  onOptimisticControl: (changes: ReadonlyMap<string, TransferStateName>) => ControlSettlement | void;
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
    const transferIds: string[] = [];
    for (const id of requestedIds) {
      if (pending.has(id)) continue;
      pending.add(id);
      transferIds.push(id);
    }
    if (transferIds.length === 0) return;
    // AUD-R07: one pass over the task list builds the whole batch projection;
    // uploads and uncontrollable entries keep their authoritative state.
    const requested = new Set(transferIds);
    const changes = new Map<string, TransferStateName>();
    const previous = new Map<string, TransferStateName>();
    for (const task of tasks) {
      if (!requested.has(task.transferId) || task.queueKind === "upload") continue;
      const nextState = action === "pause"
        ? task.state === "running" ? "pausing" : task.state === "queued" ? "paused" : null
        : action === "resume" && task.state === "paused" ? "queued"
          : action === "retry" && task.state === "failed" ? "queued" : null;
      if (!nextState) continue;
      previous.set(task.transferId, task.state);
      changes.set(task.transferId, nextState);
    }
    setBusyIds([...pending]);
    const release = () => {
      for (const id of transferIds) pending.delete(id);
      if (mountedRef.current) setBusyIds([...pending]);
    };
    const since = Date.now();
    const settledIds = [...changes.keys()];
    const settle = changes.size > 0 ? onOptimisticControl(changes) : undefined;
    if (changes.size > 0) updateTransfers((prev) => setOptimisticTransferStates(prev, changes, since));
    const deliver = (result: { tasks: TransferTask[]; revision?: number } | null) => {
      // AUD-R04: settlement is the hub's job and must run even after page unmount.
      if (typeof settle === "function") settle(result);
      else if (result) onHubReconcile(result, transferIds);
    };
    const localSettle = (restore: boolean) => {
      if (!mountedRef.current) return;
      updateTransfers((prev) => clearOptimisticTransferStates(prev, settledIds, since, restore ? previous : undefined));
    };
    void portRef.current.controlTask({ transferIds, action, expectedSessionId: sessionId }).then(
      (result) => {
        release();
        localSettle(false);
        if (mountedRef.current) applySnapshot(result.snapshot);
        if (result.skippedCount > 0) {
          if (mountedRef.current) setNotice({ tone: "info", message: zhCN.transfers.skippedCount(result.skippedCount) });
          // Skipped entries: one authoritative read-back settles the hub; if it fails,
          // the command's own snapshot is still the freshest data for the settled ids.
          void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
            (snapshot) => {
              if (mountedRef.current) applySnapshot(snapshot);
              deliver(snapshot);
            },
            () => deliver(result.snapshot),
          );
          return;
        }
        deliver(result.snapshot);
      },
      (error) => {
        release();
        const parsed = parseTransferPortError(error);
        localSettle(true);
        if (parsed.code === "session_changed") {
          deliver(null);
          if (mountedRef.current) onSessionChangedRef.current(parsed, sessionId);
          return;
        }
        if (mountedRef.current) {
          setNotice({
            tone: "error",
            message: resolveMessage(parsed.messageKey),
            retry: parsed.retry === "manual" ? () => runControl(transferIds, action) : undefined,
          });
        }
        void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
          (snapshot) => {
            if (mountedRef.current) applySnapshot(snapshot);
            deliver(snapshot);
          },
          () => deliver(null),
        );
      },
    );
  }, [sessionId, tasks, mountedRef, applySnapshot, updateTransfers, onHubReconcile, onOptimisticControl]);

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
