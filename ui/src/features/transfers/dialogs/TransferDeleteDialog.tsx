import { useEffect, useRef, useState } from "react";
import { Button, Checkbox, Icon } from "../../../components";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../../components/motion";
import { zhCN } from "../../../locales/zh-CN";
import { partitionByActivity } from "../state/reducer";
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
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const restoreTarget = useRef<HTMLElement | null>(null);
  const outsidePointerDown = useRef(false);
  const closing = useRef(false);
  const uploadOnly = tasks.every((task) => task.queueKind === "upload");
  const [deleteFiles, setDeleteFiles] = useState(false);

  useEffect(() => {
    const node = dialog.current;
    restoreTarget.current = originElement ?? (document.activeElement instanceof HTMLElement ? document.activeElement : null);
    openNativeDialogAnimated(node, closeButton.current);
    return () => {
      node?.close?.();
      if (restoreTarget.current?.isConnected) restoreTarget.current.focus({ preventScroll: true });
    };
  }, [uploadOnly]);

  const { active, terminal } = partitionByActivity(tasks);
  const mode = terminal.length === 0 ? "cancel" : active.length === 0 ? "remove" : "mixed";

  const closeAfterSuccess = () => {
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, onClose);
  };

  const handleConfirm = () => {
    // CONS-R7: a repeat click while the command is in flight is ignored (the dialog is
    // already closing); CONS-R6 keeps this on the same executeDelete the bar uses.
    if (closing.current) return;
    onExecute(tasks, deleteFiles);
    closeAfterSuccess();
  };

  const requestNativeClose = () => {
    if (closing.current) return;
    closing.current = true;
    closeNativeDialogAnimated(dialog.current, restoreTarget.current, onClose);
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
    <dialog ref={dialog} className="mp-dialog mp-glass mp-delete-dialog" aria-labelledby="transfer-delete-title"
      onCancel={(event) => { event.preventDefault(); requestNativeClose(); }}
      onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); requestNativeClose(); } }}
      onPointerDown={(event) => {
        const rect = content.current?.getBoundingClientRect();
        outsidePointerDown.current = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
      }}
      onPointerUp={(event) => {
        const rect = content.current?.getBoundingClientRect();
        const outside = event.button === 0 && Boolean(rect) &&
          (event.clientX < rect!.left || event.clientX > rect!.right || event.clientY < rect!.top || event.clientY > rect!.bottom);
        if (outsidePointerDown.current && outside) requestNativeClose();
        outsidePointerDown.current = false;
      }} onPointerCancel={() => { outsidePointerDown.current = false; }}>
      <div ref={content} className="mp-dialog-surface">
        <header className="mp-dialog-header mp-dialog-header--slots">
          <h2 id="transfer-delete-title">{title}</h2>
          <button ref={closeButton} type="button" aria-label="关闭" className="mp-detail-close" onClick={requestNativeClose}>×</button>
        </header>
        <div className="mp-dialog-body mp-delete-body">
          <p className="mp-delete-desc">{desc}</p>
          <ul className="mp-delete-items">
            {tasks.map((task) => (
              <li key={task.transferId} className="mp-delete-item">
                <span className={`mp-task-tile mp-tile-${task.category}`} aria-hidden="true">
                  <Icon name={task.category} size={16} />
                </span>
                <span className="mp-delete-item-name" title={task.name}>{task.name}</span>
                <span className="mp-delete-item-state">{zhCN.transfers.state[task.state]}</span>
              </li>
            ))}
          </ul>
          {renderDeleteFilesOption()}
        </div>
        <footer className="mp-dialog-footer">
          <Button variant="secondary" onClick={requestNativeClose}>
            {mode === "cancel" ? zhCN.transfers.cancelDialog.keep : zhCN.transfers.removeDialog.cancel}
          </Button>
          {/* CONS-R13: 取消/删除传输任务 confirm is a danger-tint secondary. */}
          <Button variant="secondary" className="mp-btn--danger-tint" onClick={handleConfirm}>{confirmLabel}</Button>
        </footer>
      </div>
    </dialog>
  );
}
