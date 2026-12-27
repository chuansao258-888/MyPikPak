import { isOutcomeUnknownError, isSourceChangedError, isSourceUnreadableError } from "../../../domain/portError";
import { isActiveState, type TransferTask } from "./types";

export type TransferRowActionId = "retry-pending" | "pause" | "resume" | "retry" | "reconcile" | "reselect" | "reveal" | "delete";

export interface TransferRowScope {
  upload: boolean;
  /** The queue can move files at all; without it nothing resumes or retries. */
  canRun: boolean;
  canReconcile: boolean;
  canReselect: boolean;
}

/** An upload whose local file cannot be read any more needs a new file, not another try. */
export function canResumeTransfer(task: TransferTask, upload: boolean): boolean {
  return task.state === "paused" && !(upload && isSourceUnreadableError(task.error));
}

/** The one place that decides what a row can do: its buttons, its … menu and its right click read it. */
export function transferRowActionIds(task: TransferTask, { upload, canRun, canReconcile, canReselect }: TransferRowScope): TransferRowActionId[] {
  const { state, error, pendingKind } = task;
  if (pendingKind) return pendingKind === "preparing" ? ["delete"] : ["retry-pending", "delete"];
  const needsNewFile = isSourceChangedError(error) || (state === "paused" && isSourceUnreadableError(error));
  const possible: Record<Exclude<TransferRowActionId, "retry-pending">, boolean> = {
    pause: isActiveState(state),
    resume: canRun && canResumeTransfer(task, upload),
    retry: state === "failed" && canRun && (!upload || error?.retry === "manual"),
    reconcile: upload && canReconcile && isOutcomeUnknownError(error),
    reselect: upload && canReselect && needsNewFile,
    reveal: state === "completed" && (!upload || Boolean(task.targetFolderId)),
    delete: true,
  };
  return (Object.keys(possible) as (keyof typeof possible)[]).filter((id) => possible[id]);
}
