import type { LibraryWriteOp, WriteProgress } from "../../../domain/library";
import type { PreviewRow } from "./rows";

/** SCT-4 a: how many works one commit takes. */
export const WRITE_GROUP = 10;

export type WriteState = "waiting" | "writing" | "written";
export interface WriteOptions { jobId: string; overwriteCover: boolean; withSubtitles: boolean }
export interface WriteEntry {
  row: PreviewRow;
  state: WriteState;
  /** What was chosen at the click; an unfinished write that was retried has none. */
  options?: WriteOptions;
}
/** D3: the works handed to the writes, in the order of the clicks. */
export type Ledger = ReadonlyMap<string, WriteEntry>;
export interface WriteGroup { folderIds: string[]; options: WriteOptions }

export function without<Value>(entries: ReadonlyMap<string, Value>, folderIds: Iterable<string>): ReadonlyMap<string, Value> {
  const next = new Map(entries);
  for (const id of folderIds) next.delete(id);
  return next.size === entries.size ? entries : next;
}

/** Only works that are being written change; one that has left the ledger does not come back. */
export function markWritten(ledger: Ledger, folderIds: Iterable<string>): Ledger {
  const next = new Map(ledger);
  for (const id of folderIds) {
    const entry = next.get(id);
    if (entry) next.set(id, { ...entry, state: "written", row: { ...entry.row, step: "done" } });
  }
  return next;
}

export function failedWrite(op: Pick<LibraryWriteOp, "step" | "error">): boolean {
  return op.step === "failed" || Boolean(op.error);
}

/** What an event says about a work of the ledger: a failed one leaves it and is an unfinished write from then on. */
export function applyWriteEvent(ledger: Ledger, event: WriteProgress): Ledger {
  const entry = ledger.get(event.folderId);
  if (!entry) return ledger;
  if (event.step === "done") return markWritten(ledger, [event.folderId]);
  if (failedWrite(event)) return without(ledger, [event.folderId]);
  if (entry.state === "written") return ledger;
  return new Map(ledger).set(event.folderId, { ...entry, state: "writing", row: { ...entry.row, step: event.step } });
}

/** The next works that wait with the same choices, and the ledger with them being written. */
export function takeGroup(ledger: Ledger): { group: WriteGroup; ledger: Ledger } | null {
  let options: WriteOptions | undefined;
  const folderIds: string[] = [];
  const next = new Map(ledger);
  for (const [id, entry] of ledger) {
    if (entry.state !== "waiting" || !entry.options) continue;
    options ??= entry.options;
    const { jobId, overwriteCover, withSubtitles } = entry.options;
    if (jobId !== options.jobId || overwriteCover !== options.overwriteCover || withSubtitles !== options.withSubtitles) break;
    next.set(id, { ...entry, state: "writing" });
    if (folderIds.push(id) === WRITE_GROUP) break;
  }
  return options ? { group: { folderIds, options }, ledger: next } : null;
}

export function idsIn(ledger: Ledger, ...states: WriteState[]): string[] {
  return [...ledger].filter(([, entry]) => states.includes(entry.state)).map(([id]) => id);
}
