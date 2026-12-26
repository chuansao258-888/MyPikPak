import type { LibraryWriteOp, ScrapeStatus } from "../../../domain/library";
import type { PreviewRow } from "./rows";

const MAX_PROGRESS_ROWS = 50;

export type ProgressState = "queued" | "fetching" | "writing" | "done" | "failed";
export interface ProgressRow {
  folderId: string;
  title: string;
  state: ProgressState;
  /** A write op behind the row; failed write rows offer 重试 / 放弃. */
  opId?: string;
  /** A preview row that failed before any write op existed; retry restarts its preview. */
  previewRetry?: boolean;
}

/** LIB2-3/R-LIB3: 排队 before the write starts, 写回中 through every write step. */
export function opState(op: LibraryWriteOp): ProgressState {
  if (op.step === "failed" || op.error) return "failed";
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
  const rowMatched = rows.filter((row) => row.outcome?.kind === "matched").length;
  const rowFailed = rows.filter((row) => row.outcome?.kind === "failed").length;
  const rowActionable = rows.filter((row) => row.outcome?.kind === "matched" || row.outcome?.kind === "ambiguous").length;

  let committedOnly = 0;
  for (const id of committed) {
    if (!rowById.has(id)) committedOnly += 1;
  }
  // LIB-B71: panel, card and header button share one total (all works of the look-up, also after partial writes).
  const localTotal = rows.length + committedOnly;
  const localDone = rowDone + committedOnly;
  const total = status ? Math.max(status.total, localTotal) : localTotal;
  const done = status ? Math.min(total, Math.max(status.done, localDone)) : localDone;
  return {
    committedOnly,
    rowFailed,
    total,
    done,
    waiting: Math.max(0, total - done),
    matched: status ? Math.max(status.matched, rowMatched) : rowMatched,
    dropCount: status ? Math.max(status.matched, rowActionable) : rowActionable,
  };
}

export interface WriteBatch { folderIds: string[]; error: string; ready: boolean }

/** LIB-B33c: failed first, then those being written; at most 50 rows. */
export function buildProgressRows(
  batch: WriteBatch | null,
  opByFolder: ReadonlyMap<string, LibraryWriteOp>,
  rowById: ReadonlyMap<string, PreviewRow>,
  titleFor: (folderId: string) => string,
) {
  const allProgressRows: ProgressRow[] = [];
  const seen = new Set<string>();
  if (batch) {
    for (const folderId of batch.folderIds) {
      const op = opByFolder.get(folderId);
      const row = rowById.get(folderId);
      seen.add(folderId);
      if (op) {
        const state = opState(op);
        allProgressRows.push({ folderId, title: titleFor(folderId), state, opId: op.opId });
      } else if (row && !row.outcome) {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: "fetching" });
      } else if (row?.outcome?.kind === "failed") {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: "failed", previewRetry: true });
      } else {
        allProgressRows.push({ folderId, title: titleFor(folderId), state: batch.ready ? "done" : "queued" });
      }
    }
  }
  for (const [folderId, op] of opByFolder) {
    if (seen.has(folderId)) continue;
    allProgressRows.push({ folderId, title: titleFor(folderId), state: opState(op), opId: op.opId });
  }
  const progressRank = (state: ProgressState) =>
    state === "failed" ? 0 : state === "writing" || state === "fetching" ? 1 : state === "queued" ? 2 : 3;
  const progressRows = allProgressRows
    .map((row, index) => ({ row, index }))
    .sort((left, right) => progressRank(left.row.state) - progressRank(right.row.state) || left.index - right.index)
    .slice(0, MAX_PROGRESS_ROWS)
    .map((entry) => entry.row);
  return { progressRows, progressHidden: Math.max(0, allProgressRows.length - progressRows.length) };
}
