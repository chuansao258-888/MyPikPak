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
  // CON-P-5 (CONS-R8): a single-item removal speaks the 删除记录 verb with object +
  // count; only the page-level clear-all keeps 「清除播放历史」 (different scope).
  const isItem = confirm.scope.kind === "item";
  const titleText = isItem ? zhCN.history.deleteConfirmTitle(count) : zhCN.history.clearDialogTitle;
  const bodyText = confirm.scope.kind === "item"
    ? zhCN.history.clearItemConfirmBody(confirm.entryName ?? confirm.scope.entryId)
    : zhCN.history.clearAllConfirmBody(count);
  const confirmLabel = isItem ? zhCN.history.deleteConfirm : zhCN.history.clearConfirm;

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
        <h2 id={titleId}>{titleText}</h2>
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
          variant="secondary"
          className="mp-btn--danger-tint"
          disabled={confirm.loadingToken || confirm.submitting || !confirm.token}
          onClick={onConfirm}
        >
          {confirmLabel}
        </Button>
      </div>
    </Dialog>
  );
}
