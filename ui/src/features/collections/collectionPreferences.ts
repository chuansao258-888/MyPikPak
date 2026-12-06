import type { CollectionViewMode } from "../../components";
import type { CollectionSortDirection, CollectionSortField } from "./collectionItems";

export interface CollectionPreferences { view: CollectionViewMode; sortField: CollectionSortField; sortDirection: CollectionSortDirection }
/** COL-3e: the poster/list toggle is remembered per collection, keyed by account. */
export function collectionPreferenceKey(accountLabel: string | undefined, sessionId: string, collectionId: string | null): string {
  return `mypikpak.collections.preferences:${encodeURIComponent(accountLabel ?? sessionId)}:${collectionId ?? "overview"}`;
}
export function readCollectionPrefs(key: string): CollectionPreferences {
  try {
    const value = JSON.parse(localStorage.getItem(key) ?? "null") as Partial<CollectionPreferences> | null;
    return { view: value?.view === "list" ? "list" : "grid", sortField: ["addedAt", "name", "size", "modifiedAt"].includes(value?.sortField ?? "") ? value!.sortField! : "addedAt", sortDirection: value?.sortDirection === "asc" ? "asc" : "desc" };
  } catch { return { view: "grid", sortField: "addedAt", sortDirection: "desc" }; }
}