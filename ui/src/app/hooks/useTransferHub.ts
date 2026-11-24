import { useCallback, useEffect, useMemo, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { CloudSnapshot } from "../../domain/cloud";
import type { CloudPort } from "../../features/cloud-downloads";
import type { DriveEntry } from "../../features/files";
import type { QueueSectionSummary, QueueSummary } from "../../features/floating-bubble";
import type { EnqueueResult, TransferFilter, TransferPort, TransferTask } from "../../features/transfers";
import { createQueueHub } from "../../ipc/queueHub";
import { zhCN } from "../../locales/zh-CN";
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
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setContentRevision: Dispatch<SetStateAction<number>>;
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
  setActivePage,
  setContentRevision,
}: UseTransferHubOptions) {
  const [downloadRequest, setDownloadRequest] = useState<{ entries: DriveEntry[] } | null>(null);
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
    return queue.subscribe({
      expectedSessionId: sessionId,
      onEvent: (event) => {
        if (activeSessionIdRef.current !== event.sessionId) return;
        if (event.kind === "snapshot") {
          tasks = new Map(event.tasks.map((task) => [task.transferId, task]));
          // §2.8: the hub's revision -1 placeholder is not an authoritative snapshot.
          setTransferSnapshotReady(event.revision >= 0);
        } else if (event.kind === "delta") {
          if (event.update.type === "task") {
            tasks.set(event.update.task.transferId, event.update.task);
          } else {
            tasks.delete(event.update.transferId);
          }
        } else {
          return;
        }
        const observed = event.kind === "delta" && event.update.type === "task"
          ? [event.update.task] : event.kind === "snapshot" ? event.tasks : [];
        let changed = false;
        for (const task of observed) {
          if (task.queueKind !== "upload" || task.state !== "completed" || completed.has(task.transferId)) continue;
          completed.add(task.transferId);
          changed = true;
        }
        if (initialized && changed) setContentRevision((n) => n + 1);
        initialized = true;
        setTransferTasks([...tasks.values()]);
      },
    });
  }, [activeSessionIdRef, queue, sessionId, setContentRevision]);

  const queueSummary = useMemo<QueueSummary | null>(() => {
    if (!sessionId) return null;
    const sectionFor = (kind: "upload" | "download"): QueueSectionSummary => {
      const scoped = transferTasks.filter((task) => (task.queueKind ?? "download") === kind);
      const active = scoped.filter((task) =>
        task.state === "queued" || task.state === "running" || task.state === "pausing");
      return {
        activeCount: active.length,
        completedCount: scoped.filter((task) => task.state === "completed").length,
        failedCount: scoped.filter((task) => task.state === "failed").length,
        recent: active.slice(0, 3).map((task) => ({ taskId: task.transferId, name: task.name, state: task.state })),
      };
    };
    const cloud: QueueSectionSummary | undefined = cloudPort && canListCloud && cloudSnapshot ? {
      activeCount: cloudSnapshot.active.length,
      completedCount: cloudSnapshot.completedCount,
      failedCount: cloudSnapshot.failedCount,
      unresolvedCount: cloudSnapshot.unresolved.length,
      transferredBytes: cloudSnapshot.transferredBytes,
      totalBytes: cloudSnapshot.totalBytes,
      recent: [...cloudSnapshot.active, ...cloudSnapshot.unresolved].slice(0, 3)
        .map((task) => ({ taskId: task.taskId, name: task.fileName, state: task.state })),
    } : undefined;
    const upload = canUpload ? sectionFor("upload") : undefined;
    const download = transferPort && canDownload ? sectionFor("download") : undefined;
    return { sessionId, cloud, upload, download };
  }, [sessionId, cloudPort, canListCloud, cloudSnapshot, canUpload, transferPort, canDownload, transferTasks]);

  const handleDownload = useCallback((entries: DriveEntry[]) => {
    if (!transferPort || !canDownload || entries.length === 0) return;
    setDownloadRequest({ entries });
  }, [transferPort, canDownload]);

  const handleEnqueued = useCallback((result: EnqueueResult) => {
    setDownloadRequest(null);
    setTransferNotice(result.partialFailures.length > 0
      ? zhCN.transfers.partialFailed(result.partialFailures.map((failure) => failure.name).join("、"))
      : null);
    setActivePage("transfers");
    setQueueKind("download");
    setTransferFilter(undefined);
    setTransferEpoch((n) => n + 1);
  }, [setActivePage]);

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
