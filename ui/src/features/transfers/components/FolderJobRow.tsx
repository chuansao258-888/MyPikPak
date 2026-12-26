import { useLayoutEffect, useRef } from "react";
import { ActionButton, Button, Icon, IconButton, InlineNotice, ProgressBar, type IconName, type SelectionAction } from "../../../components";
import { formatCount } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import {
  canResumeFolderJob,
  isFolderJobActive,
  isFolderJobCancelOnly,
  isFolderJobFailed,
  isFolderJobHardStopped,
  isFolderJobRetryBlocked,
  type UploadFolderFailure,
  type UploadFolderJob,
  type UploadPace,
} from "../state/folderJobs";

const labels = zhCN.uploads;

const FAILURE_ICON_EXTS: ReadonlyArray<readonly [string, IconName]> = [
  [".jpg", "image"], [".jpeg", "image"], [".png", "image"], [".gif", "image"], [".webp", "image"], [".heic", "image"],
  [".mp4", "video"], [".mkv", "video"], [".mov", "video"], [".avi", "video"], [".webm", "video"],
  [".mp3", "audio"], [".m4a", "audio"], [".flac", "audio"], [".wav", "audio"],
  [".zip", "archive"], [".rar", "archive"], [".7z", "archive"], [".tar", "archive"],
];

function fileIconForPath(relativePath: string): IconName {
  const lower = relativePath.toLowerCase();
  return FAILURE_ICON_EXTS.find(([suffix]) => lower.endsWith(suffix))?.[1] ?? "doc";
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
  const fraction = job.filesTotal !== null && job.filesTotal > 0
    ? Math.min(1, job.filesDone / job.filesTotal)
    : job.bytesTotal !== null && job.bytesTotal > 0
      ? Math.min(1, job.bytesDone / job.bytesTotal)
      : null;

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
  onPause: (jobId: string) => void;
  onResume: (jobId: string) => void;
  onCancel: (jobId: string) => void;
  onRetryFailed: (jobId: string) => void;
  onRemove: (jobId: string) => void;
  onToggleFailures: (jobId: string) => void;
}

