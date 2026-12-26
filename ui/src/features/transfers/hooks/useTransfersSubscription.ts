import { useCallback, useEffect, useRef, useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { resolveMessage } from "../../../locales/zh-CN";
import {
  applyTransferEvent,
  applyTransferSnapshot,
  createInitialTransfersState,
  parseTransferPortError,
  parseTransferSnapshot,
  routeTransferStreamEvent,
  selectableTransferIds,
  settleTransfersFailure,
} from "../state/reducer";
import type { UploadFolderStreamEvent } from "../state/folderJobs";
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
  onFolderEvent?: (event: UploadFolderStreamEvent) => void;
  onResyncFolders?: () => void;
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
  onFolderEvent,
  onResyncFolders,
  onSessionChanged,
  setNotice,
}: TransfersSubscriptionParams) {
  const [state, setState] = useState<TransfersState>(() => ({
    ...createInitialTransfersState(sessionId),
    queueKind,
    filter: initialFilter ?? (queueKind === "upload" ? "all" : "active"),
    tasks: hubTasks,
    revision: hubSnapshotReady ? 0 : -1,
    loadStatus: hubSnapshotReady ? "ready" : "loading",
    optimistic: new Map(hubOptimistic),
    optimisticRemoving: new Map(),
  }));
  const [syncEpoch, setSyncEpoch] = useState(0);
  const mountedRef = useRef(true);
  const portRef = useRef(transferPort);
  portRef.current = transferPort;
  const onSessionChangedRef = useRef(onSessionChanged);
  onSessionChangedRef.current = onSessionChanged;
  const onFolderEventRef = useRef(onFolderEvent);
  onFolderEventRef.current = onFolderEvent;
  const onResyncFoldersRef = useRef(onResyncFolders);
  onResyncFoldersRef.current = onResyncFolders;
  const revisionRef = useRef(state.revision);
  revisionRef.current = state.revision;

  const updateTransfers = useCallback((updater: (prev: TransfersState) => TransfersState) => {
    setState((prev) => updater(prev));
  }, []);

  // AUD-R07: Set-based pruning — a thousand-item hub refresh must stay O(n).
  // CON-P-2: rows hidden by an in-flight removal stay hidden even when the hub still
  // lists them; CONS-R1: selection is narrowed to the current queue+filter visible set.
  useEffect(() => {
    updateTransfers((prev) => {
      const tasks = hubTasks.filter((task) => !prev.optimisticRemoving.has(task.transferId));
      const selectable = selectableTransferIds(prev, tasks);
      return {
        ...prev,
        tasks,
        selectedIds: prev.selectedIds.filter((id) => selectable.has(id)),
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
        routeTransferStreamEvent(raw, sessionId, {
          onInvalid: report,
          onFolderEvent: (event) => onFolderEventRef.current?.(event),
          onResync: (neededRevision) => {
            onResyncFoldersRef.current?.();
            if (revisionRef.current >= 0 && neededRevision <= revisionRef.current) return;
            void portRef.current.getSnapshot({ expectedSessionId: sessionId }).then(
              (result) => { if (!disposed) applySnapshot(result); },
              report,
            );
          },
          onTaskEvent: (event) => updateTransfers((prev) => applyTransferEvent(prev, event).state),
        });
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
