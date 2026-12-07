import { useId } from "react";
import { Button, Dialog, InlineNotice } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ClearConfirmState } from "../hooks/useHistory";

export interface HistoryClearDialogProps {
  confirm: ClearConfirmState | null;
  onCancel: () => void;
  onConfirm: () => void;
}

export function HistoryClearDialog({
  confirm,
  onCancel,
  onConfirm,
}: HistoryClearDialogProps) {
  const titleId = useId();
  if (!confirm) return null;

  const count = confirm.affectedCount ?? (confirm.scope.kind === "item" ? 1 : 0);
  const bodyText =
    confirm.scope.kind === "all"
      ? zhCN.history.clearAllConfirmBody(count)
      : zhCN.history.clearItemConfirmBody(confirm.entryName ?? confirm.scope.entryId);

  return (
    <Dialog
      open
      labelledBy={titleId}
      className="mp-history-clear-dialog mp-dialog-panel--alert"
      originElement={confirm.origin}
      closeDisabled={confirm.submitting}
      onClose={onCancel}
    >
      <div className="mp-dialog-header">
        <h2 id={titleId}>{zhCN.history.clearDialogTitle}</h2>
      </div>
      <div className="mp-dialog-body">
        <p className="mp-dialog-desc">{bodyText}</p>
        {confirm.notice ? (
          <div className="mp-history-dialog-notice">
            <InlineNotice tone="warning" message={confirm.notice} />
          </div>
        ) : null}
      </div>
      <div className="mp-dialog-footer">
        <Button
          variant="secondary"
          disabled={confirm.submitting}
          onClick={onCancel}
        >
          {zhCN.history.clearCancel}
        </Button>
        <Button
          variant="primary"
          className="mp-btn-danger-solid"
          disabled={confirm.loadingToken || confirm.submitting || !confirm.token}
          onClick={onConfirm}
        >
          {zhCN.history.clearConfirm}
        </Button>
      </div>
    </Dialog>
  );
}
