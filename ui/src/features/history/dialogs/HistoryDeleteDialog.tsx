import { useId } from "react";
import { Button, Dialog } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DeleteConfirmState } from "../hooks/useHistory";

export interface HistoryDeleteDialogProps {
  confirm: DeleteConfirmState | null;
  onCancel: () => void;
  onConfirm: () => void;
}

/** TOP-PR-7: the selected-rows confirm carries no token — count = selected rows. */
export function HistoryDeleteDialog({ confirm, onCancel, onConfirm }: HistoryDeleteDialogProps) {
  const titleId = useId();
  if (!confirm) return null;

  return (
    <Dialog
      open
      labelledBy={titleId}
      className="mp-history-delete-dialog mp-dialog-panel--alert"
      originElement={confirm.origin}
      closeDisabled={confirm.submitting}
      onClose={onCancel}
    >
      <div className="mp-dialog-header">
        <h2 id={titleId}>{zhCN.history.deleteConfirmTitle(confirm.entryIds.length)}</h2>
      </div>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">{zhCN.history.deleteConfirmDesc}</p>
      </div>
      <div className="mp-dialog-footer">
        <Button variant="secondary" disabled={confirm.submitting} onClick={onCancel}>
          {zhCN.history.clearCancel}
        </Button>
        {/* CONS-R13: 删除记录 confirm is a danger-tint secondary, not solid red. */}
        <Button variant="secondary" className="mp-btn--danger-tint" disabled={confirm.submitting} onClick={onConfirm}>
          {zhCN.history.deleteConfirm}
        </Button>
      </div>
    </Dialog>
  );
}
