import { rollbackOptimisticFilesOperation } from "./reducer/operations";
import type { DriveFacet, FilesState } from "./types";

/** BRW-B15 session-local facet paints. State is copied so reducers remain owner.
 *  BRW-B21a: the drive root (facet null) is snapshotted under "files" too, so a sidebar
 *  switch back to 全部文件 paints its previous items instead of an empty frame. */
const MAX_PER_SESSION = 4;
export type FacetSnapshotState = Omit<FilesState, "pendingOverlay">;
type Snapshot = { state: FacetSnapshotState; scrollTop: number };
const sessions = new Map<string, Map<string, Snapshot>>();

function key(facet: DriveFacet | null) { return facet ?? "files"; }

export function saveFacetSnapshot(state: FilesState, scrollTop?: number): void {
  // BRW-B16: only the facet LIST is snapshotted; a folder opened inside the facet
  // must not overwrite it (its scroll belongs to FolderScrollMemory).
  if (state.parentId !== null) return;
  if (state.inFlight || (state.loadStatus !== "ready" && state.loadStatus !== "empty")) return;
  const perSession = sessions.get(state.sessionId) ?? new Map<string, Snapshot>();
  sessions.set(state.sessionId, perSession);
  const id = key(state.facet);
  // A re-render without an explicit scroll reading must not lose the user position.
  const top = scrollTop ?? perSession.get(id)?.scrollTop ?? 0;
  perSession.delete(id);
  perSession.set(id, { state: snapshotState(state), scrollTop: top });
  while (perSession.size > MAX_PER_SESSION) perSession.delete(perSession.keys().next().value!);
}

/** STU-B01: seeds a snapshot read from the persisted first page at app start.
 * An already-visited facet keeps its newer session-local snapshot. */
export function seedFacetSnapshot(state: FilesState): void {
  if (!state.facet) return;
  const perSession = sessions.get(state.sessionId) ?? new Map<string, Snapshot>();
  sessions.set(state.sessionId, perSession);
  const id = key(state.facet);
  if (perSession.has(id)) return;
  perSession.set(id, { state: snapshotState(state), scrollTop: 0 });
  while (perSession.size > MAX_PER_SESSION) perSession.delete(perSession.keys().next().value!);
}

function snapshotState(state: FilesState): FacetSnapshotState {
  // Save the listing before local writes so a settled operation cannot reappear on return.
  const { pendingOverlay: _pendingOverlay, ...listing } = rollbackOptimisticFilesOperation(
    state, state.pendingOverlay.map((operation) => operation.id));
  return { ...listing, items: [...listing.items], selectedIds: [...listing.selectedIds] };
}

function copySnapshot(found: Snapshot): Snapshot {
  return {
    state: { ...found.state, items: [...found.state.items], selectedIds: [...found.state.selectedIds] },
    scrollTop: found.scrollTop,
  };
}

export function peekFacetSnapshot(sessionId: string, facet: DriveFacet | null): Snapshot | null {
  const found = sessions.get(sessionId)?.get(key(facet));
  return found ? copySnapshot(found) : null;
}

export function readFacetSnapshot(sessionId: string, facet: DriveFacet | null): Snapshot | null {
  const perSession = sessions.get(sessionId);
  const found = perSession?.get(key(facet));
  if (!found || !perSession) return null;
  perSession.delete(key(facet));
  perSession.set(key(facet), found);
  return copySnapshot(found);
}

export function updateFacetSnapshot(
  sessionId: string,
  facet: DriveFacet | null,
  updater: (current: Snapshot) => FacetSnapshotState,
): void {
  const perSession = sessions.get(sessionId);
  const found = perSession?.get(key(facet));
  if (!found || !perSession) return;
  const nextState = updater(copySnapshot(found));
  perSession.set(key(facet), {
    state: snapshotState({ ...nextState, pendingOverlay: [] }),
    scrollTop: found.scrollTop,
  });
}

export function clearFacetSnapshots(sessionId?: string): void {
  if (sessionId === undefined) sessions.clear(); else sessions.delete(sessionId);
}
