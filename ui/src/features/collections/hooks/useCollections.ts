import { useCallback, useEffect, useState } from "react";
import type { CollectionItem, CollectionNode, CollectionsPort } from "../../../domain/collections";

export function useCollections(port: CollectionsPort, sessionId: string) {
  const [tree, setTree] = useState<CollectionNode[]>([]);
  const [items, setItems] = useState<CollectionItem[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const storageKey = `mypikpak.collections.expanded:${sessionId}`;
  const [expanded, setExpanded] = useState<string[]>(() => {
    try { return JSON.parse(localStorage.getItem(storageKey) ?? "[]") as string[]; } catch { return []; }
  });

  useEffect(() => {
    try { localStorage.setItem(storageKey, JSON.stringify(expanded)); } catch { /* Storage may be unavailable. */ }
  }, [storageKey, expanded]);

  const refreshTree = useCallback(async () => {
    setTree(await port.listTree({ expectedSessionId: sessionId }));
  }, [port, sessionId]);
  const refreshItems = useCallback(async () => {
    if (!activeId) { setItems([]); return; }
    setItems(await port.listItems({ expectedSessionId: sessionId, collectionId: activeId }));
  }, [port, sessionId, activeId]);
  useEffect(() => { void refreshTree().catch(setError); }, [refreshTree]);
  useEffect(() => { void refreshItems().catch(setError); }, [refreshItems]);

  const create = async (name: string, parentId: string | null) => {
    const node = await port.create({ expectedSessionId: sessionId, name, parentId });
    await refreshTree();
    return node;
  };
  const rename = async (collectionId: string, name: string) => {
    await port.rename({ expectedSessionId: sessionId, collectionId, name });
    await refreshTree();
  };
  const deleteCollection = async (collectionId: string) => {
    await port.delete({ expectedSessionId: sessionId, collectionId });
    if (activeId === collectionId) setActiveId(null);
    await refreshTree();
  };
  const setMemberships = async (entryIds: string[], addCollectionIds: string[], removeCollectionIds: string[]) => {
    await port.setMemberships({ expectedSessionId: sessionId, entryIds, addCollectionIds, removeCollectionIds });
    await Promise.all([refreshTree(), refreshItems()]);
  };
  const removeItems = async (collectionId: string, entryIds: string[]) => {
    await port.removeItems({ expectedSessionId: sessionId, collectionId, entryIds });
    await Promise.all([refreshTree(), refreshItems()]);
    return async () => {
      await port.setMemberships({ expectedSessionId: sessionId, entryIds, addCollectionIds: [collectionId], removeCollectionIds: [] });
      await Promise.all([refreshTree(), refreshItems()]);
    };
  };
  return { tree, items, activeId, setActiveId, expanded, setExpanded, error, refreshTree, refreshItems, create, rename, deleteCollection, setMemberships, removeItems };
}
