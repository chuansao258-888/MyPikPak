export interface FormatByteSizeOptions {
  compact?: boolean;
  /** Render in a fixed unit with `fractionDigits` (default 0 for B, 1 otherwise). */
  unit?: "B" | "KB" | "MB" | "GB" | "TB";
  fractionDigits?: number;
}

const BYTE_UNIT_FACTORS = {
  B: 1,
  KB: 1024,
  MB: 1024 ** 2,
  GB: 1024 ** 3,
  TB: 1024 ** 4,
} as const;

/** Shared byte-size formatting; unknownLabel avoids coupling domain to locales. */
export function formatByteSize(
  sizeBytes: number | null,
  kind: "folder" | "file",
  unknownLabel: string,
  options?: FormatByteSizeOptions,
): string {
  if (kind === "folder") {
    return "—";
  }
  if (sizeBytes === null) {
    return unknownLabel;
  }
  if (options?.unit) {
    const digits = options.fractionDigits ?? (options.unit === "B" ? 0 : 1);
    return `${(sizeBytes / BYTE_UNIT_FACTORS[options.unit]).toFixed(digits)} ${options.unit}`;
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

/** Shared fixed-decimal formatting (R26): display precision stays behind one entry point. */
export function formatFixed(value: number, fractionDigits: number): string {
  return value.toFixed(fractionDigits);
}

/** Rating with one decimal place and no trailing zero truncation (e.g. 7.5, 8.0 -> 8.0). */
export function formatRating(value: number): string {
  const tenths = Math.round(value * 10);
  return `${Math.trunc(tenths / 10)}.${Math.abs(tenths % 10)}`;
}

export const LOADING_COPY = "正在加载…";

function pad(value: number): string {
  return String(value).padStart(2, "0");
}

/**
 * Shared media clock formatting. `hours: true` pins H:MM:SS; `hours: false` keeps
 * total minutes (M:SS); omitted auto-switches at one hour.
 */
export function formatMediaDuration(ms: number, options?: { hours?: boolean }): string {
  const safeMs = Number.isFinite(ms) && ms > 0 ? ms : 0;
  const totalSeconds = Math.floor(safeMs / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  const useHours = options?.hours ?? hours > 0;
  if (useHours) {
    return `${hours}:${pad(minutes)}:${pad(seconds)}`;
  }
  return `${Math.floor(totalSeconds / 60)}:${pad(seconds)}`;
}

function absoluteDate(date: Date): string {
  return `${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())}`;
}

const RELATIVE_DAY = new Intl.RelativeTimeFormat("zh-CN", { numeric: "auto" });
const WEEKDAY_SHORT = new Intl.DateTimeFormat("zh-CN", { weekday: "short" });

/** Format list timestamps relative to the supplied clock, falling back to an absolute date. */
export function formatListTime(ms: number | null, now: number): string {
  if (ms === null || !Number.isFinite(ms)) return "—";
  const date = new Date(ms);
  if (!Number.isFinite(date.getTime())) return "—";
  if (!Number.isFinite(now)) return absoluteDate(date);
  const current = new Date(now);
  const dayDelta = Math.floor(Date.UTC(current.getFullYear(), current.getMonth(), current.getDate()) / 86_400_000)
    - Math.floor(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000);
  // UI-57: a file made after the page took its `now` is still a file of today.
  if (dayDelta < 0) return absoluteDate(date);
  if (dayDelta === 0) return `${RELATIVE_DAY.format(0, "day")} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  if (dayDelta === 1) return RELATIVE_DAY.format(-1, "day");
  if (dayDelta < 7) return WEEKDAY_SHORT.format(date);
  return absoluteDate(date);
}

/** The time of day alone, for something that is less than a day away. */
export function formatTimeOfDay(ms: number): string {
  const date = new Date(ms);
  return Number.isFinite(date.getTime()) ? `${pad(date.getHours())}:${pad(date.getMinutes())}` : "—";
}

export interface FormatDetailTimeOptions {
  /** Render only the date part. */
  dateOnly?: boolean;
  /** Read civil fields in UTC instead of the local time zone. */
  utc?: boolean;
  /** "slash" = YYYY/MM/DD (default); "long" = medium Chinese date label. */
  style?: "slash" | "long";
}

/** Format a detail timestamp as a local absolute date and time. */
export function formatDetailTime(ms: number | null, options?: FormatDetailTimeOptions): string {
  if (ms === null || !Number.isFinite(ms)) return "—";
  const date = new Date(ms);
  if (!Number.isFinite(date.getTime())) return "—";
  if (options?.style === "long") {
    return new Intl.DateTimeFormat("zh-CN", {
      dateStyle: "medium",
      timeZone: options.utc ? "UTC" : undefined,
    }).format(date);
  }
  const datePart = options?.utc
    ? `${date.getUTCFullYear()}/${pad(date.getUTCMonth() + 1)}/${pad(date.getUTCDate())}`
    : absoluteDate(date);
  if (options?.dateOnly) return datePart;
  const hours = options?.utc ? date.getUTCHours() : date.getHours();
  const minutes = options?.utc ? date.getUTCMinutes() : date.getMinutes();
  return `${datePart} ${pad(hours)}:${pad(minutes)}`;
}

const COUNT_FORMATTER = new Intl.NumberFormat("zh-CN");

/** Display counts with locale grouping (for example 1,234). */
export function formatCount(value: number): string {
  if (!Number.isFinite(value)) return "—";
  return COUNT_FORMATTER.format(value);
}

const LANGUAGE_NAMES = new Intl.DisplayNames("zh-CN", { type: "language" });

/** Chinese name of a language code (`ja` → 日语); an unknown code stays as it is. */
export function formatLanguageName(code: string): string {
  try {
    return LANGUAGE_NAMES.of(code) ?? code;
  } catch {
    return code;
  }
}

/** Progress in bytes with one unit for both numbers, for example "2.1 / 7.5 GB". */
export function formatByteProgress(doneBytes: number, totalBytes: number): string {
  const unit = totalBytes >= BYTE_UNIT_FACTORS.GB ? "GB" : "MB";
  return `${formatFixed(doneBytes / BYTE_UNIT_FACTORS[unit], 1)} / ${formatFixed(totalBytes / BYTE_UNIT_FACTORS[unit], 1)} ${unit}`;
}
