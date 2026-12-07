import type { CollectionEntry } from "../../../components";
import { formatByteSize, formatListTime } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { TrashEntry } from "./types";

function hasUnknownSize(entry: TrashEntry): boolean {
  return entry.kind === "file" && entry.sizeBytes === null;
}

function hasUnknownDeletedAt(entry: TrashEntry): boolean {
  return entry.deletedAt === null || Number.isNaN(Date.parse(entry.deletedAt));
}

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

/** UXC-G: only list cells use the "—" placeholder plus its hover hint. */
export function toTrashCollectionEntry(
  entry: TrashEntry,
  now: Date,
  options: { dashUnknown?: boolean } = {},
): CollectionEntry {
  const dash = options.dashUnknown === true;
  const sizeUnknown = hasUnknownSize(entry);
  const deletedUnknown = hasUnknownDeletedAt(entry);
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: dash && sizeUnknown ? zhCN.trash.unknownCell : formatTrashSize(entry),
    modifiedLabel: dash && deletedUnknown ? zhCN.trash.unknownCell : formatTrashDeletedAt(entry, now),
    sizeTitle: dash && sizeUnknown ? zhCN.unknownMeta : undefined,
    modifiedTitle: dash && deletedUnknown ? zhCN.trash.deletedAtUnknown : undefined,
  };
}
