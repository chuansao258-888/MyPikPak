import { useEffect, useMemo, useState } from "react";
import type { Dispatch, RefObject, SetStateAction } from "react";
import type { FolderPickerDialogProps, IconName } from "../../../components";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type {
  ArchiveExtractState,
  ArchivePort,
  ArchivePortError,
  ExtractStatus,
} from "../state/types";

const labels = zhCN.archive;

export interface ExtractJob {
  operationId: string;
  state: ArchiveExtractState;
  completedCount: number;
  totalCount: number;
  targetFolderId: string | null;
  targetName: string;
  extractId: string | null;
}

export function useExtractJob({
  port,
  sessionId,
  archiveFileId,
  handleFailure,
  setNotice,
  showToast,
  selected,
  password,
  meta,
  listFolders,
  openWithPassword,
  extractOperation,
}: {
  port: ArchivePort;
  sessionId: string;
  archiveFileId: string;
  handleFailure: (raw: unknown) => ArchivePortError;
  setNotice: Dispatch<SetStateAction<{ tone: "info" | "warning" | "error"; message: string } | null>>;
  showToast: (message: string, icon?: IconName) => void;
  selected: Set<string>;
  password: string | null;
  meta: { encrypted: boolean; usesDefaultDestination: boolean };
  listFolders?: FolderPickerDialogProps["listFolders"];
  openWithPassword: () => void;
  extractOperation: RefObject<string | null>;
}) {
  const [choosing, setChoosing] = useState(false);
  const [target, setTarget] = useState<{ id: string | null; name: string } | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [job, setJob] = useState<ExtractJob | null>(null);
  const [watching, setWatching] = useState(true);
  const [pollingFailed, setPollingFailed] = useState(false);

  useEffect(() => {
    if (!job || job.state !== "extracting" || !watching) return;
    let active = true;
    const timer = window.setTimeout(() => {
      port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId }).then(
        (next: ExtractStatus) => {
          if (!active) return;
          setPollingFailed(false);
          setJob((prev) => prev && {
            ...prev,
            state: next.state,
            completedCount: next.completedCount,
            totalCount: next.totalCount,
            extractId: next.extractId ?? prev.extractId,
          });
        },
        (raw: unknown) => {
          if (!active) return;
          handleFailure(raw);
          setPollingFailed(true);
          setWatching(false);
        },
      );
    }, 600);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [job, watching, sessionId, port, handleFailure]);

  const startConfirm = () => {
    if (selected.size === 0) {
      setNotice({ tone: "info", message: labels.selectionEmpty });
      return;
    }
    if (meta.encrypted && password === null) {
      openWithPassword();
      return;
    }
    if (meta.usesDefaultDestination) {
      extractOperation.current = null;
      setTarget({ id: null, name: labels.defaultDestination });
      setConfirmOpen(true);
      return;
    }
    if (!listFolders) {
      setNotice({ tone: "warning", message: labels.targetUnavailable });
      return;
    }
    setChoosing(true);
  };

  const confirmExtract = async () => {
    if (!target || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      let operationId = extractOperation.current;
      if (!operationId) {
        operationId = await port.issueOperationId({
          expectedSessionId: sessionId,
          archiveFileId,
          targetFolderId: target.id,
          selectedPaths: [...selected],
        });
        extractOperation.current = operationId;
      }
      const started = await port.startExtract({
        expectedSessionId: sessionId,
        operationId,
        archiveFileId,
        targetFolderId: target.id,
        selectedPaths: [...selected],
        password,
      });
      setConfirmOpen(false);
      setWatching(true);
      setPollingFailed(false);
      setJob({
        operationId: started.operationId,
        state: started.state,
        completedCount: 0,
        totalCount: selected.size,
        targetFolderId: target.id,
        targetName: target.name,
        extractId: started.extractId,
      });
      if (started.state === "outcome_unknown") {
        setNotice({ tone: "warning", message: labels.unknownBody });
      }
    } catch (raw) {
      const failure = handleFailure(raw);
      if (failure.code === "outcome_unknown" || failure.retry === "reconcile") {
        if (extractOperation.current) {
          setConfirmOpen(false);
          setJob({
            operationId: extractOperation.current,
            state: "outcome_unknown",
            completedCount: 0,
            totalCount: selected.size,
            targetFolderId: target.id,
            targetName: target.name,
            extractId: null,
          });
        }
      }
      setNotice({ tone: "error", message: resolveMessage(failure.messageKey) });
    } finally {
      setBusy(false);
    }
  };

  const checkStatus = async () => {
    if (!job || busy) return;
    setBusy(true);
    setNotice(null);
    try {
      const next = await port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId });
      setPollingFailed(false);
      setJob((prev) => prev && {
        ...prev,
        state: next.state,
        completedCount: next.completedCount,
        totalCount: next.totalCount,
        extractId: next.extractId ?? prev.extractId,
      });
      if (next.state === "extracting") {
        setWatching(true);
      }
    } catch (raw) {
      setNotice({ tone: "error", message: resolveMessage(handleFailure(raw).messageKey) });
    } finally {
      setBusy(false);
    }
  };

  const stopWatching = () => {
    setWatching(false);
    showToast(labels.watchingStoppedNotice, "pause");
  };

  const extractSummary = useMemo(() => {
    if (!job) return null;
    if (job.state === "extracting") {
      return {
        icon: "clock" as const,
        title: labels.processingTitle,
        body: job.totalCount > 0 ? labels.progressText(job.completedCount, job.totalCount) : labels.processingHint,
      };
    }
    if (job.state === "completed") {
      return { icon: "check" as const, title: labels.completedTitle, body: labels.completedBody };
    }
    if (job.state === "failed_wrong_password") {
      return { icon: "alert" as const, title: labels.failedWrongPasswordTitle, body: labels.failedWrongPasswordBody };
    }
    if (job.state === "failed_corrupted") {
      return { icon: "alert" as const, title: labels.failedCorruptedTitle, body: labels.failedCorruptedBody };
    }
    return { icon: "alert" as const, title: labels.unknownTitle, body: labels.unknownBody };
  }, [job]);

  const jobTerminal = job !== null && job.state !== "extracting";

  return {
    choosing,
    setChoosing,
    target,
    setTarget,
    confirmOpen,
    setConfirmOpen,
    busy,
    job,
    setJob,
    watching,
    setWatching,
    pollingFailed,
    startConfirm,
    confirmExtract,
    checkStatus,
    stopWatching,
    extractSummary,
    jobTerminal,
  };
}