// reuse-ignore: the actions of one folder upload row, typed as SelectionAction for the shared menu
export function folderJobMenuActions(
  job: UploadFolderJob,
  options: { canRun: boolean; pace: UploadPace; failuresOpen: boolean },
  handlers: FolderJobHandlers,
): SelectionAction[][] {
  const primary: SelectionAction[] = [];
  const danger: SelectionAction[] = [];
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
    if (job.filesFailed > 0) {
      primary.push({
        id: "toggle-failures",
        icon: <Icon name={options.failuresOpen ? "chevron-up" : "chevron-down"} />,
        label: options.failuresOpen ? labels.collapseFailures(job.name) : labels.expandFailures(job.name),
        onSelect: () => handlers.onToggleFailures(job.jobId),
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
    if (job.filesFailed > 0) {
      primary.push({
        id: "toggle-failures",
        icon: <Icon name={options.failuresOpen ? "chevron-up" : "chevron-down"} />,
        label: options.failuresOpen ? labels.collapseFailures(job.name) : labels.expandFailures(job.name),
        onSelect: () => handlers.onToggleFailures(job.jobId),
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
  failuresOpen,
  onMore,
  handlers,
}: {
  job: UploadFolderJob;
  pace: UploadPace;
  canRun: boolean;
  failuresOpen: boolean;
  onMore: (anchor: HTMLElement) => void;
  handlers: FolderJobHandlers;
}) {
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
          label={`${zhCN.files.more} ${job.name}`}
          onClick={(event) => onMore(event.currentTarget)}
        >
          <Icon name="ellipsis" size={16} />
        </IconButton>
      </>
    );
  }

  if (isFolderJobCancelOnly(job)) {
    return (
      <IconButton
        size="sm"
        tone="danger"
        label={labels.cancelJob(job.name)}
        onClick={() => handlers.onCancel(job.jobId)}
      >
        <Icon name="x" size={16} />
      </IconButton>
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
        {job.filesFailed > 0 ? (
          <IconButton
            size="sm"
            label={failuresOpen ? labels.collapseFailures(job.name) : labels.expandFailures(job.name)}
            aria-expanded={failuresOpen}
            onClick={() => handlers.onToggleFailures(job.jobId)}
          >
            <Icon name={failuresOpen ? "chevron-up" : "chevron-down"} size={16} />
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
      </>
    );
  }

  if (isFolderJobFailed(job)) {
    return (
      <>
        {/* Decided rule: while the failure list is open, 「重试这 N 个」 inside it replaces 「重试」 on the row. */}
        {!failuresOpen && canRun && job.filesFailed > 0 ? (
          <ActionButton
            intent="link"
            className="mp-task-btn mp-task-btn--primary"
            onClick={() => handlers.onRetryFailed(job.jobId)}
          >
            <Icon name="retry" size={14} />
            <span>{zhCN.transfers.retry}</span>
          </ActionButton>
        ) : null}
        {job.filesFailed > 0 ? (
          <IconButton
            size="sm"
            label={failuresOpen ? labels.collapseFailures(job.name) : labels.expandFailures(job.name)}
            aria-expanded={failuresOpen}
            onClick={() => handlers.onToggleFailures(job.jobId)}
          >
            <Icon name={failuresOpen ? "chevron-up" : "chevron-down"} size={16} />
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
      </>
    );
  }

  return (
    <IconButton
      size="sm"
      tone="danger"
      label={labels.cancelJob(job.name)}
      onClick={() => handlers.onCancel(job.jobId)}
    >
      <Icon name="x" size={16} />
    </IconButton>
  );
}

export interface FolderFailuresPanelProps {
  job: UploadFolderJob;
  items: readonly UploadFolderFailure[];
  nextCursor: string | null;
  loading: boolean;
  error: string | null;
  canRun: boolean;
  onRetryFailed: (jobId: string) => void;
  onLoadMore: (jobId: string) => void;
  onRetryLoad: (jobId: string) => void;
  onHeightChange?: (height: number) => void;
}

/**
 * LUP-B30: expanded failure list directly under its folder job row.
 * Title does not repeat the folder name (「N 个文件没有上传」); its button
 * 「重试这 N 个」 replaces the row's 「重试」 while open.
 */
// reuse-ignore: inline per-folder failure list panel below a folder TaskRow (LUP-B30), not a page footer
export function FolderFailuresPanel({
  job,
  items,
  nextCursor,
  loading,
  error,
  canRun,
  onRetryFailed,
  onLoadMore,
  onRetryLoad,
  onHeightChange,
}: FolderFailuresPanelProps) {
  const panelRef = useRef<HTMLDivElement>(null);
  const onHeightChangeRef = useRef(onHeightChange);
  onHeightChangeRef.current = onHeightChange;

  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el || !onHeightChangeRef.current) return;
    const report = () => {
      const measured = Math.round(el.getBoundingClientRect().height || el.offsetHeight || 0);
      onHeightChangeRef.current?.(measured);
    };
    report();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(report);
    observer.observe(el);
    return () => observer.disconnect();
  }, [job.jobId, items.length, loading, error, nextCursor]);

  const countText = formatCount(job.filesFailed);
  const canRetryFailed = canRun && !isFolderJobRetryBlocked(job);
  return (
    <div ref={panelRef} className="mp-folder-failures" role="region" aria-label={labels.failuresRegionAria(job.name)}>
      <div className="mp-folder-failures-head">
        <span className="mp-folder-failures-count">{labels.failuresHeading(countText)}</span>
        {canRetryFailed ? (
          <Button variant="secondary" size="sm" onClick={() => onRetryFailed(job.jobId)}>
            <Icon name="retry" size={14} />
            <span>{labels.retryTheseFailures(countText)}</span>
          </Button>
        ) : null}
      </div>
      {loading && items.length === 0 ? (
        <p className="mp-folder-failures-status">{labels.failuresLoading}</p>
      ) : (
        <>
          {items.length > 0 ? (
            <ul className="mp-folder-failures-list">
              {items.map((item) => (
                <li key={item.taskId} className="mp-folder-failure-item">
                  <span className="mp-folder-failure-icon" aria-hidden="true">
                    <Icon name={fileIconForPath(item.relativePath)} size={14} />
                  </span>
                  <span className="mp-folder-failure-name mp-text-truncate" title={item.relativePath}>
                    {item.relativePath}
                  </span>
                  <span className="mp-folder-failure-reason">
                    {labels.failureReason(item.reason)}
                  </span>
                </li>
              ))}
            </ul>
          ) : null}
          {error ? (
            <InlineNotice
              tone="error"
              size="sm"
              message={error}
              action={
                <Button variant="secondary" size="sm" onClick={() => onRetryLoad(job.jobId)}>
                  {zhCN.transfers.retry}
                </Button>
              }
            />
          ) : nextCursor !== null ? (
            <div className="mp-folder-failures-more">
              <Button variant="secondary" size="sm" disabled={loading} onClick={() => onLoadMore(job.jobId)}>
                {labels.failuresLoadMore}
              </Button>
            </div>
          ) : null}
        </>
      )}
    </div>
  );
}
