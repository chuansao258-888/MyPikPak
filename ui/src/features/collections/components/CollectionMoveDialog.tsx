import { useRef, useState } from "react";
import { Button, Dialog, Select } from "../../../components";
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

export function CollectionMoveDialog({
  hostedInLibrary = false,
  tree,
  movingId,
  onClose,
  onMove,
  onError,
}: {
  hostedInLibrary?: boolean;
  tree: CollectionNode[];
  movingId: string;
  onClose: () => void;
  onMove: (parentId: string | null, beforeId: string | null) => Promise<void>;
  onError?: (message: string) => void;
}) {
  const t = collectionsCopy(hostedInLibrary);
  const [parentId, setParentId] = useState<string | null>(null);
  const [beforeId, setBeforeId] = useState<string | null>(null);
  // LC-128 R4: block a synchronous second press before React unmounts the dialog.
  const submittedRef = useRef(false);
  const descendants = new Set<string>();
  let changed = true;
  descendants.add(movingId);
  while (changed) { changed = false; for (const node of tree) if (node.parentId && descendants.has(node.parentId) && !descendants.has(node.collectionId)) { descendants.add(node.collectionId); changed = true; } }
  const eligible = tree.filter((node) => !descendants.has(node.collectionId));
  const submit = () => {
    if (submittedRef.current) return;
    submittedRef.current = true;
    const targetParent = parentId;
    const targetBefore = beforeId;
    onClose();
    void onMove(targetParent, targetBefore).catch((caught) => {
      onError?.(moveError(caught, t.moveFailedRetry));
    });
  };
  return <Dialog open labelledBy="collection-move-title" className="mp-collection-move-dialog" onClose={onClose}>
    <header className="mp-dialog-header"><h2 id="collection-move-title">{t.moveTitle}</h2></header>
    <div className="mp-dialog-body mp-collection-move-form">
      <div className="mp-collection-move-field">
        <label htmlFor="collection-move-parent">{t.targetCollection}</label>
        <Select id="collection-move-parent" value={parentId ?? ""} onChange={(value) => { setParentId(value || null); setBeforeId(null); }}>
          <option value="">{t.rootFolder}</option>{eligible.map((node) => <option key={node.collectionId} value={node.collectionId}>{node.name}</option>)}
        </Select>
      </div>
      <div className="mp-collection-move-field">
        <label htmlFor="collection-move-position">{t.position}</label>
        <Select id="collection-move-position" value={beforeId ?? ""} onChange={(value) => { setBeforeId(value || null); }}>
          <option value="">{t.endOption}</option>{eligible.filter((node) => node.parentId === parentId).map((node) => <option key={node.collectionId} value={node.collectionId}>{t.beforeNode(node.name)}</option>)}
        </Select>
      </div>
    </div>
    <footer className="mp-dialog-footer"><Button variant="secondary" onClick={onClose}>{t.cancel}</Button><Button data-dialog-confirm variant="primary" onClick={submit}>{t.moveConfirm}</Button></footer>
  </Dialog>;
}
