import { ActionButton, Icon, IconButton, ProgressBar, type SelectionAction } from "../../../components";
import { formatCount } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import {
  canResumeFolderJob,
  folderJobProgressFraction,
  isFolderJobActive,
  isFolderJobCancelOnly,
  isFolderJobFailed,
  isFolderJobHardStopped,
  type UploadFolderJob,
  type UploadPace,
} from "../state/folderJobs";

const labels = zhCN.uploads;

/** LC-106 R1: every folder row except counting or cancelled can open its files page. */
export function canOpenFolderFiles(job: UploadFolderJob): boolean {
  if (job.state === "counting") return false;
  if (job.reason === "cancelled") return false;
  return (job.filesTotal === null || job.filesTotal > 0 || job.filesDone > 0 || job.filesFailed > 0);
}

/** LC-71: waits again after a part was sent; its row keeps the progress, also with failed files. */
function waitsAfterPart(job: UploadFolderJob): boolean {
  return job.state === "waiting" && job.filesDone > 0;
}

export function folderJobTaskRowState(job: UploadFolderJob): string {
  if (job.state === "running") return "running";
  if (waitsAfterPart(job)) return "queued";
  if (isFolderJobFailed(job)) return "failed";
  if (job.state === "done") return "completed";
  if (job.state === "counting" || job.state === "waiting") return "queued";
  return "paused";
}

export function folderJobMetaText(job: UploadFolderJob): string {
  const size = job.bytesTotal !== null
    ? formatBytes(job.bytesTotal)
    : job.bytesDone > 0
      ? formatBytes(job.bytesDone)
      : null;
  return size ? `${size} · ${job.targetLabel}` : job.targetLabel;
}

export function FolderJobStatus({ job, pace }: { job: UploadFolderJob; pace: UploadPace }) {
  if (job.state === "done" && job.filesFailed === 0) {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-folder-num">
          <Icon name="check" size={14} className="mp-task-check" />
          {labels.folderDoneFiles(formatCount(job.filesDone))}
        </span>
      </span>
    );
  }
  if (job.state !== "running" && !waitsAfterPart(job) && isFolderJobFailed(job)) {
    const text = job.filesFailed > 0
      ? labels.folderFailedFiles(formatCount(job.filesFailed))
      : labels.jobReason(job.reason);
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--error mp-folder-num">
          <Icon name="alert" size={14} />
          {text}
        </span>
      </span>
    );
  }
  if (job.state === "waiting" && job.filesDone === 0) {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--muted mp-folder-num">
          {labels.folderWaiting(job.filesTotal !== null ? formatCount(job.filesTotal) : null)}
        </span>
      </span>
    );
  }
  if (job.state === "counting") {
    return (
      <span className="mp-task-status">
        <span className="mp-task-status-text mp-task-status-text--muted mp-folder-num">
          {labels.folderCounting(job.filesTotal !== null ? formatCount(job.filesTotal) : null)}
        </span>
      </span>
    );
  }

  const ratioText = job.filesTotal !== null
    ? `${formatCount(job.filesDone)} / ${formatCount(job.filesTotal)}`
    : formatCount(job.filesDone);
  const fraction = folderJobProgressFraction(job);

  let leftText = ratioText;
  let rightText = job.speedBps > 0 ? `${formatBytes(job.speedBps)}/s` : "";
  let muted = false;

  if (job.state === "waiting") {
    leftText = labels.folderWaitingPart(ratioText);
    rightText = "";
    muted = true;
  } else if (job.state === "running" && pace.state === "closed" && pace.reason === "slowed") {
    leftText = labels.folderSlowedRow;
    rightText = ratioText;
    muted = true;
  } else if (job.state === "running" && pace.state === "closed" && pace.reason === "network") {
    leftText = labels.folderOfflineRow;
    rightText = ratioText;
    muted = true;
  } else if (job.state === "stopped") {
    leftText = job.reason === "cancelled" ? labels.jobReason("cancelled") : labels.folderStoppedRow;
    rightText = ratioText;
    muted = true;
  } else if (job.state === "paused") {
    leftText = labels.folderPausedRow;
    rightText = ratioText;
    muted = true;
  }

  return (
    <span className="mp-task-status">
      <span className={`mp-task-status-text mp-folder-num${muted ? " mp-task-status-text--muted" : ""}`}>
        {leftText}
        {rightText ? <span className="mp-task-speed">{rightText}</span> : null}
      </span>
      <ProgressBar value={fraction} label={job.name} />
    </span>
  );
}

