import { Button, Dialog } from "../../../components";

export function CollectionTrashDialog({ open, count, onClose, onConfirm }: { open: boolean; count: number; onClose: () => void; onConfirm: () => void }) {
  return <Dialog open={open} className="mp-dialog-panel--alert" labelledBy="collection-trash-title" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-trash-title">将云盘原文件移入回收站并从所有合集移除？</h2></header>
    <div className="mp-dialog-body"><p className="mp-dialog-desc">将 {count} 个项目移入回收站，并从所有合集中移除。</p></div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>取消</Button><Button variant="secondary" className="mp-btn--danger-tint" onClick={onConfirm}>移入回收站</Button></footer>
  </Dialog>;
}
