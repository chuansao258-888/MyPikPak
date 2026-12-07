import { Button, Dialog } from "../../../components";
import type { CollectionDeletePreview } from "../../../domain/collections";

export function CollectionDeleteDialog({ name, preview, onCancel, onConfirm }: { name: string; preview: CollectionDeletePreview; onCancel: () => void; onConfirm: () => void }) {
  const body = `${preview.descendants > 0 ? `包含 ${preview.descendants} 个子合集、` : "包含 "}${preview.distinctItems} 个项目，云盘文件不受影响`;
  return <Dialog open className="mp-dialog-panel--alert" labelledBy="collection-delete-title" onClose={onCancel}>
    <header className="mp-dialog-header"><h2 id="collection-delete-title">删除合集“{name}”？</h2></header>
    <div className="mp-dialog-body"><p className="mp-dialog-desc">{body}</p></div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onCancel}>取消</Button><Button variant="secondary" className="mp-btn--danger-tint" onClick={onConfirm}>删除合集</Button></footer>
  </Dialog>;
}
