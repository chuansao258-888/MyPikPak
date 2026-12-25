import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";
import type { DeleteConfirmState } from "../hooks/useHistory";

export interface HistoryDeleteDialogProps {
  confirm: DeleteConfirmState | null;
  onCancel: () => void;
  onConfirm: () => void;
}

/** TOP-PR-7: the selected-rows confirm carries no token — count = selected rows. */
export function HistoryDeleteDialog({ confirm, onCancel, onConfirm }: HistoryDeleteDialogProps) {
  if (!confirm) return null;

  return (
    <ConfirmDialog
      open
      tier="destructive"
      title={zhCN.history.deleteConfirmTitle(confirm.entryIds.length)}
      body={confirm.entryName ? zhCN.history.clearItemConfirmBody(confirm.entryName) : zhCN.history.deleteConfirmDesc}
      className="mp-history-delete-dialog"
      confirmLabel={zhCN.history.deleteConfirm}
      cancelLabel={zhCN.history.clearCancel}
      pending={confirm.submitting}
      closeDisabled={confirm.submitting}
      originElement={confirm.origin}
      onConfirm={onConfirm}
      onClose={onCancel}
    />
  );
}
