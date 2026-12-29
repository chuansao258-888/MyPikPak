import { useEffect, useState, type ReactNode } from "react";
import { Button, type IconName } from "../../../components";
import { formatCount, formatMediaDuration } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { UploadPace } from "../state/folderJobs";

const labels = zhCN.uploads;

// reuse-ignore: localized Chinese upload ETA copy (约剩 X 小时 Y 分), distinct from MM:SS media clock
export function formatUploadEta(secondsLeft: number | null): string | null {
  if (secondsLeft === null || secondsLeft <= 0) return null;
  if (secondsLeft < 60) return labels.etaSeconds(secondsLeft);
  if (secondsLeft < 3600) return labels.etaMinutes(Math.round(secondsLeft / 60));
  const rawHours = Math.floor(secondsLeft / 3600);
  const rawMinutes = Math.round((secondsLeft % 3600) / 60);
  const hours = rawMinutes === 60 ? rawHours + 1 : rawHours;
  const minutes = rawMinutes === 60 ? 0 : rawMinutes;
  return labels.etaHoursMinutes(hours, minutes);
}

/** Ticks once per second while a closed upload gate shows a countdown. */
export function usePaceCountdown(pace: UploadPace, now: () => Date): number {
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

  return nowMs;
}

export interface UploadPaceNote {
  tone: "quiet" | "warn";
  icon: IconName;
  text: string;
  action?: ReactNode;
}

/** Shared closed-gate note for both the aggregate folder summary and a single folder's files page. */
export function buildUploadPaceNote({
  pace,
  filesDone,
  canRun,
  nowMs,
  onResume,
}: {
  pace: UploadPace;
  filesDone: number;
  canRun: boolean;
  nowMs: number;
  onResume: () => void;
}): UploadPaceNote | undefined {
  if (pace.state !== "closed" || pace.reason === null) return undefined;
  const remainingSeconds = pace.resumesAtMs !== null
    ? Math.ceil((pace.resumesAtMs - nowMs) / 1000)
    : null;
  // F11: at <= 0 s show 「即将继续」 instead of sitting at 0:00.
  const countdown = remainingSeconds !== null && remainingSeconds > 0
    ? formatMediaDuration(remainingSeconds * 1000, { hours: false })
    : null;

  const resumeAction = canRun
    ? <Button variant="primary" size="sm" onClick={onResume}>{zhCN.transfers.resume}</Button>
    : null;

  switch (pace.reason) {
    case "slowed":
      return {
        tone: "quiet",
        icon: "clock",
        text: countdown
          ? labels.gateSlowed(countdown)
          : remainingSeconds !== null
            ? labels.gateSlowedResuming
            : labels.gateSlowedNoTimer,
        action: null,
      };
    case "network":
      return {
        tone: "warn",
        icon: "alert",
        text: labels.gateNetwork,
        action: null,
      };
    case "space":
      return {
        tone: "warn",
        icon: "alert",
        text: labels.gateSpace(formatCount(filesDone)),
        action: resumeAction,
      };
    case "traffic":
      return {
        tone: "warn",
        icon: "alert",
        text: labels.gateTraffic(formatCount(filesDone)),
        action: resumeAction,
      };
    case "daily":
      return {
        tone: "warn",
        icon: "alert",
        text: countdown
          ? labels.gateDaily(countdown)
          : remainingSeconds !== null
            ? labels.gateDailyResuming
            : labels.gateDailyNoTimer,
        action: resumeAction,
      };
  }
}
