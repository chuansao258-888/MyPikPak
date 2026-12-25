/** Shared B13 local-intent projection. Both file listings and search hits satisfy this shape. */
export interface PendingOverlayEntry { id: string; name: string; kind: "folder" | "file"; starred: boolean }
export interface PendingCollection { parentId: string | null; facet: "recent" | "starred" | null }
type Base<T extends PendingOverlayEntry> = { id: string; entry: T; collection: PendingCollection; index: number; status?: "pending" | "unknown"; action?: TarAction };
/** LC-61: the action whose sign the row carries until it ends. */
export type TarAction = "pack" | "unpack";
export type PendingOperation<T extends PendingOverlayEntry = PendingOverlayEntry> =
  | (Base<T> & { kind: "remove" })
  | (Base<T> & { kind: "patch"; patch: Partial<Omit<T, "id">> })
  | (Base<T> & { kind: "add" });
export type PendingOperationInput<T extends PendingOverlayEntry = PendingOverlayEntry> =
  | { id: string; kind: "remove"; entry: T; snapshotIndex?: number }
  | { id: string; kind: "patch"; entry: T; patch: Partial<Omit<T, "id">>; snapshotIndex?: number; action?: TarAction }
  | { id: string; kind: "add"; entry: T; snapshotIndex?: number };
export type PendingOverlay<T extends PendingOverlayEntry = PendingOverlayEntry> = readonly PendingOperation<T>[];
export const EMPTY_PENDING_OVERLAY: PendingOverlay = [];
export const samePendingCollection = (a: PendingCollection, b: PendingCollection) => a.parentId === b.parentId && a.facet === b.facet;
export function applyPendingOverlay<T extends PendingOverlayEntry>(items: readonly T[], overlay: PendingOverlay, collection: PendingCollection): T[] {
  const next = [...items];
  for (const operation of overlay) {
    if (!samePendingCollection(operation.collection, collection)) continue;
    const index = next.findIndex((item) => item.id === operation.entry.id);
    if (operation.kind === "remove" && index >= 0) next.splice(index, 1);
    else if (operation.kind === "patch" && index >= 0) next[index] = { ...next[index]!, ...operation.patch };
    else if (operation.kind === "add" && index < 0) { const file = next.findIndex((item) => item.kind !== "folder"); next.splice(file < 0 ? next.length : file, 0, operation.entry as T); }
  }
  return next;
}
export function optimisticOverlay<T extends PendingOverlayEntry>(overlay: PendingOverlay<T>, id: string, operation: PendingOperationInput<T>, collection: PendingCollection, index: number): PendingOverlay<T> {
  const { snapshotIndex, ...pending } = operation;
  return [...overlay.filter((item) => item.id !== id), { ...pending, id, collection, index: snapshotIndex ?? index } as PendingOperation<T>];
}
export const settlePendingOverlay = <T extends PendingOverlayEntry>(overlay: PendingOverlay<T>, ids: readonly string[]): PendingOverlay<T> => overlay.filter((operation) => !new Set(ids).has(operation.id));
export const markPendingUnknown = <T extends PendingOverlayEntry>(overlay: PendingOverlay<T>, ids: readonly string[]): PendingOverlay<T> => overlay.map((operation) => new Set(ids).has(operation.id) ? { ...operation, status: "unknown" } : operation) as PendingOverlay<T>;
export function dropResolvedUnknown<T extends PendingOverlayEntry>(overlay: PendingOverlay<T>, items: readonly T[], collection: PendingCollection): PendingOverlay<T> {
  return overlay.filter((operation) => { if (operation.status !== "unknown" || !samePendingCollection(operation.collection, collection)) return true; const row = items.find((item) => item.id === operation.entry.id); if (operation.kind === "remove") return row !== undefined; if (operation.kind === "add") return row === undefined; return row === undefined || Object.entries(operation.patch).some(([key, value]) => row[key as keyof T] !== value); });
}
