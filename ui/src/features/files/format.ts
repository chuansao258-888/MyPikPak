import type { CollectionEntry } from "../../components";
import { formatByteSize, formatListTime } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";
import type { DriveEntry } from "./state/types";

export function formatEntrySize(entry: DriveEntry): string {
  return formatByteSize(entry.sizeBytes, entry.kind, zhCN.unknownMeta);
}

export function formatEntryModified(entry: DriveEntry, now: Date): string {
  const timestamp = entry.modifiedAt === null ? null : Date.parse(entry.modifiedAt);
  return formatListTime(timestamp, now.getTime());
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
