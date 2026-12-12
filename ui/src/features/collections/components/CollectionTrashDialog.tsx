import { Button, Dialog } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

const t = zhCN.collections;

// CON-A-2 (CONS-R8): same verb as the menu/bottom-bar action; T4 confirm stays
// because this flow also removes the entries from every collection (CONS-R6).
export function CollectionTrashDialog({ open, count, onClose, onConfirm }: { open: boolean; count: number; onClose: () => void; onConfirm: () => void }) {
  return <Dialog open={open} className="mp-dialog-panel--alert" labelledBy="collection-trash-title" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-trash-title">{t.trashDialogTitle}</h2></header>
    <div className="mp-dialog-body"><p className="mp-dialog-desc">{t.trashDialogBody(count)}</p></div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>{t.cancel}</Button><Button variant="secondary" className="mp-btn--danger-tint" onClick={onConfirm}>{t.trashDialogConfirm}</Button></footer>
  </Dialog>;
}
