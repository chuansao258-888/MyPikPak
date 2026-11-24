
import { visibleTransferTasks } from "../state/reducer";
import type { TransfersState } from "../state/types";

export interface VisibleTransfersParams {
  state: TransfersState;
  queueKind: "download" | "upload";
  upload: boolean;
  busyIds: string[];
}

export function useVisibleTransfers({ state, queueKind, upload, busyIds }: VisibleTransfersParams) {
  const visible = visibleTransferTasks(state);
  const currentTasks = state.tasks.filter((task) => (task.queueKind ?? "download") === queueKind);
  const selectedTasks = currentTasks.filter((task) => state.selectedIds.includes(task.transferId));
  const allVisibleSelected = visible.length > 0 && visible.every((task) => state.selectedIds.includes(task.transferId));
  const pauseCandidates = currentTasks.filter((task) =>
    (task.state === "queued" || task.state === "running") && !busyIds.includes(task.transferId));
  const resumeCandidates = currentTasks.filter((task) => task.state === "paused"
    && !(upload && task.error?.code === "source_unreadable") && !busyIds.includes(task.transferId));
  const retryCandidates = currentTasks.filter((task) =>
    task.state === "failed" && task.error?.retry === "manual" && !busyIds.includes(task.transferId));
  const activeCount = currentTasks.filter((task) => task.state !== "completed").length;
  const completedCount = currentTasks.length - activeCount;
  return {
    visible,
    currentTasks,
    selectedTasks,
    allVisibleSelected,
    pauseCandidates,
    resumeCandidates,
    retryCandidates,
    activeCount,
    completedCount,
  };
}
