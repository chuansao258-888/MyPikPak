import { zhCN } from "../../../locales/zh-CN";

const twoDigits = (value: number) => String(value).padStart(2, "0");

export function formatBytes(bytes: number | null): string {
  if (bytes === null) return zhCN.unknownMeta;
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(1)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

export function formatCompletedAt(iso: string | null, now: Date): string {
  if (iso === null) return zhCN.unknownMeta;
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) return zhCN.unknownMeta;
  const date = `${String(parsed.getFullYear()).padStart(4, "0")}/${twoDigits(parsed.getMonth() + 1)}/${twoDigits(parsed.getDate())}`;
  const time = `${twoDigits(parsed.getHours())}:${twoDigits(parsed.getMinutes())}`;
  const today = `${String(now.getFullYear()).padStart(4, "0")}/${twoDigits(now.getMonth() + 1)}/${twoDigits(now.getDate())}`;
  return date === today ? time : `${date} ${time}`;
}