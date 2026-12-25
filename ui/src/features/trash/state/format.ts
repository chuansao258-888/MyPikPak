import type { CollectionEntry } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";
import type { TrashEntry } from "./types";

function hasUnknownSize(entry: TrashEntry): boolean {
  return entry.kind === "file" && entry.sizeBytes === null;
}

function purgeTimestamp(purgeAt: string | null): number | null {
  if (purgeAt === null) return null;
  const timestamp = Date.parse(purgeAt);
  return Number.isNaN(timestamp) ? null : timestamp;
}

export function formatTrashSize(entry: TrashEntry): string {
  return formatByteSize(entry.sizeBytes, entry.kind, zhCN.unknownMeta);
}

const DAY_MS = 24 * 60 * 60 * 1000;
const HOUR_MS = 60 * 60 * 1000;

/** LC-42: the server's purge moment shown as the time left before permanent deletion. */
export function formatTrashPurgeAt(purgeAt: string | null, now: Date): string {
  const timestamp = purgeTimestamp(purgeAt);
  if (timestamp === null) return zhCN.trash.unknownCell;
  const remaining = timestamp - now.getTime();
  if (remaining <= 0) return zhCN.trash.purgeImminent;
  if (remaining >= DAY_MS) return zhCN.trash.purgeDays(Math.floor(remaining / DAY_MS));
  if (remaining >= HOUR_MS) return zhCN.trash.purgeHours(Math.floor(remaining / HOUR_MS));
  return zhCN.trash.purgeImminent;
}

/** An unknown time is a "—" in the row, so its hint says what the dash means (UXC-G). */
export function formatTrashPurgeTitle(purgeAt: string | null): string {
  const timestamp = purgeTimestamp(purgeAt);
  if (timestamp === null) return zhCN.unknownMeta;
  const date = new Date(timestamp);
  const pad = (value: number) => String(value).padStart(2, "0");
  return zhCN.trash.purgeTitle(`${date.getFullYear()}/${pad(date.getMonth() + 1)}/${pad(date.getDate())}`);
}

/** UXC-G: only list cells use the "—" placeholder plus its hover hint. */
export function toTrashCollectionEntry(
  entry: TrashEntry,
  now: Date,
  options: { dashUnknown?: boolean } = {},
): CollectionEntry {
  const dash = options.dashUnknown === true;
  const sizeUnknown = hasUnknownSize(entry);
  return {
    id: entry.id,
    name: entry.name,
    kind: entry.kind,
    category: entry.category,
    sizeLabel: dash && sizeUnknown ? zhCN.trash.unknownCell : formatTrashSize(entry),
    modifiedLabel: formatTrashPurgeAt(entry.purgeAt, now),
    sizeTitle: dash && sizeUnknown ? zhCN.unknownMeta : undefined,
    modifiedTitle: formatTrashPurgeTitle(entry.purgeAt),
  };
}
