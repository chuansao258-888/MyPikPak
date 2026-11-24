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
      className={`mp-confirm-dialog mp-confirm-dialog--${confirm.mode}`}
      originElement={confirm.origin}
      onClose={onClose}
    >
      <header className="mp-dialog-header">
        <h2 id="trash-confirm-title">
          {confirm.mode === "delete_selected"
            ? zhCN.trash.permanentDeleteConfirmTitle
            : zhCN.trash.emptyConfirmTitle}
        </h2>
      </header>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">
          {confirm.mode === "delete_selected"
            ? zhCN.trash.permanentDeleteConfirmBody(confirm.count)
            : zhCN.trash.emptyConfirmBody(confirm.count)}
        </p>
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel>
          {zhCN.files.cancelLabel}
        </Button>
        <Button variant="primary" className="mp-btn-danger-solid" onClick={onSubmit}>
          {confirm.mode === "delete_selected"
            ? zhCN.trash.confirmPermanentDeleteLabel
            : zhCN.trash.confirmEmptyLabel}
        </Button>
      </footer>
    </Dialog>
  );
}
