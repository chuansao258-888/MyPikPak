import { useCallback, useEffect, useRef, useState } from "react";
import { syncRecentCollections } from "../../../components";
import { dispatchCollectionMembershipChanged } from "../../../components/collectionMembershipEvents";
import type { CollectionItem, CollectionNode, CollectionsPort } from "../../../domain/collections";

const NO_ITEMS: CollectionItem[] = [];

export function useCollections(port: CollectionsPort, sessionId: string, accountLabel?: string) {
  const [tree, setTree] = useState<CollectionNode[]>([]);
  /** U4: the rows with the list they were read for; under another list they are not shown. */
  const [read, setRead] = useState<{ listId: string; items: CollectionItem[] } | null>(null);
  const [activeId, setActiveId] = useState<string | null>(null);
  const request = useRef(0);
  const treeRequest = useRef(0);
  const current = useRef({ sessionId, activeId });
  current.current = { sessionId, activeId };
  const [failure, setFailure] = useState<{ listId: string; error: unknown } | null>(null);
  // LC-49: the tree has its own read state so 片单 never shows the empty state
  // before a successful answer, and a failed read is a failure and not "no lists".
  const [treeLoaded, setTreeLoaded] = useState(false);
  const [treeLoading, setTreeLoading] = useState(true);
  const [treeError, setTreeError] = useState<unknown>(null);
  const [itemsLoading, setItemsLoading] = useState(false);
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

  /** Never rejects: the caller's write has worked, only the picture of it is old. `treeError` says so
   *  until a later read succeeds (U5, U11), and the newest read decides, whatever order they end in. */
  const refreshTree = useCallback(async () => {
    const sequence = ++treeRequest.current;
    const isNewest = () => sequence === treeRequest.current && current.current.sessionId === sessionId;
    setTreeLoading(true);
    try {
      const next = await port.listTree({ expectedSessionId: sessionId });
      if (!isNewest()) return;
      syncRecentCollections(accountLabel ?? sessionId, next);
      setTree(next);
      setExpanded((ids) => ids.filter((id) => next.some((node) => node.collectionId === id)));
      setActiveId((id) => id && !next.some((node) => node.collectionId === id) ? null : id);
      setTreeError(null);
      setTreeLoaded(true);
    } catch (err) {
      if (isNewest()) setTreeError(err);
    } finally {
      if (isNewest()) setTreeLoading(false);
    }
  }, [port, sessionId, accountLabel]);
  const refreshItems = useCallback(async (includeDescendants = false) => {
    const sequence = ++request.current;
    if (!activeId) { setItemsLoading(false); return; }
    setItemsLoading(true);
    try {
      const direct = await port.listItems({ expectedSessionId: sessionId, collectionId: activeId, includeDescendants: false });
      if (sequence !== request.current || current.current.sessionId !== sessionId || current.current.activeId !== activeId) return;
      setRead({ listId: activeId, items: direct });
      const result = includeDescendants
        ? await port.listItems({ expectedSessionId: sessionId, collectionId: activeId, includeDescendants: true })
        : direct;
      if (sequence !== request.current || current.current.sessionId !== sessionId || current.current.activeId !== activeId) return;
      setRead({ listId: activeId, items: result });
      setFailure(null);
    } catch (err) {
      if (sequence === request.current && current.current.sessionId === sessionId && current.current.activeId === activeId) setFailure({ listId: activeId, error: err });
    } finally {
      if (sequence === request.current) setItemsLoading(false);
    }
  }, [port, sessionId, activeId]);
  useEffect(() => { void refreshTree(); }, [refreshTree]);
  useEffect(() => {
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
  const itemsLoaded = activeId !== null && read?.listId === activeId;
  const items = itemsLoaded ? read.items : NO_ITEMS;
  const error = failure?.listId === activeId ? failure.error : null;
  return { tree, items, activeId, setActiveId, expanded, setExpanded, error, itemsLoaded, itemsLoading, treeLoaded, treeLoading, treeError, refreshTree, refreshItems, create, rename, move, deleteCollection, setMemberships, removeItems };
}
