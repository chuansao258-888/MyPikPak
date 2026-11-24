import type { CollectionEntry } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { TrashEntry } from "./types";

const twoDigits = (value: number) => String(value).padStart(2, "0");

function localDateLabel(date: Date): string {
  return `${String(date.getFullYear()).padStart(4, "0")}/${twoDigits(date.getMonth() + 1)}/${twoDigits(date.getDate())}`;
}

export function formatTrashSize(entry: TrashEntry): string {
  return formatByteSize(entry.sizeBytes, entry.kind, zhCN.unknownMeta);
}

export function formatTrashDeletedAt(entry: TrashEntry, now: Date): string {
  if (entry.deletedAt === null) {
    return zhCN.trash.deletedAtUnknown;
  }
  const parsed = new Date(entry.deletedAt);
  if (Number.isNaN(parsed.getTime())) {
    return zhCN.trash.deletedAtUnknown;
  }
  const dateLabel = localDateLabel(parsed);
  if (dateLabel === localDateLabel(now)) {
    return zhCN.trash.deletedTodayLabel(`${twoDigits(parsed.getHours())}:${twoDigits(parsed.getMinutes())}`);
  }
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  return dateLabel === localDateLabel(yesterday) ? zhCN.trash.deletedYesterdayLabel : dateLabel;
}

export function toTrashCollectionEntry(entry: TrashEntry, now: Date): CollectionEntry {
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: formatTrashSize(entry),
    modifiedLabel: formatTrashDeletedAt(entry, now),
    secondaryLabel: entry.retentionLabel ?? zhCN.trash.retentionUnknownLabel,
  };
}
