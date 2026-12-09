import type { DriveFacet, DriveEntry } from "./types";

/** One trashed row kept so a successful undo can put it back where it was (BRW-B18b). */
export interface RestorableEntry {
  entry: DriveEntry;
  /** Its index in the listing at the moment the optimistic remove ran. */
  snapshotIndex: number;
}

/** The scope that removed the rows; a restore only re-inserts while this still matches. */
export interface RestoreScope {
  sessionId: string;
  parentId: string | null;
  facet: DriveFacet | null;
}

export interface RestoreRecord {
  scope: RestoreScope;
  entries: RestorableEntry[];
  /** BRW-B18-R5: ids a completed restore already re-inserted; a late trash settle must not remove them. */
  restoredIds: readonly string[];
}

/** Cap the retained rows so a huge batch cannot grow the record without bound. */
export const RESTORE_RECORD_LIMIT = 200;

export const sameRestoreScope = (a: RestoreScope, b: RestoreScope): boolean =>
  a.sessionId === b.sessionId && a.parentId === b.parentId && a.facet === b.facet;

/** A single trashed batch is one undo target, so the newest batch replaces the prior record. */
export function buildRestoreRecord(scope: RestoreScope, entries: readonly RestorableEntry[]): RestoreRecord | null {
  if (entries.length === 0) return null;
  return { scope, entries: entries.slice(-RESTORE_RECORD_LIMIT), restoredIds: [] };
}

/**
 * BRW-B18-R4: a retry of failed trash items merges its rows into the existing record of the
 * same scope (keeping earlier rows and restore claims); a batch from another scope starts fresh.
 */
export function mergeRestoreRecord(
  existing: RestoreRecord | null,
  scope: RestoreScope,
  entries: readonly RestorableEntry[],
): RestoreRecord | null {
  if (entries.length === 0) return existing;
  if (!existing || !sameRestoreScope(existing.scope, scope)) return buildRestoreRecord(scope, entries);
  const byId = new Map(existing.entries.map((item) => [item.entry.id, item]));
  for (const item of entries) byId.set(item.entry.id, item);
  const merged = [...byId.values()].sort((left, right) => left.snapshotIndex - right.snapshotIndex);
  return { scope, entries: merged.slice(-RESTORE_RECORD_LIMIT), restoredIds: existing.restoredIds };
}

/** Keep only the still-unrestored rows, at the index they had before they were removed. */
export function pendingRestoreEntries(record: RestoreRecord | null, ids: ReadonlySet<string>): RestorableEntry[] {
  if (!record) return [];
  const claimed = new Set(record.restoredIds);
  return record.entries
    .filter((item) => ids.has(item.entry.id) && !claimed.has(item.entry.id))
    .sort((left, right) => left.snapshotIndex - right.snapshotIndex);
}
