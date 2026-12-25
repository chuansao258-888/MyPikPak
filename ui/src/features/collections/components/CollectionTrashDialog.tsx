import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

// CON-A-2 (CONS-R8): same verb as the menu/bottom-bar action; T4 confirm stays
// because this flow also removes the entries from every collection (CONS-R6).
export function CollectionTrashDialog({ hostedInLibrary = false, open, count, onClose, onConfirm }: { hostedInLibrary?: boolean; open: boolean; count: number; onClose: () => void; onConfirm: () => void }) {
  const t = collectionsCopy(hostedInLibrary);
  return <ConfirmDialog open={open} tier="destructive"
    title={t.trashDialogTitle}
    body={t.trashDialogBody(count)}
    confirmLabel={t.trashDialogConfirm}
    cancelLabel={t.cancel}
    onConfirm={onConfirm}
    onClose={onClose}
  />;
}
