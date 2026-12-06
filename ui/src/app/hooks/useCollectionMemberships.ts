import { useCallback, useEffect, useRef, useState } from "react";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT } from "../../components/collectionMembershipEvents";
import type { CollectionNode, CollectionsPort } from "../../domain/collections";
import type { CollectionEntry, CollectionMembershipBadge } from "../../components";

function paths(tree: CollectionNode[]) {
  const byId = new Map(tree.map((node) => [node.collectionId, node]));
  const result = new Map<string, string>();
  for (const node of tree) {
    const labels = [node.name]; let parent = node.parentId;
    while (parent) { const item = byId.get(parent); if (!item) break; labels.unshift(item.name); parent = item.parentId; }
    result.set(node.collectionId, labels.join("/"));
  }
  return result;
}

export function useCollectionMemberships(port: CollectionsPort | undefined, sessionId: string) {
  const sequence = useRef(0);
  const activeSession = useRef(sessionId);
  activeSession.current = sessionId;
  const treeRequest = useRef<{ sessionId: string; promise: Promise<Map<string, string>> } | null>(null);
  const visibleEntries = useRef<readonly CollectionEntry[]>([]);
  useEffect(() => {
    treeRequest.current = port ? { sessionId, promise: port.listTree({ expectedSessionId: sessionId }).then(paths) } : null;
    return () => { treeRequest.current = null; sequence.current++; };
  }, [port, sessionId]);
  const [badges, setBadges] = useState<ReadonlyMap<string, CollectionMembershipBadge>>(new Map());
  const onVisibleEntriesChange = useCallback((entries: readonly CollectionEntry[]) => {
    visibleEntries.current = entries;
    const request = ++sequence.current;
    const requestSession = sessionId;
    const ids = [...new Set(entries.map((entry) => entry.id))].slice(0, 500);
    if (!port || !ids.length) { setBadges(new Map()); return; }
    const tree = treeRequest.current?.sessionId === requestSession ? treeRequest.current.promise : Promise.resolve(new Map<string, string>());
    void Promise.all([tree, port.entryMemberships({ expectedSessionId: requestSession, entryIds: ids })])
      .then(([names, memberships]) => {
        if (request !== sequence.current || activeSession.current !== requestSession) return;
        const next = new Map<string, CollectionMembershipBadge>();
        for (const membership of memberships) {
          const labels = membership.collectionIds.map((id) => names.get(id)).filter((name): name is string => Boolean(name));
          if (!labels.length) continue;
          const shown = labels.slice(0, 3);
          const other = labels.length - shown.length;
          next.set(membership.entryId, { count: labels.length, tooltip: `已在 ${labels.length} 个合集：${shown.join("、")}${other > 0 ? `，另 ${other} 个` : ""}` });
        }
        setBadges(next);
      }).catch(() => { if (request === sequence.current && activeSession.current === requestSession) setBadges(new Map()); });
  }, [port, sessionId]);
  useEffect(() => {
    const refresh = () => {
      if (port) treeRequest.current = { sessionId, promise: port.listTree({ expectedSessionId: sessionId }).then(paths) };
      onVisibleEntriesChange(visibleEntries.current);
    };
    window.addEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
    return () => window.removeEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
  }, [onVisibleEntriesChange, port, sessionId]);
  return { badges, onVisibleEntriesChange };
}
