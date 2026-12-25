import { withoutTarSuffix, type TarPackResult, type TarTaskSnapshot } from "../../../domain/cloud";
import type { BatchItemResult, DriveEntry } from "./types";

export type TarEntry = Pick<DriveEntry, "id" | "name">;

/**
 * One batch row per entry of a pack or unpack, or null while the cloud feed still follows the run.
 * `task` is what the feed says about it; an unpack has none.
 */
// reuse-ignore: turns a run into batch rows; TarTaskState is the state type it reads
export function tarRunResults(
  entries: readonly TarEntry[],
  run: TarPackResult,
  task?: TarTaskSnapshot,
): BatchItemResult[] | null {
  const each = (result: (id: string) => Omit<BatchItemResult, "entryId" | "name">) =>
    entries.map(({ id, name }) => ({ entryId: id, name, ...result(id) }));
  if (run.state === "confirmed" || (run.state !== "failed" && task?.state === "confirmed")) {
    return each(() => ({ outcome: "succeeded" }));
  }
  if (run.state === "pending" || run.state === "running") {
    if (task?.state === "outcome_unknown") return each(() => ({ outcome: "unknown", operationId: run.operationId }));
    return task?.state === "failed" ? each(() => ({ outcome: "failed", code: task.errorCode })) : null;
  }
  return each((id) => {
    if (run.convertedIds.includes(id)) return { outcome: "succeeded" };
    if (id !== run.stoppedId) return { outcome: "skipped" };
    return run.state === "failed"
      ? { outcome: "failed", code: run.errorCode }
      : { outcome: "unknown", operationId: run.operationId };
  });
}

/** 重新核对: the server's answer for the one entry whose outcome was open. */
export function reconcileTarResults(results: readonly BatchItemResult[], task: TarTaskSnapshot): BatchItemResult[] {
  return results.map((item) => {
    if (item.operationId !== task.operationId) return item;
    const { entryId, name } = item;
    if (task.state === "confirmed") return { entryId, name, outcome: "succeeded" };
    return task.state === "failed" ? { entryId, name, outcome: "failed", code: task.errorCode } : item;
  });
}

/** LC-56: what the row of an unpacked `.tar` looks like. The server keeps the id. */
export const unpackedPatch = (entry: DriveEntry): Partial<DriveEntry> => ({
  name: withoutTarSuffix(entry.name), kind: "folder", category: "folder", sizeBytes: null,
});
