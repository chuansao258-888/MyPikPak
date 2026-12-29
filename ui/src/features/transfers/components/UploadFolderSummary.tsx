import { Button, Icon, TaskSummaryCard } from "../../../components";
import { formatCount } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import type { UploadFolderJob, UploadFolderTotal, UploadPace } from "../state/folderJobs";
import { buildUploadPaceNote, formatUploadEta, usePaceCountdown } from "./uploadPaceNote";

const labels = zhCN.uploads;
const systemNow = () => new Date();

export interface UploadFolderSummaryProps {
  jobs: readonly UploadFolderJob[];
  total: UploadFolderTotal;
  pace: UploadPace;
  canRun: boolean;
  canPauseAll: boolean;
  canResumeAll: boolean;
  singleFiles: number;
  now?: () => Date;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onClearCompleted: () => void;
}

/**
 * LUP-B31 / LUP-B32: one aggregate summary card above folder jobs on 传输 › 本地上传.
 * Shows folders/files done of all, speed, time left (from last 5 min; hidden before 1 min),
 * batch pause/resume/clear, and at most one closed-gate line with a live countdown.
 */
// reuse-ignore: aggregate folder-upload summary and closed-gate card (LUP-B31/B32), not a selection bar
export function UploadFolderSummary({
  jobs,
  total,
  pace,
  canRun,
  canPauseAll,
  canResumeAll,
  singleFiles,
  now = systemNow,
  onPauseAll,
  onResumeAll,
  onClearCompleted,
}: UploadFolderSummaryProps) {
  const nowMs = usePaceCountdown(pace, now);

  const allDone = jobs.length > 0 && jobs.every((job) => job.state === "done");
  const cleanDoneCount = jobs.filter((job) => job.state === "done" && job.filesFailed === 0).length;
  const singleFilesSuffix = singleFiles > 0 ? ` · ${labels.singleFiles(formatCount(singleFiles))}` : "";

  if (allDone) {
    const doneTitle = `${labels.folderSummaryDoneTitle(
      formatCount(total.foldersTotal),
      formatCount(total.filesDone),
      total.filesFailed > 0 ? formatCount(total.filesFailed) : null,
    )}${singleFilesSuffix}`;
    return (
      <TaskSummaryCard ariaLabel={labels.folderSummaryAria} title={doneTitle}
        icon={<Icon name="check" size={16} className="mp-task-check" />}
        actions={(
          <Button variant="secondary" size="sm" disabled={cleanDoneCount === 0} onClick={onClearCompleted}>
            {labels.clearCompleted}
          </Button>
        )} />
    );
  }

  const currentFolder = Math.min(total.foldersTotal, total.foldersDone + 1);
  const progressTitle = `${labels.folderSummaryProgressTitle(
    formatCount(currentFolder),
    formatCount(total.foldersTotal),
    formatCount(total.filesDone),
    total.filesTotal !== null ? formatCount(total.filesTotal) : null,
  )}${singleFilesSuffix}`;
  const progressFraction = total.filesTotal !== null && total.filesTotal > 0
    ? Math.min(1, total.filesDone / total.filesTotal)
    : total.bytesTotal !== null && total.bytesTotal > 0
      ? Math.min(1, total.bytesDone / total.bytesTotal)
      : null;

  const eta = pace.state === "open" ? formatUploadEta(total.secondsLeft) : null;
  const speedText = pace.state === "open" && total.speedBps > 0 ? `${formatBytes(total.speedBps)}/s` : null;
  const metaText = [speedText, eta].filter(Boolean).join(" · ");

  const hasOpenFolder = jobs.some((job) => job.state !== "done");
  const note = buildUploadPaceNote({
    pace,
    filesDone: total.filesDone,
    canRun,
    nowMs,
    onResume: onResumeAll,
  });

  if (jobs.length === 0 && !note) return null;

  const batchAction = hasOpenFolder ? (
    <>
      <Button variant="secondary" size="sm" disabled={!canPauseAll} onClick={onPauseAll}>
        <Icon name="pause" size={14} />
        <span>{zhCN.transfers.pauseAll}</span>
      </Button>
      <Button variant="secondary" size="sm" disabled={!canResumeAll} onClick={onResumeAll}>
        <Icon name="play" size={14} />
        <span>{zhCN.transfers.resumeAll}</span>
      </Button>
    </>
  ) : null;

  return (
    <TaskSummaryCard ariaLabel={labels.folderSummaryAria}
      title={jobs.length > 0 ? progressTitle : undefined}
      meta={metaText}
      progress={{ value: progressFraction, label: labels.folderSummaryProgress }}
      actions={batchAction}
      note={note} />
  );
}
