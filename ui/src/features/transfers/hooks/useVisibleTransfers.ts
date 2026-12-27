
import { useMemo } from "react";
import { canResumeTransfer } from "../state/rowActions";
import type { TransferTask, TransfersState } from "../state/types";

const EMPTY_TASKS: TransferTask[] = [];

export interface VisibleTransfersParams {
  state: TransfersState;
  queueKind: "download" | "upload";
  upload: boolean;
  busyIds: string[];
  visible: TransferTask[];
  uploadKind?: "folders" | "files" | null;
}

export function useVisibleTransfers({
  state, queueKind, upload, visible, uploadKind = null,
}: VisibleTransfersParams) {
  const shownTasks = useMemo(
    () => uploadKind === "folders" ? EMPTY_TASKS : visible,
    [uploadKind, visible],
  );
  const currentTasks = useMemo(
    () => state.tasks.filter((task) => (task.queueKind ?? "download") === queueKind),
    [state.tasks, queueKind],
  );
  // SEL-A01 (CONS-R1): every consumer — count, badges, SelectAllButton state, the delete
  // dialog and the row menu — reads ONE set: selected ∩ visible (queue + filter + not
  // being removed). Selected ids are pruned in the reducer, so the intersection here is
  // exact even before a prune path runs.
  const selectedIdSet = new Set(state.selectedIds);
  const selectedTasks = shownTasks.filter((task) => selectedIdSet.has(task.transferId));
  const pauseCandidates = currentTasks.filter((task) =>
    (task.state === "queued" || task.state === "running"));
  const resumeCandidates = currentTasks.filter((task) => canResumeTransfer(task, upload));
  const retryCandidates = currentTasks.filter((task) =>
    task.state === "failed" && task.error?.retry === "manual");
  const activeCount = currentTasks.filter((task) => task.state !== "completed").length;
  const completedCount = currentTasks.length - activeCount;
  return {
    visible,
    shownTasks,
    currentTasks,
    selectedTasks,
    pauseCandidates,
    resumeCandidates,
    retryCandidates,
    activeCount,
    completedCount,
  };
}
