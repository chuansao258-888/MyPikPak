import { useCallback, useEffect, useMemo, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { CloudSnapshot } from "../../domain/cloud";
import type { CloudPort } from "../../features/cloud-downloads";
import type { DriveEntry } from "../../features/files";
import type { QueueSectionSummary, QueueSummary } from "../../features/floating-bubble";
import { parseTransferPortError, type EnqueueResult, type TransferFilter, type TransferPort, type TransferTask } from "../../features/transfers";
import { createQueueHub } from "../../ipc/queueHub";
import { resolveMessage, zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

interface UseTransferHubOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  transferPort?: TransferPort;
  canDownload: boolean;
  canUpload: boolean;
  cloudPort?: CloudPort;
  canListCloud: boolean;
  cloudSnapshot: CloudSnapshot | null;
  askBeforeDownload?: boolean;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setContentRevision: Dispatch<SetStateAction<number>>;
  /** ACC-Q01: quota refresh after uploads turn completed; TRF-U06 coalesces
   * uploads' completions to at most one call per second (no contentRevision
   * bump — the listing refreshes from the published DriveChange). */
  onUploadCompleted?: () => void;
  /** UX-1: show in-place feedback toast instead of jumping to transfers page. */
  onEnqueuedNotice?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
}

export function useTransferHub({
  sessionId,
  activeSessionIdRef,
  transferPort,
  canDownload,
  canUpload,
  cloudPort,
  canListCloud,
  cloudSnapshot,
  askBeforeDownload = true,
  setActivePage,
  onUploadCompleted,
  onEnqueuedNotice,
}: UseTransferHubOptions) {
  const [downloadRequest, setDownloadRequest] = useState<{ entries: DriveEntry[]; onEnqueued?: () => void } | null>(null);
  const [transferNotice, setTransferNotice] = useState<string | null>(null);
  const [transferSnapshotReady, setTransferSnapshotReady] = useState(false);
  const [queueKind, setQueueKind] = useState<"upload" | "download">("download");
  const [transferFilter, setTransferFilter] = useState<TransferFilter | undefined>();
  const [transferEpoch, setTransferEpoch] = useState(0);
  const [transferTasks, setTransferTasks] = useState<TransferTask[]>([]);

  const queue = useMemo(() => transferPort && sessionId
    ? createQueueHub(transferPort, sessionId) : transferPort, [transferPort, sessionId]);

  useEffect(() => {
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch(0);
    setTransferSnapshotReady(false);
  }, [sessionId]);

  useEffect(() => {
    if (!queue || !sessionId) {
      setTransferTasks([]);
      setTransferSnapshotReady(false);
      return;
    }
    let tasks = new Map<string, TransferTask>();
    const completed = new Set<string>();
    let initialized = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    // UPL-FIX I-08 / TRF-U06: upload completion no longer bumps contentRevision
    // (the core refresh publishes a DriveChange instead); the quota callback is
    // coalesced to at most one call per second (trailing).
    let uploadCompletedTimer: ReturnType<typeof setTimeout> | undefined;
    const scheduleUploadCompleted = () => {
      if (uploadCompletedTimer !== undefined) return;
      uploadCompletedTimer = setTimeout(() => {
        uploadCompletedTimer = undefined;
        onUploadCompleted?.();
      }, 1000);
    };
    const flush = () => {
      if (timer !== undefined) clearTimeout(timer);
      timer = undefined;
      if (activeSessionIdRef.current === sessionId) setTransferTasks([...tasks.values()]);
    };
    const unsubscribe = queue.subscribe({
      expectedSessionId: sessionId,
      onEvent: (event) => {
        if (activeSessionIdRef.current !== event.sessionId) return;
        let immediate = true;
        if (event.kind === "snapshot") {
          tasks = new Map(event.tasks.map((task) => [task.transferId, task]));
          // §2.8: the hub's revision -1 placeholder is not an authoritative snapshot.
          setTransferSnapshotReady(event.revision >= 0);
        } else if (event.kind === "delta") {
          if (event.update.type === "task") {
            const previous = tasks.get(event.update.task.transferId);
            immediate = !previous || previous.state !== event.update.task.state ||
              !["running", "queued", "pausing"].includes(event.update.task.state);
            tasks.set(event.update.task.transferId, event.update.task);
          } else {
            tasks.delete(event.update.transferId);
          }
        } else {
          return;
        }
        const observed = event.kind === "delta" && event.update.type === "task"
          ? [event.update.task] : event.kind === "snapshot" ? event.tasks : [];
        for (const task of observed) {
          if (task.queueKind !== "upload" || task.state !== "completed" || completed.has(task.transferId)) continue;
          completed.add(task.transferId);
          if (initialized) scheduleUploadCompleted();
        }
        initialized = true;
        if (immediate) flush();
        else if (timer === undefined) timer = setTimeout(flush, 200);
      },
    });
    return () => {
      if (timer !== undefined) clearTimeout(timer);
      if (uploadCompletedTimer !== undefined) clearTimeout(uploadCompletedTimer);
      unsubscribe();
    };
  }, [activeSessionIdRef, queue, sessionId, onUploadCompleted]);

  const queueSummary = useMemo<QueueSummary | null>(() => {
    if (!sessionId) return null;
    // BUB-2a: every tab carries its full list; the panel scrolls instead of
    // truncating, so nothing is silently hidden from the bubble.
    const sectionFor = (kind: "upload" | "download"): QueueSectionSummary => {
      const scoped = transferTasks.filter((task) => (task.queueKind ?? "download") === kind);
      const active = scoped.filter((task) =>
        task.state === "queued" || task.state === "running" || task.state === "pausing");
      return {
        activeCount: active.length,
        completedCount: scoped.filter((task) => task.state === "completed").length,
        failedCount: scoped.filter((task) => task.state === "failed").length,
        recent: active.map((task) => ({
          taskId: task.transferId,
          name: task.name,
          state: task.state,
          source: kind,
          progressPercent: task.totalBytes && task.totalBytes > 0
            ? Math.min(100, Math.round((task.transferredBytes / task.totalBytes) * 100))
            : undefined,
        })),
      };
    };
    const cloud: QueueSectionSummary | undefined = cloudPort && canListCloud && cloudSnapshot ? {
      activeCount: cloudSnapshot.active.length,
      completedCount: cloudSnapshot.completedCount,
      failedCount: cloudSnapshot.failedCount,
      unresolvedCount: cloudSnapshot.unresolved.length,
      transferredBytes: cloudSnapshot.transferredBytes,
      totalBytes: cloudSnapshot.totalBytes,
      recent: [...cloudSnapshot.active, ...cloudSnapshot.unresolved]
        .map((task) => ({
          taskId: task.taskId,
          name: task.fileName,
          state: task.state,
          source: "cloud" as const,
          progressPercent: task.progressPermille > 0
            ? Math.min(100, Math.round(task.progressPermille / 10))
            : undefined,
        })),
    } : undefined;
    const upload = canUpload ? sectionFor("upload") : undefined;
    const download = transferPort && canDownload ? sectionFor("download") : undefined;
    // BUB-2a: the 已完成 tab merges finished and failed rows from all queues.
    const finishedState = (state: string) => state === "completed" || state === "failed";
    const completedRows = [
      ...(transferTasks
        .filter((task) => finishedState(task.state))
        .map((task) => ({
          taskId: task.transferId,
          name: task.name,
          state: task.state,
          source: (task.queueKind ?? "download") === "upload"
            ? "upload" as const : "download" as const,
        }))),
      ...((cloudSnapshot?.active ?? []).filter((task) => finishedState(task.state))
        .map((task) => ({
          taskId: task.taskId, name: task.fileName, state: task.state, source: "cloud" as const,
        }))),
    ];
    return { sessionId, cloud, upload, download, completedRows };
  }, [sessionId, cloudPort, canListCloud, cloudSnapshot, canUpload, transferPort, canDownload, transferTasks]);

  const handleEnqueued = useCallback((result: EnqueueResult, onEnqueued?: () => void) => {
    setDownloadRequest(null);
    if (result.acceptedTransferIds.length > 0) onEnqueued?.();
    const partialMsg = result.partialFailures.length > 0
      ? zhCN.transfers.partialFailed(result.partialFailures.map((failure) => failure.name).join("、"))
      : null;
    setTransferNotice(partialMsg);
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch((n) => n + 1);
    const action = { label: "查看", onClick: () => { setQueueKind("download"); setTransferFilter(undefined); setActivePage("transfers"); } };
    if (partialMsg) {
      onEnqueuedNotice?.(partialMsg, "alert", action);
    } else if (result.acceptedTransferIds.length > 0) {
      onEnqueuedNotice?.(zhCN.transfers.enqueuedToast(result.acceptedTransferIds.length), "check", action);
    }
  }, [onEnqueuedNotice, setActivePage]);

  const handleDownload = useCallback((entries: DriveEntry[], onEnqueued?: () => void) => {
    if (!transferPort || !canDownload || entries.length === 0) return;
    if (!askBeforeDownload && sessionId) {
      const expected = sessionId;
      void transferPort.prepareDestination({ expectedSessionId: expected })
        .then(
          (dest) => {
            if (activeSessionIdRef.current !== expected) return;
            if (dest.fellBack) {
              setDownloadRequest({ entries, onEnqueued });
              return;
            }
            const reqId = crypto.randomUUID();
            return transferPort.enqueueDownload({
              entryIds: entries.map((entry) => entry.id),
              destinationGrant: dest.destinationGrant,
              expectedSessionId: expected,
              requestId: reqId,
            }).then(
              (result) => {
                if (activeSessionIdRef.current !== expected) return;
                if (result.acceptedTransferIds.length > 0) {
                  handleEnqueued(result, onEnqueued);
                } else {
                  setDownloadRequest({ entries, onEnqueued });
                }
              },
              (err) => {
                if (activeSessionIdRef.current !== expected) return;
                const parsed = parseTransferPortError(err);
                if (parsed.retry === "reconcile" || parsed.code === "outcome_unknown") {
                  const notice = resolveMessage(parsed.messageKey);
                  setTransferNotice(notice);
                  setQueueKind("download");
                  setTransferEpoch((n) => n + 1);
                  onEnqueuedNotice?.(notice, "alert");
                  return;
                }
                setDownloadRequest({ entries, onEnqueued });
              },
            );
          },
          () => {
            if (activeSessionIdRef.current === expected) {
              setDownloadRequest({ entries, onEnqueued });
            }
          },
        );
      return;
    }
    setDownloadRequest({ entries, onEnqueued });
  }, [transferPort, canDownload, askBeforeDownload, sessionId, activeSessionIdRef, handleEnqueued, onEnqueuedNotice]);

  const handleTransfersNav = useCallback(() => {
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  }, [setActivePage]);

  const openTransfersQueue = useCallback((kind: "upload" | "download", filter?: TransferFilter) => {
    setQueueKind(kind);
    setTransferFilter(filter);
    setTransferEpoch((n) => n + 1);
    setActivePage("transfers");
  }, [setActivePage]);

  return {
    queue,
    queueSummary,
    transferTasks,
    transferSnapshotReady,
    downloadRequest,
    setDownloadRequest,
    transferNotice,
    setTransferNotice,
    queueKind,
    setQueueKind,
    transferFilter,
    setTransferFilter,
    transferEpoch,
    setTransferEpoch,
    handleDownload,
    handleEnqueued,
    handleTransfersNav,
    openTransfersQueue,
  };
}
