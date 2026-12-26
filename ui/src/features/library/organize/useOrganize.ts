import { useCallback, useRef, useState } from "react";
import type { LibraryPort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import {
  organizeCanContinueUndo,
  organizeCanResume,
  organizeCanUndo,
  organizeEndedIncomplete,
  organizeIsUndo,
  organizeRunActive,
  organizeRunView,
} from "./reasons";
import { useOrganizePlan, type OrganizeDestination, type OrganizeFolder, type UseOrganizePlanOptions } from "./useOrganizePlan";
import { useOrganizeRun, type OrganizeResult } from "./useOrganizeRun";

const text = zhCN.library.organize;

export type { OrganizeDestination, OrganizeFolder, OrganizeResult };

export interface OrganizeMenuAction { id: string; label: string; onClick: () => void }

/** LIB-B34..B61: the organize dialog, its run and its undo. The run belongs to
 *  the service: closing the dialog never stops it, the header popover carries
 *  its state, and every click shows its effect in the same frame (UX-01). */
// reuse-ignore: the organize entry point composing plan and run hooks for LibraryPage
export function useOrganize(port: LibraryPort, sessionId: string, options: UseOrganizePlanOptions) {
  const [dialogOpen, setDialogOpenState] = useState(false);
  const dialogOpenRef = useRef(dialogOpen);
  dialogOpenRef.current = dialogOpen;

  const plan = useOrganizePlan(port, sessionId, options);
  const runState = useOrganizeRun(port, sessionId, dialogOpenRef);

  const setDialogOpen = useCallback((next: boolean) => {
    dialogOpenRef.current = next;
    setDialogOpenState(next);
    if (!next) plan.cancelPendingPlan();
  }, [plan.cancelPendingPlan]);

  const confirmSources = useCallback(
    (picked: readonly OrganizeFolder[]) => plan.confirmSources(picked, () => setDialogOpen(true)),
    [plan.confirmSources, setDialogOpen],
  );

  // LIB-B61: only an active run or an unfinished undo blocks planning a new run.
  const openOrganize = useCallback(() => {
    const viewNow = organizeRunView(runState.runRef.current);
    if (organizeRunActive(viewNow) || viewNow === "undoStopped") {
      setDialogOpen(true);
      return;
    }
    if (plan.foldersRef.current.length === 0) {
      plan.setSourcePickerOpen(true);
      return;
    }
    setDialogOpen(true);
    plan.reloadCurrentPlan();
  }, [plan.foldersRef, plan.reloadCurrentPlan, plan.setSourcePickerOpen, runState.runRef, setDialogOpen]);

  /** UX-01: the running state stands in the same frame; a refusal rolls the
   *  dialog back open with the error in the page. */
  const start = useCallback(async () => {
    if (!plan.plan || !plan.planComplete || plan.selectedCount === 0) return;
    await runState.startRun(
      plan.plan,
      plan.selectedRowIds(),
      () => {
        plan.setDialogError("");
        setDialogOpen(false);
      },
      (message) => {
        setDialogOpen(true);
        plan.setDialogError(message);
      },
    );
  }, [plan.plan, plan.planComplete, plan.selectedCount, plan.selectedRowIds, plan.setDialogError, runState.startRun, setDialogOpen]);

  const { run, view, waiting, resumeAt, now, progress, serviceCanUndo } = runState;
  const active = organizeRunActive(view);
  const undo = organizeIsUndo(view);
  const canResume = organizeCanResume(run) && !active;
  const canContinueUndo = organizeCanContinueUndo(run) && !active;
  const canUndo = organizeCanUndo(run, serviceCanUndo, progress?.moved ?? 0);

  const menuActions: OrganizeMenuAction[] = [];
  if (canResume) menuActions.push({ id: "organize-resume", label: text.resume, onClick: () => void runState.resume() });
  if (canContinueUndo) menuActions.push({ id: "organize-continue-undo", label: text.resumeUndo, onClick: () => void runState.undoRun() });
  if (canUndo) menuActions.push({ id: "organize-undo", label: text.undo, onClick: () => void runState.undoRun() });

  const progressVisible = active || canResume || canContinueUndo;
  const progressLabel = active
    ? (undo ? text.undoing : text.running)
    : canContinueUndo ? text.undoStoppedLabel : organizeEndedIncomplete(run) ? text.incompleteLabel : text.stoppedLabel;
  const progressFailed = !active && run?.errorCode != null && run.errorCode !== "stopped";
  const movingName = active && !undo ? runState.currentName : null;
  const waitingClock = waiting && resumeAt !== null ? Math.max(0, resumeAt - now) : null;

  return {
    dialogOpen, setDialogOpen,
    sourcePickerOpen: plan.sourcePickerOpen, setSourcePickerOpen: plan.setSourcePickerOpen,
    destinationPickerOpen: plan.destinationPickerOpen, setDestinationPickerOpen: plan.setDestinationPickerOpen,
    folders: plan.folders, destination: plan.destination, allTogether: plan.allTogether, ownFolders: plan.ownFolders,
    plan: plan.plan, rows: plan.rows, groups: plan.groups, planState: plan.planState, planComplete: plan.planComplete,
    ticks: plan.ticks, selectedCount: plan.selectedCount,
    run, view, active, undo, waiting, waitingClock, progress, currentName: movingName,
    result: runState.result, error: runState.error, dialogError: plan.dialogError,
    popoverOpen: runState.popoverOpen, setPopoverOpen: runState.setPopoverOpen,
    stopping: runState.stopping, starting: runState.starting, resuming: runState.resuming, undoBusy: runState.undoBusy,
    canResume, canContinueUndo, canUndo, menuActions,
    progressVisible, progressLabel, progressFailed,
    openOrganize, confirmSources,
    confirmDestination: plan.confirmDestination,
    changeAllTogether: plan.changeAllTogether,
    changeOwnFolders: plan.changeOwnFolders,
    toggleRow: plan.toggleRow,
    start,
    stop: runState.stop,
    resume: runState.resume,
    undoRun: runState.undoRun,
    openResult: runState.openResult,
    dismissResult: runState.dismissResult,
    retryPlan: plan.reloadCurrentPlan,
  };
}

export type OrganizeModel = ReturnType<typeof useOrganize>;
