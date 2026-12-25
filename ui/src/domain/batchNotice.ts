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

/** LC-54: batch result notice items with the shared failure reason by code. */
export function batchNoticeItemsWithReasons(
  results: readonly BatchItemResult[],
  reasons: Partial<Record<string, string>>,
): (BatchNoticeItemShape & { reason?: string })[] {
  return batchNoticeItems(results).map((item) => ({
    ...item,
    reason: reasons[item.code ?? ""],
  }));
}
