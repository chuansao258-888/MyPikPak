import { useEffect, useRef, useState } from "react";
import type { CollectionDeletePreview, CollectionNode, CollectionsPort, DeletedCollectionSnapshot } from "../../../domain/collections";
import { collectionsCopy } from "../../../locales/zh-CN/collections";

export interface CollectionDeletePrompt {
  node: { collectionId: string; name: string };
  preview: CollectionDeletePreview;
  resolve: () => void;
  reject: (error: Error) => void;
}

interface Options {
  hostedInLibrary?: boolean;
  port: CollectionsPort;
  sessionId: string;
  accountLabel?: string;
  tree: CollectionNode[];
  activeId: string | null;
  setActiveId: (id: string | null) => void;
  refreshTree: () => Promise<void>;
  setSelected: (ids: string[]) => void;
  setError: (message: string) => void;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
}

// reuse-ignore: hook that calls CollectionsPort; the match is its own parameter type
export function useCollectionDeletion({
  hostedInLibrary = false,
  port,
  sessionId,
  accountLabel,
  tree,
  activeId,
  setActiveId,
  refreshTree,
  setSelected,
  setError,
  onPublishFeedback,
}: Options) {
  const t = collectionsCopy(hostedInLibrary);
  const [deletePrompt, setDeletePrompt] = useState<CollectionDeletePrompt | null>(null);
  const undoSnapshot = useRef<DeletedCollectionSnapshot | null>(null);
  useEffect(() => { undoSnapshot.current = null; }, [sessionId, accountLabel]);
  const publishDeleteUndo = (snapshot: DeletedCollectionSnapshot) => {
    undoSnapshot.current = snapshot;
    onPublishFeedback(t.deleteUndone, "check", { label: t.undo, onClick: () => {
      const current = undoSnapshot.current; undoSnapshot.current = null; if (!current) return;
      void port.restore({ expectedSessionId: sessionId, snapshot: current }).then(() => refreshTree()).catch((error: unknown) => {
        const code = (error as { code?: string })?.code;
        onPublishFeedback(code?.includes("invalid_input") ? t.undoParentDeleted : t.undoFailed, "alert");
      });
    } }, () => { if (undoSnapshot.current === snapshot) undoSnapshot.current = null; });
  };
  const performDelete = async (collectionId: string) => {
    const snapshot = await port.delete({ expectedSessionId: sessionId, collectionId });
    const activeDeleted = activeId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === activeId);
    if (activeDeleted) { setActiveId(null); setSelected([]); }
    await refreshTree();
    publishDeleteUndo(snapshot);
  };
  const deleteCollection = (collectionId: string) => new Promise<void>((resolve, reject) => {
    const node = tree.find((item) => item.collectionId === collectionId);
    if (!node) { reject(new Error("missing collection")); return; }
    void port.deletePreview({ expectedSessionId: sessionId, collectionId }).then(async (preview) => {
      if (preview.descendants === 0 && preview.distinctItems === 0) {
        await performDelete(collectionId);
        resolve();
        return;
      }
      setDeletePrompt({ node, preview, resolve, reject });
    }).catch((error: unknown) => { setError(t.deleteFailed); reject(error instanceof Error ? error : new Error("delete failed")); });
  });
  const confirmCollectionDelete = async () => {
    const pending = deletePrompt; if (!pending) return;
    try {
      await performDelete(pending.node.collectionId);
      setDeletePrompt(null); pending.resolve();
    } catch { setError(t.deleteFailed); setDeletePrompt(null); pending.reject(new Error("delete failed")); }
  };
  return { deletePrompt, setDeletePrompt, publishDeleteUndo, deleteCollection, confirmCollectionDelete };
}
