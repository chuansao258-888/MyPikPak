import type { BatchItemResult } from "./drive";

export interface BatchNoticeItemShape {
  entryId: string;
  name: string;
  outcome: BatchItemResult["outcome"];
  code: string | null;
}

/** Normalizes batch results to the shared BatchResultNotice item shape. */
export function batchNoticeItems(results: readonly BatchItemResult[]): BatchNoticeItemShape[] {
  return results.map((item) => ({
    entryId: item.entryId,
    name: item.name,
    outcome: item.outcome,
    code: item.code ?? null,
  }));
}
