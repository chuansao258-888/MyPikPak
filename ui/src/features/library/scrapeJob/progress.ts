import type { LibraryWriteOp, ScrapeStatus } from "../../../domain/library";
import { failedWrite, type Ledger } from "./ledger";
import { rowFailed, type PreviewRow } from "./rows";

const MAX_PROGRESS_ROWS = 50;

export type ProgressState = "queued" | "writing" | "done" | "failed";
export interface ProgressRow {
  folderId: string;
  title: string;
  state: ProgressState;
  /** A write op behind the row; failed write rows offer 重试 / 放弃. */
  opId?: string;
}

/** LIB2-3/R-LIB3: 排队 before the write starts, 写入中 through every write step. */
export function opState(op: LibraryWriteOp): ProgressState {
  if (failedWrite(op)) return "failed";
  if (op.step === "organize") return "queued";
  return "writing";
}

/** F6: the first write of each work, so that no list is searched once per work. */
export function firstOpByFolder(ops: readonly LibraryWriteOp[]): ReadonlyMap<string, LibraryWriteOp> {
  const byFolder = new Map<string, LibraryWriteOp>();
  for (const op of ops) {
    const { folderId } = op;
    if (!byFolder.has(folderId)) byFolder.set(folderId, op);
  }
  return byFolder;
}

/** The numbers of the look-up. `status` is given while the service knows more works than the rows do. */
export function lookupTotals(
  rows: readonly PreviewRow[], rowById: ReadonlyMap<string, PreviewRow>, committed: ReadonlySet<string>, status: ScrapeStatus | null,
) {
  const rowDone = rows.filter((row) => Boolean(row.outcome)).length;
  const failed = rows.filter((row) => row.outcome?.kind === "failed" && rowFailed(row)).length;
  const rowActionable = rows.filter((row) => row.outcome?.kind === "matched" || row.outcome?.kind === "ambiguous").length;

  let committedOnly = 0;
  for (const id of committed) {
    if (!rowById.has(id)) committedOnly += 1;
  }
  const rowMatched = rows.filter((row) => row.outcome?.kind === "matched").length;
  // LIB-B71: panel, card and header button share one total (all works of the look-up, also after partial writes).
  const localTotal = rows.length + committedOnly;
  const localDone = rowDone + committedOnly;
  const total = status ? Math.max(status.total, localTotal) : localTotal;
  const done = status ? Math.min(total, Math.max(status.done, localDone)) : localDone;
  return {
    committedOnly,
    rowFailed: failed,
    total,
    done,
    waiting: Math.max(0, total - done),
    // The service counts the results that wait; what was handed to the writer had been matched too.
    matched: Math.min(done, Math.max(status?.matched ?? 0, rowMatched) + committedOnly),
    dropCount: status ? Math.max(status.matched, rowActionable) : rowActionable,
  };
}

const LEDGER_STATES = { waiting: "queued", writing: "writing", written: "done" } as const;

/** LIB-B33c: failed first, then those being written; at most 50 rows. */
export function buildProgressRows(
  batch: ReadonlySet<string>,
  writes: Ledger,
  opByFolder: ReadonlyMap<string, LibraryWriteOp>,
  titleFor: (folderId: string) => string,
) {
  const all: { folderId: string; state: ProgressState; opId?: string }[] = [];
  for (const folderId of batch) {
    const entry = writes.get(folderId);
    if (entry && !opByFolder.has(folderId)) all.push({ folderId, state: LEDGER_STATES[entry.state] });
  }
  for (const [folderId, op] of opByFolder) all.push({ folderId, state: opState(op), opId: op.opId });
  const rank = (state: ProgressState) => state === "failed" ? 0 : state === "writing" ? 1 : state === "queued" ? 2 : 3;
  const progressRows: ProgressRow[] = all
    .sort((left, right) => rank(left.state) - rank(right.state))
    .slice(0, MAX_PROGRESS_ROWS)
    .map((row) => ({ ...row, title: titleFor(row.folderId) }));
  return { progressRows, progressHidden: all.length - progressRows.length };
}
