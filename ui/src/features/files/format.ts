import type { CollectionEntry } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import type { DriveEntry } from "./types";

const twoDigits = (value: number) => String(value).padStart(2, "0");

function localDateLabel(date: Date): string {
  return `${String(date.getFullYear()).padStart(4, "0")}/${twoDigits(date.getMonth() + 1)}/${twoDigits(date.getDate())}`;
}

export function formatEntrySize(entry: DriveEntry): string {
  if (entry.kind === "folder") {
    return "—";
  }
  if (entry.sizeBytes === null) {
    return zhCN.unknownMeta;
  }
  const bytes = entry.sizeBytes;
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  const kb = bytes / 1024;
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

export function formatEntryModified(entry: DriveEntry, now: Date): string {
  if (entry.modifiedAt === null) {
    return zhCN.unknownMeta;
  }
  const parsed = new Date(entry.modifiedAt);
  if (Number.isNaN(parsed.getTime())) {
    return zhCN.unknownMeta;
  }
  const dateLabel = localDateLabel(parsed);
  if (dateLabel === localDateLabel(now)) {
    return zhCN.files.modifiedToday(`${twoDigits(parsed.getHours())}:${twoDigits(parsed.getMinutes())}`);
  }

  // Calendar arithmetic keeps yesterday correct across daylight-saving transitions.
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  return dateLabel === localDateLabel(yesterday) ? zhCN.files.modifiedYesterday : dateLabel;
}

export function toCollectionEntry(entry: DriveEntry, now: Date): CollectionEntry {
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: formatEntrySize(entry),
    modifiedLabel: formatEntryModified(entry, now),
  };
}
