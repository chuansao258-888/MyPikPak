import { Button, Dialog } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ConfirmState } from "../state/types";

export interface TrashConfirmDialogProps {
  confirm: ConfirmState;
  onSubmit: () => void;
  onClose: () => void;
}

export function TrashConfirmDialog({ confirm, onSubmit, onClose }: TrashConfirmDialogProps) {
  return (
    <Dialog
      open
      labelledBy="trash-confirm-title"
      title={<h2 id="trash-confirm-title">
        {confirm.mode === "delete_selected" ? zhCN.trash.permanentDeleteConfirmTitle : zhCN.trash.emptyConfirmTitle}
      </h2>}
      footer={<>
        <Button variant="secondary" data-dialog-cancel>{zhCN.files.cancelLabel}</Button>
        {/* CONS-R13: 永久删除 / 清空回收站 confirm is a danger-tint secondary. */}
        <Button variant="secondary" className="mp-btn--danger-tint" onClick={onSubmit}>
          {confirm.mode === "delete_selected" ? zhCN.trash.confirmPermanentDeleteLabel : zhCN.trash.confirmEmptyLabel}
        </Button>
      </>}
      className={`mp-confirm-dialog mp-confirm-dialog--${confirm.mode} mp-dialog-panel--alert`}
      originElement={confirm.origin}
      onClose={onClose}
    >
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">
          {confirm.mode === "delete_selected"
            ? zhCN.trash.permanentDeleteConfirmBody(confirm.count)
            : zhCN.trash.emptyConfirmBody(confirm.count)}
        </p>
      </div>
    </Dialog>
  );
}
