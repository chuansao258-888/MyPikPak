import type { RecentCollection } from "./CollectionRecentSubmenu";

interface RecentCollectionNode { collectionId: string; name: string }

export function collectionRecentKey(accountKey: string) {
  return `mypikpak.collections.recent:${encodeURIComponent(accountKey)}`;
}

export function readRecentCollections(accountKey: string): RecentCollection[] {
  try {
    const value = JSON.parse(localStorage.getItem(collectionRecentKey(accountKey)) ?? "[]") as RecentCollection[];
    return Array.isArray(value) ? value.filter((item) => typeof item.id === "string" && typeof item.name === "string").slice(0, 5) : [];
  } catch { return []; }
}

/** LC-65: brings the recent lists in line with a tree that was just read: a deleted list leaves, a renamed one gets
 *  its new name. `chosen` are the lists used right now; they go to the front. */
export function syncRecentCollections(accountKey: string, tree: readonly RecentCollectionNode[], chosen: readonly string[] = []) {
  const names = new Map(tree.map((node) => [node.collectionId, node.name]));
  const stored = readRecentCollections(accountKey);
  const ids = [...new Set([...chosen, ...stored.map((item) => item.id)])];
  const next = ids.flatMap((id) => { const name = names.get(id); return name === undefined ? [] : [{ id, name }]; }).slice(0, 5);
  if (JSON.stringify(next) === JSON.stringify(stored)) return;
  try { localStorage.setItem(collectionRecentKey(accountKey), JSON.stringify(next)); } catch { /* Recent choices are best-effort. */ }
  window.dispatchEvent(new CustomEvent("mypikpak:collection-recent", { detail: accountKey }));
}
