import { useSyncExternalStore } from "react";
import type { LibraryChanged } from "../../domain/library";

export type LibraryImportState = "idle" | "indexing" | "failed";
interface Snapshot { state: LibraryImportState; revision: number; event: LibraryChanged | null; imported: boolean }
const snapshots = new Map<string, Snapshot>();
const listeners = new Map<string, Set<() => void>>();
const idle: Snapshot = { state: "idle", revision: 0, event: null, imported: false };

function notify(sessionId: string, state: LibraryImportState, event: LibraryChanged | null, imported = false) {
  const previous = snapshots.get(sessionId) ?? idle;
  snapshots.set(sessionId, { state, revision: previous.revision + 1, event, imported });
  listeners.get(sessionId)?.forEach((listener) => listener());
}

export function setLibraryImportState(sessionId: string, state: LibraryImportState) {
  notify(sessionId, state, null);
}

export function publishLibraryChanged(currentSessionId: string, event: LibraryChanged) {
  if (event.sessionId !== null && event.sessionId !== currentSessionId) return false;
  const current = (snapshots.get(currentSessionId) ?? idle).state;
  // An index-driven sync (sessionId null) only refreshes data; the import's own
  // requested sync is the one that ends "indexing" (LIB-B27).
  if (event.sessionId === null && current === "indexing") {
    notify(currentSessionId, "indexing", event, false);
    return true;
  }
  notify(currentSessionId, event.outcome === "ok" ? "idle" : "failed", event, current === "indexing");
  return true;
}

export function subscribeLibraryImport(sessionId: string, listener: () => void) {
  const set = listeners.get(sessionId) ?? new Set<() => void>();
  set.add(listener);
  listeners.set(sessionId, set);
  return () => { set.delete(listener); if (!set.size) listeners.delete(sessionId); };
}

export function getLibraryImportSnapshot(sessionId: string) { return snapshots.get(sessionId) ?? idle; }

export function useLibraryImportStatus(sessionId: string) {
  return useSyncExternalStore(
    (listener) => subscribeLibraryImport(sessionId, listener),
    () => getLibraryImportSnapshot(sessionId),
    () => idle,
  );
}
