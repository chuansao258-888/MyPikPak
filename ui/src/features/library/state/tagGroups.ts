import type { LibraryTagGroup } from "../../../domain/library";

export type TagGroupKey = LibraryTagGroup | "other";

const ORDER: readonly TagGroupKey[] = ["theme", "character", "costume", "body", "act", "play", "kind", "medium", "other"];

export function groupTags<T extends { group?: LibraryTagGroup | null }>(items: T[]): Array<{ key: TagGroupKey; items: T[] }> {
  const groups = new Map<TagGroupKey, T[]>();
  for (const item of items) {
    const key = item.group && ORDER.includes(item.group) ? item.group : "other";
    const bucket = groups.get(key);
    if (bucket) bucket.push(item);
    else groups.set(key, [item]);
  }
  return ORDER.flatMap((key) => {
    const grouped = groups.get(key);
    return grouped?.length ? [{ key, items: grouped }] : [];
  });
}
