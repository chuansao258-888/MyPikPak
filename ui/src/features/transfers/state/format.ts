import { zhCN } from "../../../locales/zh-CN";
import { formatByteSize } from "../../../domain/format";

const twoDigits = (value: number) => String(value).padStart(2, "0");

export function formatBytes(bytes: number | null): string {
  return formatByteSize(bytes, "file", zhCN.unknownMeta);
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
