import { useState } from "react";
import { Button, Dialog, InlineNotice, Select } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";
import { resolveMessage } from "../../../locales/zh-CN";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

function moveError(caught: unknown, fallback: string): string {
  const key = caught && typeof caught === "object" && "messageKey" in caught
    && typeof (caught as { messageKey?: unknown }).messageKey === "string"
    ? (caught as { messageKey: string }).messageKey
    : null;
  return key ? resolveMessage(key, fallback) : fallback;
}

export function CollectionMoveDialog({ hostedInLibrary = false, tree, movingId, onClose, onMove }: { hostedInLibrary?: boolean; tree: CollectionNode[]; movingId: string; onClose: () => void; onMove: (parentId: string | null, beforeId: string | null) => Promise<void> }) {
  const t = collectionsCopy(hostedInLibrary);
  const [parentId, setParentId] = useState<string | null>(null);
  const [beforeId, setBeforeId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const descendants = new Set<string>();
  let changed = true;
  descendants.add(movingId);
  while (changed) { changed = false; for (const node of tree) if (node.parentId && descendants.has(node.parentId) && !descendants.has(node.collectionId)) { descendants.add(node.collectionId); changed = true; } }
  const eligible = tree.filter((node) => !descendants.has(node.collectionId));
  const submit = async () => {
    setError(null);
    setBusy(true);
    try {
      await onMove(parentId, beforeId);
      onClose();
    } catch (caught) {
      setError(moveError(caught, t.moveFailedRetry));
    } finally {
      setBusy(false);
    }
  };
  return <Dialog open labelledBy="collection-move-title" className="mp-collection-move-dialog" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-move-title">{t.moveTitle}</h2></header>
    <div className="mp-dialog-body mp-collection-move-form">
      <div className="mp-collection-move-field">
        <label htmlFor="collection-move-parent">{t.targetCollection}</label>
        <Select id="collection-move-parent" value={parentId ?? ""} onChange={(value) => { setParentId(value || null); setBeforeId(null); setError(null); }}>
          <option value="">{t.rootFolder}</option>{eligible.map((node) => <option key={node.collectionId} value={node.collectionId}>{node.name}</option>)}
        </Select>
      </div>
      <div className="mp-collection-move-field">
        <label htmlFor="collection-move-position">{t.position}</label>
        <Select id="collection-move-position" value={beforeId ?? ""} onChange={(value) => { setBeforeId(value || null); setError(null); }}>
          <option value="">{t.endOption}</option>{eligible.filter((node) => node.parentId === parentId).map((node) => <option key={node.collectionId} value={node.collectionId}>{t.beforeNode(node.name)}</option>)}
        </Select>
      </div>
      {error ? <InlineNotice tone="error" message={error} /> : null}
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>{t.cancel}</Button><Button data-dialog-confirm variant="primary" pending={busy} onClick={() => void submit()}>{t.moveConfirm}</Button></footer>
  </Dialog>;
}