export interface FolderJobHandlers {
  onOpenFolder?: (job: UploadFolderJob) => void;
  onViewFiles?: (job: UploadFolderJob) => void;
  onPause: (jobId: string) => void;
  onResume: (jobId: string) => void;
  onCancel: (jobId: string) => void;
  onRetryFailed: (jobId: string) => void;
  onRemove: (jobId: string) => void;
}

// reuse-ignore: the actions of one folder upload row, typed as SelectionAction for the shared menu
export function folderJobMenuActions(
  job: UploadFolderJob,
  options: { canRun: boolean; pace: UploadPace },
  handlers: FolderJobHandlers,
): SelectionAction[][] {
  const primary: SelectionAction[] = [];
  const danger: SelectionAction[] = [];
  if (handlers.onViewFiles && canOpenFolderFiles(job)) {
    primary.push({
      id: "view-files",
      icon: <Icon name="chevron-right" />,
      label: labels.viewFiles,
      onSelect: () => handlers.onViewFiles?.(job),
    });
  }
  if (job.state === "done" && job.filesFailed === 0) {
    if (handlers.onOpenFolder) {
      primary.push({
        id: "open-folder",
        icon: <Icon name="folder-open" />,
        label: labels.openFolder,
        onSelect: () => handlers.onOpenFolder?.(job),
      });
    }
    danger.push({
      id: "remove",
      icon: <Icon name="trash" />,
      label: labels.remove,
      tone: "danger",
      onSelect: () => handlers.onRemove(job.jobId),
    });
  } else if (isFolderJobCancelOnly(job)) {
    danger.push({
      id: "cancel",
      icon: <Icon name="x" />,
      label: labels.cancel,
      tone: "danger",
      onSelect: () => handlers.onCancel(job.jobId),
    });
  } else if (isFolderJobActive(job)) {
    if (!isFolderJobHardStopped(options.pace)) {
      primary.push({
        id: "pause",
        icon: <Icon name="pause" />,
        label: zhCN.transfers.pause,
        onSelect: () => handlers.onPause(job.jobId),
      });
    }
    danger.push({
      id: "cancel",
      icon: <Icon name="x" />,
      label: labels.cancel,
      tone: "danger",
      onSelect: () => handlers.onCancel(job.jobId),
    });
  } else if (canResumeFolderJob(job, options.pace)) {
    if (options.canRun) {
      primary.push({
        id: "resume",
        icon: <Icon name="play" />,
        label: zhCN.transfers.resume,
        onSelect: () => handlers.onResume(job.jobId),
      });
    }
    danger.push({
      id: "cancel",
      icon: <Icon name="x" />,
      label: labels.cancel,
      tone: "danger",
      onSelect: () => handlers.onCancel(job.jobId),
    });
  } else if (isFolderJobFailed(job)) {
    if (options.canRun && job.filesFailed > 0) {
      primary.push({
        id: "retry",
        icon: <Icon name="retry" />,
        label: zhCN.transfers.retry,
        onSelect: () => handlers.onRetryFailed(job.jobId),
      });
    }
    danger.push(job.state === "done"
      ? {
          id: "remove",
          icon: <Icon name="trash" />,
          label: labels.remove,
          tone: "danger",
          onSelect: () => handlers.onRemove(job.jobId),
        }
      : {
          id: "cancel",
          icon: <Icon name="x" />,
          label: labels.cancel,
          tone: "danger",
          onSelect: () => handlers.onCancel(job.jobId),
        });
  } else {
    danger.push({
      id: "cancel",
      icon: <Icon name="x" />,
      label: labels.cancel,
      tone: "danger",
      onSelect: () => handlers.onCancel(job.jobId),
    });
  }
  return [primary, danger].filter((group) => group.length > 0);
}

