/** Shared byte-size formatting; unknownLabel avoids coupling domain to locales. */
export function formatByteSize(
  sizeBytes: number | null,
  kind: "folder" | "file",
  unknownLabel: string,
  options?: { compact?: boolean },
): string {
  if (kind === "folder") {
    return "—";
  }
  if (sizeBytes === null) {
    return unknownLabel;
  }
  if (sizeBytes < 1024) {
    return `${sizeBytes} B`;
  }
  if (options?.compact) {
    const units = ["KB", "MB", "GB", "TB"];
    let value = sizeBytes / 1024;
    let index = 0;
    while (value >= 1024 && index < units.length - 1) {
      value /= 1024;
      index += 1;
    }
    return `${value.toFixed(value >= 100 ? 0 : 1)} ${units[index]}`;
  }
  const kb = sizeBytes / 1024;
  if (kb < 1024) {
    return `${kb.toFixed(1)} KB`;
  }
  const mb = kb / 1024;
  if (mb < 1024) {
    return `${mb.toFixed(1)} MB`;
  }
  const gb = mb / 1024;
  return `${gb.toFixed(2)} GB`;
}

export const LOADING_COPY = "正在加载…";

function pad(value: number): string {
  return String(value).padStart(2, "0");
}

function absoluteDate(date: Date): string {
  return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())}`;
}

/** Format list timestamps relative to the supplied clock, falling back to an absolute date. */
export function formatListTime(ms: number | null, now: number): string {
  if (ms === null || !Number.isFinite(ms)) return "—";
  const date = new Date(ms);
  if (!Number.isFinite(date.getTime())) return "—";
  if (!Number.isFinite(now)) return absoluteDate(date);
  const current = new Date(now);
  const dayDelta = Math.floor(Date.UTC(current.getFullYear(), current.getMonth(), current.getDate()) / 86_400_000)
    - Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000);
  if (ms > now || dayDelta < 0) return absoluteDate(date);
  if (dayDelta === 0) return `今天 ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  if (dayDelta === 1) return "昨天";
  if (dayDelta < 7) return ["周日", "周一", "周二", "周三", "周四", "周五", "周六"][date.getDay()] ?? absoluteDate(date);
  return absoluteDate(date);
}

/** Format a detail timestamp as a local absolute date and time. */
export function formatDetailTime(ms: number | null): string {
  if (ms === null || !Number.isFinite(ms)) return "—";
  const date = new Date(ms);
  if (!Number.isFinite(date.getTime())) return "—";
  return `${absoluteDate(date)} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
