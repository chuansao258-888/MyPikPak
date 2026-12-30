import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { BatchItemResult } from "../../files";

/** A second try of these ends the same way. */
const FINAL_CODES = new Set(["share_restore_own"]);

/**
 * LC-140: the result card says why nothing was saved. One reason for all stands once below the
 * names; different reasons stand at their names. A full drive has its own notice above the card.
 */
export function explainSaveFailures(results: readonly BatchItemResult[]) {
  const failed = results.filter((item) => item.outcome === "failed");
  const wordsOf = (item: BatchItemResult) => item.code && !driveSpaceCode(item.code)
    ? zhCN.clipboard.shareSaveFailureReasons[item.code] : undefined;
  const words = new Set(failed.map(wordsOf));
  const shared = words.size === 1 ? [...words][0] : undefined;
  return {
    results: shared ? results : results.map((item) => ({
      ...item, reason: item.outcome === "failed" ? wordsOf(item) : undefined,
    })),
    moreLabel: shared,
    canRetry: failed.length === 0 || failed.some((item) => !item.code || !FINAL_CODES.has(item.code)),
  };
}
