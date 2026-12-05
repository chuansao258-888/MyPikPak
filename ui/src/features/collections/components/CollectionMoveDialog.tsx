import { useState } from "react";
import { Button, Dialog } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";

export function CollectionMoveDialog({ tree, movingId, onClose, onMove }: { tree: CollectionNode[]; movingId: string; onClose: () => void; onMove: (parentId: string | null, beforeId: string | null) => Promise<void> }) {
  const [parentId, setParentId] = useState<string | null>(null);
  const [beforeId, setBeforeId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const descendants = new Set<string>();
  let changed = true;
  descendants.add(movingId);
  while (changed) { changed = false; for (const node of tree) if (node.parentId && descendants.has(node.parentId) && !descendants.has(node.collectionId)) { descendants.add(node.collectionId); changed = true; } }
  const eligible = tree.filter((node) => !descendants.has(node.collectionId));
  const submit = async () => { setBusy(true); try { await onMove(parentId, beforeId); onClose(); } finally { setBusy(false); } };
  return <Dialog open labelledBy="collection-move-title" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-move-title">移动到…</h2></header>
    <div className="mp-dialog-body mp-collection-move-form">
      <label>目标合集<select value={parentId ?? ""} onChange={(event) => { setParentId(event.target.value || null); setBeforeId(null); }}>
        <option value="">根目录</option>{eligible.map((node) => <option key={node.collectionId} value={node.collectionId}>{node.name}</option>)}
      </select></label>
      <label>位置<select value={beforeId ?? ""} onChange={(event) => setBeforeId(event.target.value || null)}>
        <option value="">末尾</option>{eligible.filter((node) => node.parentId === parentId).map((node) => <option key={node.collectionId} value={node.collectionId}>放在「{node.name}」之前</option>)}
      </select></label>
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>取消</Button><Button variant="primary" disabled={busy} onClick={() => void submit()}>移动</Button></footer>
  </Dialog>;
}
