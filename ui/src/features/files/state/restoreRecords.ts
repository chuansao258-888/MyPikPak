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
}

/** Cap the retained rows so a huge batch cannot grow the record without bound. */
export const RESTORE_RECORD_LIMIT = 200;

export const sameRestoreScope = (a: RestoreScope, b: RestoreScope): boolean =>
  a.sessionId === b.sessionId && a.parentId === b.parentId && a.facet === b.facet;

/** A single trashed batch is one undo target, so the newest batch replaces the prior record. */
export function buildRestoreRecord(scope: RestoreScope, entries: readonly RestorableEntry[]): RestoreRecord | null {
  if (entries.length === 0) return null;
  return { scope, entries: entries.slice(-RESTORE_RECORD_LIMIT) };
}

/** Keep only the still-unrestored rows, at the index they had before they were removed. */
export function pendingRestoreEntries(record: RestoreRecord | null, ids: ReadonlySet<string>): RestorableEntry[] {
  if (!record) return [];
  return record.entries
    .filter((item) => ids.has(item.entry.id))
    .sort((left, right) => left.snapshotIndex - right.snapshotIndex);
}
