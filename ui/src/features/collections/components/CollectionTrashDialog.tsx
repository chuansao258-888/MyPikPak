import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.collections;

// CON-A-2 (CONS-R8): same verb as the menu/bottom-bar action; T4 confirm stays
// because this flow also removes the entries from every collection (CONS-R6).
export function CollectionTrashDialog({ open, count, onClose, onConfirm }: { open: boolean; count: number; onClose: () => void; onConfirm: () => void }) {
  return <ConfirmDialog open={open} tier="destructive"
    title={t.trashDialogTitle}
    body={t.trashDialogBody(count)}
    confirmLabel={t.trashDialogConfirm}
    cancelLabel={t.cancel}
    onConfirm={onConfirm}
    onClose={onClose}
  />;
}
