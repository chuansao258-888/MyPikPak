import { useEffect, useState } from "react";
import { Button, Icon, TaskSummaryCard } from "../../../components";
import { formatCount, formatMediaDuration } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import { formatBytes } from "../state/format";
import {
  canStillSendFolderJobs,
  isFolderJobCancelOnly,
  isFolderJobHardStopped,
  type UploadFolderJob,
  type UploadFolderTotal,
  type UploadPace,
} from "../state/folderJobs";

const labels = zhCN.uploads;
const systemNow = () => new Date();

// reuse-ignore: localized Chinese upload ETA copy (约剩 X 小时 Y 分), distinct from MM:SS media clock
function formatEta(secondsLeft: number | null): string | null {
  if (secondsLeft === null || secondsLeft <= 0) return null;
  if (secondsLeft < 60) return labels.etaSeconds(secondsLeft);
  if (secondsLeft < 3600) return labels.etaMinutes(Math.round(secondsLeft / 60));
  const rawHours = Math.floor(secondsLeft / 3600);
  const rawMinutes = Math.round((secondsLeft % 3600) / 60);
  const hours = rawMinutes === 60 ? rawHours + 1 : rawHours;
  const minutes = rawMinutes === 60 ? 0 : rawMinutes;
  return labels.etaHoursMinutes(hours, minutes);
}

export interface UploadFolderSummaryProps {
  jobs: readonly UploadFolderJob[];
  total: UploadFolderTotal;
  pace: UploadPace;
  canRun: boolean;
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
  singleFiles,
  now = systemNow,
  onPauseAll,
  onResumeAll,
  onClearCompleted,
}: UploadFolderSummaryProps) {
  const [nowMs, setNowMs] = useState(() => now().getTime());
  const needsCountdown = pace.state === "closed" && pace.resumesAtMs !== null;

  useEffect(() => {
    if (!needsCountdown) return;
    setNowMs(now().getTime());
    const timer = window.setInterval(() => {
      setNowMs(now().getTime());
    }, 1000);
    return () => window.clearInterval(timer);
  }, [needsCountdown, pace.resumesAtMs, now]);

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

  const eta = pace.state === "open" ? formatEta(total.secondsLeft) : null;
  const speedText = pace.state === "open" && total.speedBps > 0 ? `${formatBytes(total.speedBps)}/s` : null;
  const metaText = [speedText, eta].filter(Boolean).join(" · ");

  // Decided rule: 「全部暂停」 stays visible in every state in which something could still be sent.
  const showPauseAll = canStillSendFolderJobs(jobs, pace);
  const showResumeAll = !showPauseAll && canRun && !isFolderJobHardStopped(pace)
    && jobs.some((job) => job.state === "paused" || (job.state === "stopped" && !isFolderJobCancelOnly(job)));

  // F11: at <= 0 s show 「即将继续」 instead of sitting at 0:00.
  const remainingSeconds = pace.resumesAtMs !== null
    ? Math.ceil((pace.resumesAtMs - nowMs) / 1000)
    : null;
  const countdown = remainingSeconds !== null && remainingSeconds > 0
    ? formatMediaDuration(remainingSeconds * 1000, { hours: false })
    : null;

  const gate = (() => {
    if (pace.state !== "closed" || pace.reason === null) return null;
    switch (pace.reason) {
      case "slowed":
        return {
          tone: "quiet" as const,
          icon: "clock" as const,
          text: countdown
            ? labels.gateSlowed(countdown)
            : remainingSeconds !== null
              ? labels.gateSlowedResuming
              : labels.gateSlowedNoTimer,
          canResume: false,
        };
      case "network":
        return {
          tone: "warn" as const,
          icon: "alert" as const,
          text: labels.gateNetwork,
          canResume: false,
        };
      case "space":
        return {
          tone: "warn" as const,
          icon: "alert" as const,
          text: labels.gateSpace(formatCount(total.filesDone)),
          canResume: canRun,
        };
      case "traffic":
        return {
          tone: "warn" as const,
          icon: "alert" as const,
          text: labels.gateTraffic(formatCount(total.filesDone)),
          canResume: canRun,
        };
      case "daily":
        return {
          tone: "warn" as const,
          icon: "alert" as const,
          text: countdown
            ? labels.gateDaily(countdown)
            : remainingSeconds !== null
              ? labels.gateDailyResuming
              : labels.gateDailyNoTimer,
          canResume: canRun,
        };
    }
  })();

  if (jobs.length === 0 && !gate) return null;

  const batchAction = showPauseAll ? (
    <Button variant="secondary" size="sm" onClick={onPauseAll}>
      <Icon name="pause" size={14} />
      <span>{zhCN.transfers.pauseAll}</span>
    </Button>
  ) : showResumeAll ? (
    <Button variant="secondary" size="sm" onClick={onResumeAll}>
      <Icon name="play" size={14} />
      <span>{zhCN.transfers.resumeAll}</span>
    </Button>
  ) : null;

  return (
    <TaskSummaryCard ariaLabel={labels.folderSummaryAria}
      title={jobs.length > 0 ? progressTitle : undefined}
      meta={metaText}
      progress={{ value: progressFraction, label: labels.folderSummaryProgress }}
      actions={batchAction}
      note={gate ? {
        tone: gate.tone,
        icon: gate.icon,
        text: gate.text,
        action: gate.canResume ? <Button variant="primary" size="sm" onClick={onResumeAll}>{zhCN.transfers.resume}</Button> : null,
      } : undefined} />
  );
}
