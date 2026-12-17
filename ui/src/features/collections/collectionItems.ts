import type { DriveEntry } from "../../domain/drive";
import type { CollectionEntry } from "../../components/FileCard";
import { formatByteSize, formatListTime } from "../../domain/format";
import { zhCN } from "../../locales/zh-CN";

export type CollectionSortField = "addedAt" | "name" | "size" | "modifiedAt";
export type CollectionSortDirection = "asc" | "desc";
export type CollectionSortKey = `${CollectionSortField}-${CollectionSortDirection}`;
const collator = new Intl.Collator("zh-CN", { numeric: true, sensitivity: "base" });

export function filterCollectionEntries(entries: DriveEntry[], query: string): DriveEntry[] {
  const needle = query.trim().toLocaleLowerCase("zh-CN");
  return needle ? entries.filter((entry) => entry.name.toLocaleLowerCase("zh-CN").includes(needle)) : entries;
}

export function sortCollectionEntries(entries: DriveEntry[], field: CollectionSortField, direction: CollectionSortDirection, addedAt: ReadonlyMap<string, number>): DriveEntry[] {
  const sign = direction === "asc" ? 1 : -1;
  const value = (entry: DriveEntry): number | string | null => field === "name" ? entry.name : field === "size" ? (entry.kind === "folder" ? 0 : entry.sizeBytes) : field === "modifiedAt" ? (entry.modifiedAt ? Date.parse(entry.modifiedAt) : null) : (addedAt.get(entry.id) ?? null);
  return [...entries].sort((a, b) => {
    const left = value(a); const right = value(b);
    if (left === null || right === null) { if (left !== right) return left === null ? 1 : -1; }
    else { const compared = typeof left === "string" && typeof right === "string" ? collator.compare(left, right) : Number(left) - Number(right); if (compared) return compared * sign; }
    return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
  });
}

export function addedAtLabel(value: number | undefined): string { return formatListTime(value ?? null, Date.now()); }

export function toCollectionEntry(entry: DriveEntry): CollectionEntry {
  const unknown = zhCN.collections.unknownFile;
  return { id: entry.id, name: entry.name, kind: entry.kind, category: entry.category,
    sizeLabel: entry.kind === "folder" ? zhCN.folderKindLabel : formatByteSize(entry.sizeBytes, entry.kind, unknown),
    modifiedLabel: entry.modifiedAt ? entry.modifiedAt.slice(0, 10) : unknown, modifiedAt: entry.modifiedAt, starred: entry.starred };
}
