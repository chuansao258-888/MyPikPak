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
  const promptRef = useRef<CollectionDeletePrompt | null>(null);
  promptRef.current = deletePrompt;
  const submittingPromptRef = useRef<CollectionDeletePrompt | null>(null);
  const activeIdRef = useRef(activeId);
  activeIdRef.current = activeId;
  const undoSnapshot = useRef<DeletedCollectionSnapshot | null>(null);
  useEffect(() => {
    undoSnapshot.current = null;
    return () => {
      // LC-128 R3: leaving the page/session settles an open delete prompt promise.
      const open = promptRef.current;
      if (open && submittingPromptRef.current !== open) {
        promptRef.current = null;
        open.reject(new Error("cancelled"));
      }
    };
  }, [sessionId, accountLabel]);
  useEffect(() => () => {
    // LC-128 R3: switching collections settles an open delete prompt promise.
    const open = promptRef.current;
    if (open && submittingPromptRef.current !== open) {
      promptRef.current = null;
      setDeletePrompt(null);
      open.reject(new Error("cancelled"));
    }
  }, [activeId]);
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
    const currentActiveId = activeIdRef.current;
    const activeDeleted = currentActiveId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === currentActiveId);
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
    const pending = promptRef.current;
    if (!pending || submittingPromptRef.current === pending) return;
    submittingPromptRef.current = pending;
    // LC-128 R3: close in the frame of the press; tree/undo follow the answer.
    promptRef.current = null;
    setDeletePrompt(null);
    try {
      await performDelete(pending.node.collectionId);
      pending.resolve();
    } catch {
      setError(t.deleteFailed);
      pending.reject(new Error("delete failed"));
    } finally {
      if (submittingPromptRef.current === pending) submittingPromptRef.current = null;
    }
  };
  return { deletePrompt, setDeletePrompt, publishDeleteUndo, deleteCollection, confirmCollectionDelete };
}
