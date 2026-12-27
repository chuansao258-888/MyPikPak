import { ActionButton, Icon, IconButton, type IconName, type SelectionAction } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { transferRowActionIds, type TransferRowActionId } from "../state/rowActions";
import type { TransferTask } from "../state/types";

export interface TransferRowHandlers {
  onRetryPending: (requestId: string) => void;
  onControl: (transferId: string, action: "pause" | "resume" | "retry") => void;
  onReconcile?: (transferId: string) => void;
  onReselect?: (task: TransferTask) => void;
  onReveal?: (task: TransferTask) => void;
  onDelete: (task: TransferTask) => void;
}

const ICONS: Record<TransferRowActionId, IconName> = {
  "retry-pending": "retry", pause: "pause", resume: "play", retry: "retry",
  reconcile: "refresh", reselect: "refresh", reveal: "folder-open", delete: "trash",
};

/** The row and its context menu share the same actions. */
// reuse-ignore: the actions of one transfer row, typed as SelectionAction for the shared menu
export function transferRowActions(task: TransferTask, queue: { upload: boolean; canRun: boolean }, handlers: TransferRowHandlers): SelectionAction[][] {
  const { transferId } = task;
  const entries: Record<TransferRowActionId, Pick<SelectionAction, "label" | "onSelect" | "tone" | "disabled">> = {
    "retry-pending": {
      label: zhCN.transfers.retry, onSelect: () => { if (task.pendingRequestId) handlers.onRetryPending(task.pendingRequestId); },
    },
    pause: { label: zhCN.transfers.pause, disabled: task.state === "pausing", onSelect: () => handlers.onControl(transferId, "pause") },
    resume: { label: zhCN.transfers.resume, onSelect: () => handlers.onControl(transferId, "resume") },
    retry: { label: zhCN.transfers.retry, onSelect: () => handlers.onControl(transferId, "retry") },
    reconcile: { label: zhCN.uploads.reconcile, onSelect: () => handlers.onReconcile?.(transferId) },
    reselect: { label: zhCN.uploads.reselect, onSelect: () => handlers.onReselect?.(task) },
    reveal: { label: zhCN.uploads.openFolder, onSelect: () => handlers.onReveal?.(task) },
    delete: { label: queue.upload ? zhCN.uploads.remove : zhCN.transfers.remove, tone: "danger", onSelect: () => handlers.onDelete(task) },
  };
  const scope = { ...queue, canReconcile: Boolean(handlers.onReconcile), canReselect: Boolean(handlers.onReselect) };
  const actions = transferRowActionIds(task, scope).filter((id) => id !== "reveal" || Boolean(handlers.onReveal)).map((id) => ({ id, icon: <Icon name={ICONS[id]} />, ...entries[id] }));
  return [actions.filter((action) => action.id !== "delete"), actions.filter((action) => action.id === "delete")];
}

/** TRF-R2: what still runs or waits is called off, what has ended is removed. */
const isFinished = (task: TransferTask) => task.state === "completed" || task.state === "failed";

const ICON_ONLY: readonly string[] = ["pause", "reconcile"] satisfies TransferRowActionId[];

/** The buttons inside the row use the same actions as the context menu. */
// reuse-ignore: inline buttons of one row, not a bar for a selection
export function TransferRowButtons({ task, actions }: {
  task: TransferTask;
  actions: readonly SelectionAction[];
}) {
  return (
    <>
      {actions.map((action) => (ICON_ONLY.includes(action.id) || action.id === "delete") ? (
        <IconButton key={action.id} size="sm" label={`${action.label} ${task.name}`}
          disabled={action.disabled} tone={action.id === "delete" ? "danger" : undefined} onClick={action.onSelect}>
          <Icon name={action.id === "delete" && !isFinished(task) ? "x" : ICONS[action.id as TransferRowActionId]} size={16} />
        </IconButton>
      ) : (
        <ActionButton key={action.id} intent="link" className="mp-task-btn mp-task-btn--primary" onClick={action.onSelect}>
          {action.id === "reselect" ? null : <Icon name={ICONS[action.id as TransferRowActionId]} size={14} />}
          <span>{action.label}</span>
        </ActionButton>
      ))}
    </>
  );
}
