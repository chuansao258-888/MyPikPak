import { InlineNotice } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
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
    <ConfirmDialog
      open
      tier="destructive"
      title={titleText}
      body={bodyText}
      className="mp-history-clear-dialog"
      confirmLabel={confirmLabel}
      cancelLabel={zhCN.history.clearCancel}
      confirmDisabled={confirm.loadingToken || confirm.submitting || !confirm.token}
      pending={confirm.submitting}
      closeDisabled={confirm.submitting}
      originElement={confirm.origin}
      onConfirm={onConfirm}
      onClose={onCancel}
    >
      {confirm.notice ? (
        <div className="mp-history-dialog-notice">
          <InlineNotice tone="warning" message={confirm.notice} />
        </div>
      ) : undefined}
    </ConfirmDialog>
  );
}
