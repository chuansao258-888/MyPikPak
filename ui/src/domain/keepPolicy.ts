import type { DuplicateEntry, KeepStrategy } from "./duplicates";

export interface KeepSelection { keepIds: string[]; deleteIds: string[]; protectedCount: number; needsManualChoice: boolean }

const cleanName = (name: string) => !/(?:\(\d+\)|副本|copy)/i.test(name);
const compareOldest = (a: DuplicateEntry, b: DuplicateEntry) => {
  if (a.createdAt === null && b.createdAt !== null) return 1;
  if (b.createdAt === null && a.createdAt !== null) return -1;
  if (a.createdAt !== null && b.createdAt !== null) {
    const order = Date.parse(a.createdAt) - Date.parse(b.createdAt);
    if (order) return order;
  }
  return a.id.localeCompare(b.id);
};

export function selectKeepEntries(
  entries: readonly DuplicateEntry[],
  strategy: KeepStrategy,
  preferredFolderId?: string | null,
): KeepSelection {
  if (entries.length <= 1) return { keepIds: entries.map(({ id }) => id), deleteIds: [], protectedCount: 0, needsManualChoice: false };
  const protectedEntries = entries.filter((entry) => entry.starred || entry.inCollections > 0);
  if (protectedEntries.length >= 2) {
    return { keepIds: entries.map(({ id }) => id), deleteIds: [], protectedCount: protectedEntries.length, needsManualChoice: true };
  }
  if (protectedEntries.length === 1) {
    const keep = protectedEntries[0]!;
    return { keepIds: [keep.id], deleteIds: entries.filter(({ id }) => id !== keep.id).map(({ id }) => id), protectedCount: 1, needsManualChoice: false };
  }
  const ordered = [...entries].sort((a, b) => {
    if (strategy === "newest") {
      if (a.createdAt === null && b.createdAt !== null) return 1;
      if (b.createdAt === null && a.createdAt !== null) return -1;
      if (a.createdAt !== null && b.createdAt !== null) {
        const order = Date.parse(b.createdAt) - Date.parse(a.createdAt);
        if (order) return order;
      }
      return a.id.localeCompare(b.id);
    }
    if (strategy === "shortest-path") return a.parentPath.length - b.parentPath.length || compareOldest(a, b);
    if (strategy === "preferred-folder") {
      const aPreferred = preferredFolderId !== undefined && a.parentId === preferredFolderId;
      const bPreferred = preferredFolderId !== undefined && b.parentId === preferredFolderId;
      return Number(bPreferred) - Number(aPreferred) || compareOldest(a, b);
    }
    if (strategy === "clean-name") return Number(cleanName(b.name)) - Number(cleanName(a.name)) || compareOldest(a, b);
    return compareOldest(a, b);
  });
  const keep = ordered[0]!;
  return { keepIds: [keep.id], deleteIds: entries.filter(({ id }) => id !== keep.id).map(({ id }) => id), protectedCount: 0, needsManualChoice: false };
}
