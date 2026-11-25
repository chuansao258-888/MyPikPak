import { zhCN } from "../../../locales/zh-CN";
import type { HistoryEntry, HistoryGroup, HistoryGroupKey } from "./types";

const MS_PER_DAY = 86_400_000;

export function getHistoryGroupKey(updatedAt: string, nowDate: Date): HistoryGroupKey {
  const parsed = new Date(updatedAt);
  if (Number.isNaN(parsed.getTime())) {
    return "earlier";
  }

  const todayStart = new Date(
    nowDate.getFullYear(),
    nowDate.getMonth(),
    nowDate.getDate(),
  ).getTime();
  const entryDayStart = new Date(
    parsed.getFullYear(),
    parsed.getMonth(),
    parsed.getDate(),
  ).getTime();

  const diffDays = Math.round((todayStart - entryDayStart) / MS_PER_DAY);
  if (diffDays <= 0) return "today";
  if (diffDays === 1) return "yesterday";
  if (diffDays < 7) return "last7Days";
  return "earlier";
}

const GROUP_ORDER: { key: HistoryGroupKey; label: string }[] = [
  { key: "today", label: zhCN.history.groupToday },
  { key: "yesterday", label: zhCN.history.groupYesterday },
  { key: "last7Days", label: zhCN.history.groupLast7Days },
  { key: "earlier", label: zhCN.history.groupEarlier },
];

export function groupHistoryEntries(
  entries: readonly HistoryEntry[],
  nowDate: Date,
): HistoryGroup[] {
  const buckets: Record<HistoryGroupKey, HistoryEntry[]> = {
    today: [],
    yesterday: [],
    last7Days: [],
    earlier: [],
  };

  for (const entry of entries) {
    const key = getHistoryGroupKey(entry.updatedAt, nowDate);
    buckets[key].push(entry);
  }

  return GROUP_ORDER.filter((group) => buckets[group.key].length > 0).map((group) => ({
    key: group.key,
    label: group.label,
    entries: buckets[group.key],
  }));
}

export function formatDurationMs(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  if (hours > 0) {
    return `${hours}:${pad(minutes)}:${pad(seconds)}`;
  }
  return `${minutes}:${pad(seconds)}`;
}
