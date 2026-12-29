import { useEffect, useMemo, useRef, useState } from "react";
import type { FolderPickerDialogProps, IconName } from "../../../components";
import { useStepAsideNotice } from "../../../components/feedback/useStepAsideNotice";
import { driveSpaceCode, type DriveSpaceCode } from "../../../domain/driveSpace";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type {
  ArchiveExtractState,
  ArchiveHookContext,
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
  resultFolderId: string | null;
  starting?: boolean;
}

function archiveBaseName(name: string): string {
  return name.replace(/\.(?:tar\.(?:gz|bz2|xz)|zip|rar|7z|tar|tgz|gz|bz2|xz)$/i, "") || name;
}

export function useExtractJob({
  port,
  sessionId,
  archiveFileId,
  archiveName,
  handleFailure,
  setNotice,
  showToast,
  selected,
  password,
  meta,
  folder,
  listFolders,
  openWithPassword,
  extractOperation,
}: ArchiveHookContext & {
  showToast: (message: string, icon?: IconName) => void;
  selected: Set<string>;
  password: string | null;
  meta: { encrypted: boolean; usesDefaultDestination: boolean };
  folder?: { id: string; name: string };
  listFolders?: FolderPickerDialogProps["listFolders"];
  openWithPassword: () => void;
}) {
  const [choosing, setChoosing] = useState(false);
  const [target, setTarget] = useState<{ id: string | null; name: string } | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [job, setJob] = useState<ExtractJob | null>(null);
  const [watching, setWatching] = useState(true);
  const [pollingFailed, setPollingFailed] = useState(false);
  /** SPC-B02/B04: the quota refusal that ended this extraction. */
  const [spaceRefusal, setSpaceRefusal] = useState<DriveSpaceCode | null>(null);

  const mountedRef = useRef(true);
  const startingRef = useRef(false);
  const notices = useStepAsideNotice({ sessionId });
  const noticesRef = useRef(notices);
  noticesRef.current = notices;

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    if (!job || job.state !== "extracting" || job.starting || !job.operationId || !watching) return;
    let active = true;
    const timer = window.setTimeout(() => {
      port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId }).then(
        (next: ExtractStatus) => {
          if (!active) return;
          setPollingFailed(false);
          setSpaceRefusal(driveSpaceCode(next.errorCode));
          setJob((prev) => prev && {
            ...prev,
            state: next.state,
            completedCount: next.completedCount,
            totalCount: next.totalCount,
            extractId: next.extractId ?? prev.extractId,
            resultFolderId: next.resultFolderId ?? prev.resultFolderId,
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
    setSpaceRefusal(null);
    if (selected.size === 0) {
      setNotice({ tone: "info", message: labels.selectionEmpty });
      return;
    }
    if (meta.encrypted && password === null) {
      openWithPassword();
      return;
    }
    // LC-58: only a place that nobody knows is asked for before the panel opens.
    const place = target ?? (meta.usesDefaultDestination ? { id: null, name: labels.defaultDestination } : folder);
    if (place) {
      extractOperation.current = null;
      setTarget(place);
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
    if (!target || startingRef.current) return;
    startingRef.current = true;
    const submittedSession = sessionId;
    const submittedTarget = target;
    const submittedPaths = [...selected];
    const submittedPassword = password;
    let operationId = extractOperation.current;

    // Close the confirm panel and show the job card immediately (LC-125 R5).
    setConfirmOpen(false);
    setNotice(null);
    setSpaceRefusal(null);
    setWatching(true);
    setPollingFailed(false);
    setJob({
      operationId: operationId ?? "",
      state: "extracting",
      completedCount: 0,
      totalCount: submittedPaths.length,
      targetFolderId: submittedTarget.id,
      targetName: submittedTarget.name,
      extractId: null,
      resultFolderId: null,
      starting: true,
    });

    try {
      if (!operationId) {
        operationId = await port.issueOperationId({
          expectedSessionId: submittedSession,
          archiveFileId,
          targetFolderId: submittedTarget.id,
          selectedPaths: submittedPaths,
        });
        if (!noticesRef.current.isCurrentSession(submittedSession)) return;
        extractOperation.current = operationId;
        const issuedId = operationId;
        if (mountedRef.current) {
          setJob((prev) => prev ? { ...prev, operationId: issuedId } : prev);
        }
      }
      const started = await port.startExtract({
        expectedSessionId: submittedSession,
        operationId,
        archiveFileId,
        targetFolderId: submittedTarget.id,
        selectedPaths: submittedPaths,
        password: submittedPassword,
      });
      if (!noticesRef.current.isCurrentSession(submittedSession)) return;
      if (!mountedRef.current) {
        if (started.state === "outcome_unknown") {
          noticesRef.current.attention({
            replaceKey: `extract:${archiveFileId}`,
            message: labels.extractUnknownNotice(archiveName, resolveMessage("archive.outcome_unknown")),
            kind: "partial",
            tone: "warning",
          });
        }
        return;
      }
      setWatching(true);
      setPollingFailed(false);
      setJob({
        operationId: started.operationId,
        state: started.state,
        completedCount: 0,
        totalCount: submittedPaths.length,
        targetFolderId: submittedTarget.id,
        targetName: submittedTarget.name,
        extractId: started.extractId,
        resultFolderId: null,
        starting: false,
      });
      if (started.state === "outcome_unknown") {
        setNotice({ tone: "warning", message: labels.unknownBody });
      }
    } catch (raw) {
      if (!noticesRef.current.isCurrentSession(submittedSession)) return;
      const failure = handleFailure(raw);
      const reason = resolveMessage(failure.messageKey);
      if (failure.code === "outcome_unknown" || failure.retry === "reconcile") {
        if (mountedRef.current) {
          if (operationId) {
            setJob({
              operationId,
              state: "outcome_unknown",
              completedCount: 0,
              totalCount: submittedPaths.length,
              targetFolderId: submittedTarget.id,
              targetName: submittedTarget.name,
              extractId: null,
              resultFolderId: null,
              starting: false,
            });
          } else {
            setJob(null);
            setTarget(submittedTarget);
            setConfirmOpen(true);
          }
          setNotice({ tone: "error", message: reason });
        } else {
          // FT-8: unknown outcome after leaving the page gets a lasting notice without 查看.
          noticesRef.current.attention({
            replaceKey: `extract:${archiveFileId}`,
            message: labels.extractUnknownNotice(archiveName, reason),
            kind: "partial",
            tone: "warning",
          });
        }
        return;
      }
      const space = driveSpaceCode(failure);
      const detail = space ? zhCN.driveSpace.undone.extract : reason;
      if (!mountedRef.current) {
        noticesRef.current.attention({
          replaceKey: `extract:${archiveFileId}`,
          message: labels.extractFailedNotice(archiveName, detail),
          kind: "error",
          tone: "error",
        });
        return;
      }
      setJob(null);
      setTarget(submittedTarget);
      setConfirmOpen(true);
      setSpaceRefusal(space);
      if (!space) setNotice({ tone: "error", message: detail });
    } finally {
      startingRef.current = false;
    }
  };

  const checkStatus = async () => {
    if (!job || busy || job.state === "failed" || job.starting || !job.operationId) return;
    setBusy(true);
    setNotice(null);
    try {
      const next = await port.getStatus({ expectedSessionId: sessionId, operationId: job.operationId });
      setPollingFailed(false);
      setSpaceRefusal(driveSpaceCode(next.errorCode));
      setJob((prev) => prev && {
        ...prev,
        state: next.state,
        completedCount: next.completedCount,
        totalCount: next.totalCount,
        extractId: next.extractId ?? prev.extractId,
        resultFolderId: next.resultFolderId ?? prev.resultFolderId,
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
    if (job.starting) {
      return {
        icon: "clock" as const,
        title: labels.startingTitle,
        body: labels.processingHint,
      };
    }
    switch (job.state) {
      case "extracting":
        return {
          icon: "clock" as const,
          title: labels.processingTitle,
          body: job.totalCount > 0 ? labels.progressText(job.completedCount, job.totalCount) : labels.processingHint,
        };
      case "completed":
        return {
          icon: "check" as const,
          title: labels.completedTitle,
          body: labels.completedTargetBody(job.targetFolderId === null ? archiveBaseName(archiveName) : job.targetName),
        };
      case "failed":
        return { icon: "alert" as const, title: labels.failedTitle, body: labels.failedBody };
      case "failed_wrong_password":
        return { icon: "alert" as const, title: labels.failedWrongPasswordTitle, body: labels.failedWrongPasswordBody };
      case "failed_corrupted":
        return { icon: "alert" as const, title: labels.failedCorruptedTitle, body: labels.failedCorruptedBody };
      case "outcome_unknown":
        return { icon: "alert" as const, title: labels.unknownTitle, body: labels.unknownBody };
      default: {
        const exhaustive: never = job.state;
        return exhaustive;
      }
    }
  }, [job, archiveName]);

  const jobTerminal = job !== null && job.state !== "extracting";
  const jobReconcilable = job !== null && !job.starting && (job.state === "outcome_unknown" || (job.state === "extracting" && !watching));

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
    spaceRefusal,
    setSpaceRefusal,
    startConfirm,
    confirmExtract,
    checkStatus,
    stopWatching,
    extractSummary,
    jobTerminal,
    jobReconcilable,
  };
}
