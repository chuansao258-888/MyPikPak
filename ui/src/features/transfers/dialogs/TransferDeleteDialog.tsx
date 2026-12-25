import { useRef, useState } from "react";
import { Checkbox, Icon } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { Truncate } from "../../../components/Truncate";
import { zhCN } from "../../../locales/zh-CN";
import { partitionByActivity } from "../state/reducer";
import { transferStateLabel } from "../state/format";
import type { TransferTask } from "../state/types";

export interface TransferDeleteDialogProps {
  tasks: TransferTask[];
  /** CON-P-2 (CONS-R7): the page owns the optimistic projection, the port calls, the
   * rollback and the notice. Confirming hands the choice here and closes in the same
   * frame — the dialog never waits on the backend. */
  onExecute: (tasks: TransferTask[], deleteLocalFiles: boolean) => void;
  onClose: () => void;
  /** §2.5: upload-branch shared Dialog origin; the download branch keeps its native restore target. */
  originElement?: HTMLElement | null;
}

export function TransferDeleteDialog({
  tasks,
  onExecute,
  onClose,
  originElement,
}: TransferDeleteDialogProps) {
  const closing = useRef(false);
  const uploadOnly = tasks.every((task) => task.queueKind === "upload");
  const [deleteFiles, setDeleteFiles] = useState(false);

  const { active, terminal } = partitionByActivity(tasks);
  const mode = terminal.length === 0 ? "cancel" : active.length === 0 ? "remove" : "mixed";

  const handleConfirm = () => {
    // CONS-R7: a repeat click while the command is in flight is ignored; CONS-R6 keeps this
    // on the same executeDelete the bar uses.
    if (closing.current) return;
    closing.current = true;
    onExecute(tasks, deleteFiles);
    onClose();
  };

  const single = tasks.length === 1 ? tasks[0] : null;
  const title = uploadOnly ? zhCN.uploads.removeTitle : mode === "cancel"
    ? zhCN.transfers.cancelDialog.title
    : mode === "remove"
      ? zhCN.transfers.removeDialog.title
      : zhCN.transfers.removeDialog.mixedTitle;
  const desc = uploadOnly
    ? `${zhCN.uploads.removeDescription} ${zhCN.uploads.removeSafety}`
    : mode === "cancel"
    ? single
      ? zhCN.transfers.cancelDialog.descOne(single.name)
      : zhCN.transfers.cancelDialog.descMany(tasks.length)
    : mode === "remove"
      ? zhCN.transfers.removeDialog.desc
      : zhCN.transfers.removeDialog.mixedDesc(active.length, terminal.length);
  const confirmLabel = uploadOnly ? zhCN.uploads.remove : mode === "cancel"
    ? single ? zhCN.transfers.cancelDialog.confirmOne : zhCN.transfers.cancelDialog.confirmMany
    : deleteFiles
      ? zhCN.transfers.removeDialog.removeAndFiles
      : zhCN.transfers.removeDialog.removeOnly;
  const cancelLabel = mode === "cancel" ? zhCN.transfers.cancelDialog.keep : zhCN.transfers.removeDialog.cancel;
  const renderDeleteFilesOption = () => {
    if (uploadOnly || mode === "cancel") {
      return null;
    }
    return (
      <Checkbox
        checked={deleteFiles}
        onChange={setDeleteFiles}
        label={zhCN.transfers.removeDialog.deleteFiles}
      />
    );
  };

  return (
    <ConfirmDialog
      open
      tier="destructive"
      title={title}
      className="mp-delete-dialog"
      confirmLabel={confirmLabel}
      cancelLabel={cancelLabel}
      originElement={originElement}
      onConfirm={handleConfirm}
      onClose={onClose}
    >
      <div className="mp-delete-body">
        <p className="mp-delete-desc">{desc}</p>
        <ul className="mp-delete-items">
          {tasks.map((task) => (
            <li key={task.transferId} className="mp-delete-item">
              <span className={`mp-task-tile mp-tile-${task.category}`} aria-hidden="true">
                <Icon name={task.category} size={16} />
              </span>
              <Truncate className="mp-delete-item-name" text={task.name} />
              <span className="mp-delete-item-state">{transferStateLabel(task)}</span>
            </li>
          ))}
        </ul>
        {renderDeleteFilesOption()}
      </div>
    </ConfirmDialog>
  );
}
