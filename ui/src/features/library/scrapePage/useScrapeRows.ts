import { useMemo } from "react";
import type { LibraryWriteOp } from "../../../domain/library";
import type { Ledger, PreviewRow } from "../scrapeJob";

export type ScrapeChip = "all" | "writable" | "choose" | "unmatched" | "written";
export interface ScrapePageItem {
  folderId: string;
  kind: "unfinished" | "writing" | "waiting" | "lookup" | "written";
  row?: PreviewRow;
  op?: LibraryWriteOp;
}
interface Inputs {
  rows: readonly PreviewRow[];
  writes: Ledger;
  unfinished: readonly LibraryWriteOp[];
  eligible: (row: PreviewRow) => boolean;
  chip: ScrapeChip;
}

export function scrapeRows({ rows, writes, unfinished, eligible, chip }: Inputs) {
  const counts: Record<ScrapeChip, number> = { all: 0, writable: 0, choose: 0, unmatched: 0, written: 0 };
  const groups: ScrapePageItem[][] = [[], [], [], [], []];
  const seen = new Set<string>();
  const add = (item: ScrapePageItem, filter?: ScrapeChip) => {
    if (seen.has(item.folderId)) return;
    seen.add(item.folderId);
    counts.all++;
    if (filter) counts[filter]++;
    if (chip === "all" || chip === filter) {
      const index = item.kind === "unfinished" ? 0 : item.kind === "writing" ? 1 : item.kind === "waiting" ? 2 : item.kind === "lookup" ? 3 : 4;
      groups[index]!.push(item);
    }
  };
  for (const op of unfinished) add({ folderId: op.folderId, kind: "unfinished", op });
  for (const [folderId, entry] of writes) add({ folderId, kind: entry.state, row: entry.row }, entry.state === "written" ? "written" : undefined);
  for (const row of rows) {
    const filter = eligible(row) ? "writable" : !row.skipped && row.outcome?.kind === "ambiguous" ? "choose"
      : row.refused !== undefined || row.outcome?.kind === "failed" || row.outcome?.kind === "not_found" ? "unmatched" : undefined;
    add({ folderId: row.work.folderId, kind: "lookup", row }, filter);
  }
  return { items: groups.flat(), counts };
}

export function useScrapeRows(inputs: Inputs) {
  const { rows, writes, unfinished, eligible, chip } = inputs;
  return useMemo(() => scrapeRows({ rows, writes, unfinished, eligible, chip }), [rows, writes, unfinished, eligible, chip]);
}
