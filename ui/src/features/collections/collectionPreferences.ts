import type { CollectionViewMode } from "../../components";
import type { CollectionSortDirection, CollectionSortField } from "./collectionItems";

export interface CollectionPreferences { view: CollectionViewMode; sortField: CollectionSortField; sortDirection: CollectionSortDirection }
export function collectionPreferenceKey(accountLabel: string | undefined, sessionId: string): string {
  return `mypikpak.collections.preferences:${encodeURIComponent(accountLabel ?? sessionId)}`;
}
export function readCollectionPrefs(key: string): CollectionPreferences {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null") as Partial<CollectionPreferences> | null;
    return { view: value?.view === "grid" ? "grid" : "list", sortField: ["addedAt", "name", "size", "modifiedAt"].includes(value?.sortField ?? "") ? value!.sortField! : "addedAt", sortDirection: value?.sortDirection === "asc" ? "asc" : "desc" };
  } catch { return { view: "list", sortField: "addedAt", sortDirection: "desc" }; }
}
