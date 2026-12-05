import type { CollectionEntry } from "../../../components";
import { formatByteSize, formatListTime } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { TrashEntry } from "./types";

export function formatTrashSize(entry: TrashEntry): string {
  return formatByteSize(entry.sizeBytes, entry.kind, zhCN.unknownMeta);
}

export function formatTrashDeletedAt(entry: TrashEntry, now: Date): string {
  if (entry.deletedAt === null) {
    return zhCN.trash.deletedAtUnknown;
  }
  const timestamp = Date.parse(entry.deletedAt);
  return Number.isNaN(timestamp) ? zhCN.trash.deletedAtUnknown : formatListTime(timestamp, now.getTime());
}

export function toTrashCollectionEntry(entry: TrashEntry, now: Date): CollectionEntry {
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: formatTrashSize(entry),
    modifiedLabel: formatTrashDeletedAt(entry, now),
  };
}
