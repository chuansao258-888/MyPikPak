import { useCallback, useEffect, useRef, useState } from "react";
import { dispatchCollectionMembershipChanged } from "../../../components/collectionMembershipEvents";
import type { CollectionItem, CollectionNode, CollectionsPort } from "../../../domain/collections";

export function useCollections(port: CollectionsPort, sessionId: string, accountLabel?: string) {
  const [tree, setTree] = useState<CollectionNode[]>([]);
  const [items, setItems] = useState<CollectionItem[]>([]);
  const [activeId, setActiveId] = useState<string | null>(null);
  const request = useRef(0);
  const current = useRef({ sessionId, activeId });
  current.current = { sessionId, activeId };
  const [error, setError] = useState<unknown>(null);
  // COL-R10-08: expansion belongs to the account, not the login session.
  const legacyKey = `mypikpak.collections.expanded:${sessionId}`;
  const storageKey = accountLabel ? `mypikpak.collections.expanded:${encodeURIComponent(accountLabel)}` : legacyKey;
  const [expanded, setExpanded] = useState<string[]>(() => {
    try {
      const stored = localStorage.getItem(storageKey) ?? (accountLabel ? localStorage.getItem(legacyKey) : null);
      return JSON.parse(stored ?? "[]") as string[];
    } catch { return []; }
  });

  useEffect(() => {
    try { localStorage.setItem(storageKey, JSON.stringify(expanded)); } catch { /* Storage may be unavailable. */ }
  }, [storageKey, expanded]);

  const refreshTree = useCallback(async () => {
    const next = await port.listTree({ expectedSessionId: sessionId });
    if (current.current.sessionId !== sessionId) return;
    setTree(next);
    setExpanded((ids) => ids.filter((id) => next.some((node) => node.collectionId === id)));
    setActiveId((id) => id && !next.some((node) => node.collectionId === id) ? null : id);
    setError(null);
  }, [port, sessionId]);
  const refreshItems = useCallback(async (includeDescendants = false) => {
    const sequence = ++request.current;
    if (!activeId) { setItems([]); setError(null); return; }
    try {
      const direct = await port.listItems({ expectedSessionId: sessionId, collectionId: activeId, includeDescendants: false });
      if (sequence !== request.current || current.current.sessionId !== sessionId || current.current.activeId !== activeId) return;
      setItems(direct);
      const result = includeDescendants
        ? await port.listItems({ expectedSessionId: sessionId, collectionId: activeId, includeDescendants: true })
        : direct;
      if (sequence !== request.current || current.current.sessionId !== sessionId || current.current.activeId !== activeId) return;
      setItems(result);
      setError(null);
    } catch (err) {
      if (sequence === request.current && current.current.sessionId === sessionId && current.current.activeId === activeId) setError(err);
    }
  }, [port, sessionId, activeId]);
  useEffect(() => { void refreshTree().catch(setError); }, [refreshTree]);
  useEffect(() => {
    setItems([]); setError(null);
    void refreshItems();
    return () => { request.current++; };
  }, [refreshItems]);

  const create = async (name: string, parentId: string | null) => {
    const node = await port.create({ expectedSessionId: sessionId, name, parentId });
    await refreshTree();
    return node;
  };
  const rename = async (collectionId: string, name: string) => {
    await port.rename({ expectedSessionId: sessionId, collectionId, name });
    await refreshTree();
  };
  const move = async (collectionId: string, newParentId: string | null, beforeId: string | null) => {
    await port.move({ expectedSessionId: sessionId, collectionId, newParentId, beforeId });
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
    dispatchCollectionMembershipChanged("collections-page");
    await Promise.all([refreshTree(), refreshItems()]);
    return async () => {
      await port.setMemberships({ expectedSessionId: sessionId, entryIds, addCollectionIds: [collectionId], removeCollectionIds: [] });
      dispatchCollectionMembershipChanged("collections-page");
      await Promise.all([refreshTree(), refreshItems()]);
    };
  };
  return { tree, items, activeId, setActiveId, expanded, setExpanded, error, refreshTree, refreshItems, create, rename, move, deleteCollection, setMemberships, removeItems };
}