// reuse-ignore: inline buttons of one folder upload row composing shared ActionButton/IconButton
export function FolderJobButtons({
  job,
  pace,
  canRun,
  handlers,
}: {
  job: UploadFolderJob;
  pace: UploadPace;
  canRun: boolean;
  handlers: FolderJobHandlers;
}) {
  const viewFilesButton = handlers.onViewFiles && canOpenFolderFiles(job) ? (
    <IconButton
      size="sm"
      label={labels.viewFilesLabel(job.name)}
      onClick={() => handlers.onViewFiles?.(job)}
    >
      <Icon name="chevron-right" size={16} />
    </IconButton>
  ) : null;

  if (job.state === "done" && job.filesFailed === 0) {
    return (
      <>
        {handlers.onOpenFolder ? (
          <ActionButton
            intent="link"
            className="mp-task-btn mp-task-btn--primary"
            onClick={() => handlers.onOpenFolder?.(job)}
          >
            <Icon name="folder-open" size={14} />
            <span>{labels.openFolder}</span>
          </ActionButton>
        ) : null}
        <IconButton
          size="sm"
          tone="danger"
          label={`${labels.remove} ${job.name}`}
          onClick={() => handlers.onRemove(job.jobId)}
        >
          <Icon name="trash" size={16} />
        </IconButton>
        {viewFilesButton}
      </>
    );
  }

  if (isFolderJobCancelOnly(job)) {
    return (
      <>
        <IconButton
          size="sm"
          tone="danger"
          label={labels.cancelJob(job.name)}
          onClick={() => handlers.onCancel(job.jobId)}
        >
          <Icon name="x" size={16} />
        </IconButton>
        {viewFilesButton}
      </>
    );
  }

  if (isFolderJobActive(job)) {
    return (
      <>
        {!isFolderJobHardStopped(pace) ? (
          <IconButton
            size="sm"
            label={labels.pauseJob(job.name)}
            onClick={() => handlers.onPause(job.jobId)}
          >
            <Icon name="pause" size={16} />
          </IconButton>
        ) : null}
        <IconButton
          size="sm"
          tone="danger"
          label={labels.cancelJob(job.name)}
          onClick={() => handlers.onCancel(job.jobId)}
        >
          <Icon name="x" size={16} />
        </IconButton>
        {viewFilesButton}
      </>
    );
  }

  if (canResumeFolderJob(job, pace)) {
    return (
      <>
        {canRun ? (
          <IconButton
            size="sm"
            label={labels.resumeJob(job.name)}
            onClick={() => handlers.onResume(job.jobId)}
          >
            <Icon name="play" size={16} />
          </IconButton>
        ) : null}
        <IconButton
          size="sm"
          tone="danger"
          label={labels.cancelJob(job.name)}
          onClick={() => handlers.onCancel(job.jobId)}
        >
          <Icon name="x" size={16} />
        </IconButton>
        {viewFilesButton}
      </>
    );
  }

  if (isFolderJobFailed(job)) {
    return (
      <>
        {canRun && job.filesFailed > 0 ? (
          <ActionButton
            intent="link"
            className="mp-task-btn mp-task-btn--primary"
            onClick={() => handlers.onRetryFailed(job.jobId)}
          >
            <Icon name="retry" size={14} />
            <span>{zhCN.transfers.retry}</span>
          </ActionButton>
        ) : null}
        {job.state === "done" ? (
          <IconButton
            size="sm"
            tone="danger"
            label={`${labels.remove} ${job.name}`}
            onClick={() => handlers.onRemove(job.jobId)}
          >
            <Icon name="trash" size={16} />
          </IconButton>
        ) : (
          <IconButton
            size="sm"
            tone="danger"
            label={labels.cancelJob(job.name)}
            onClick={() => handlers.onCancel(job.jobId)}
          >
            <Icon name="x" size={16} />
          </IconButton>
        )}
        {viewFilesButton}
      </>
    );
  }

  return (
    <>
      <IconButton
        size="sm"
        tone="danger"
        label={labels.cancelJob(job.name)}
        onClick={() => handlers.onCancel(job.jobId)}
      >
        <Icon name="x" size={16} />
      </IconButton>
      {viewFilesButton}
    </>
  );
}
