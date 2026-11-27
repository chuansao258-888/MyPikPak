import type { CollectionEntry } from "../../components";
import { formatByteSize } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";
import type { DriveEntry } from "./state/types";

const twoDigits = (value: number) => String(value).padStart(2, "0");

function localDateLabel(date: Date): string {
  return `${String(date.getFullYear()).padStart(4, "0")}/${twoDigits(date.getMonth() + 1)}/${twoDigits(date.getDate())}`;
}

export function formatEntrySize(entry: DriveEntry): string {
  return formatByteSize(entry.sizeBytes, entry.kind, zhCN.unknownMeta);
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
    modifiedAt: entry.modifiedAt,
    starred: entry.starred,
    previewChildren: entry.previewChildren,
  };
}
