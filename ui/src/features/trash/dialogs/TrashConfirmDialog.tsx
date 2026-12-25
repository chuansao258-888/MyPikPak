import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";
import type { ConfirmState } from "../state/types";

export interface TrashConfirmDialogProps {
  confirm: ConfirmState;
  onSubmit: () => void;
  onClose: () => void;
}

export function TrashConfirmDialog({ confirm, onSubmit, onClose }: TrashConfirmDialogProps) {
  const deleting = confirm.mode === "delete_selected";
  return (
    <ConfirmDialog
      open
      tier="destructive"
      className={`mp-confirm-dialog--${confirm.mode}`}
      title={deleting ? zhCN.trash.permanentDeleteConfirmTitle : zhCN.trash.emptyConfirmTitle}
      body={deleting ? zhCN.trash.permanentDeleteConfirmBody(confirm.count, confirm.name) : zhCN.trash.emptyConfirmBody(confirm.count)}
      confirmLabel={deleting ? zhCN.trash.confirmPermanentDeleteLabel : zhCN.trash.confirmEmptyLabel}
      cancelLabel={zhCN.files.cancelLabel}
      originElement={confirm.origin}
      onConfirm={onSubmit}
      onClose={onClose}
    />
  );
}
