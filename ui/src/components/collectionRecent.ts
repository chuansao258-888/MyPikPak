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

export function rememberRecentCollections(accountKey: string, tree: readonly RecentCollectionNode[], ids: string[]) {
  const names = new Map(tree.map((node) => [node.collectionId, node.name]));
  const next = [...ids.flatMap((id) => names.has(id) ? [{ id, name: names.get(id)! }] : []), ...readRecentCollections(accountKey).filter((item) => !ids.includes(item.id))].slice(0, 5);
  try { localStorage.setItem(collectionRecentKey(accountKey), JSON.stringify(next)); } catch { /* Recent choices are best-effort. */ }
  window.dispatchEvent(new CustomEvent("mypikpak:collection-recent", { detail: accountKey }));
}
