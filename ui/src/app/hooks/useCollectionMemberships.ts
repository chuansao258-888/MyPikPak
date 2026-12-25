import { useCallback, useEffect, useRef, useState } from "react";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT } from "../../components/collectionMembershipEvents";
import { zhCN } from "../../locales/zh-CN";
import type { CollectionNode, CollectionsPort } from "../../domain/collections";
import { syncRecentCollections, type CollectionEntry, type CollectionMembershipBadge } from "../../components";

const MEMBERSHIP_DEBOUNCE_MS = 80;
const MAX_VISIBLE_ENTRIES = 500;

type CachedMembership = CollectionMembershipBadge | null;

interface SessionMembershipCache {
  sessionId: string;
  badges: Map<string, CachedMembership>;
}

const emptyCache = (sessionId = ""): SessionMembershipCache => ({ sessionId, badges: new Map() });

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

/** FE-PERF-06: re-render only when a badge key or its label actually changed. */
function sameBadges(
  previous: ReadonlyMap<string, CollectionMembershipBadge>,
  next: ReadonlyMap<string, CollectionMembershipBadge>,
): boolean {
  if (previous === next) return true;
  if (previous.size !== next.size) return false;
  for (const [id, badge] of previous) {
    const other = next.get(id);
    if (!other || other.count !== badge.count || other.tooltip !== badge.tooltip) return false;
  }
  return true;
}

export function useCollectionMemberships(port: CollectionsPort | undefined, sessionId: string, accountKey = sessionId) {
  const sequence = useRef(0);
  const activeSession = useRef(sessionId);
  activeSession.current = sessionId;
  const treeRequest = useRef<{ sessionId: string; promise: Promise<Map<string, string>> } | null>(null);
  const visibleEntries = useRef<readonly CollectionEntry[]>([]);
  const cacheRef = useRef<SessionMembershipCache>(emptyCache());
  const timerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // Leading edge: the first visible batch after mount/session change is queried
  // immediately; the following scroll burst is coalesced into one trailing query.
  const sentRef = useRef(false);
  const portRef = useRef<CollectionsPort | undefined>(port);
  portRef.current = port;
  const sessionRef = useRef(sessionId);
  sessionRef.current = sessionId;
  const accountKeyRef = useRef(accountKey);
  accountKeyRef.current = accountKey;
  const [badges, setBadges] = useState<ReadonlyMap<string, CollectionMembershipBadge>>(new Map());
  const badgesRef = useRef<ReadonlyMap<string, CollectionMembershipBadge>>(badges);

  /** The names of the lists, read once per session. V3: a failed read is not kept, the next query makes it again;
   *  an empty map in its place would be stored as "in no list". */
  const readTree = useCallback((currentPort: CollectionsPort, session: string) => {
    if (treeRequest.current?.sessionId === session) return treeRequest.current.promise;
    const account = accountKeyRef.current;
    const request = { sessionId: session, promise: currentPort.listTree({ expectedSessionId: session }).then((tree) => {
      syncRecentCollections(account, tree);
      return paths(tree);
    }) };
    treeRequest.current = request;
    request.promise.catch(() => { if (treeRequest.current === request) treeRequest.current = null; });
    return request.promise;
  }, []);

  const runQuery = useCallback(() => {
    const entries = visibleEntries.current;
    const session = sessionRef.current;
    const currentPort = portRef.current;
    const request = ++sequence.current;
    const ids = [...new Set(entries.map((entry) => entry.id))].slice(0, MAX_VISIBLE_ENTRIES);
    if (!currentPort || !ids.length) {
      if (badgesRef.current.size) {
        const next = new Map<string, CollectionMembershipBadge>();
        badgesRef.current = next;
        setBadges(next);
      }
      return;
    }
    if (cacheRef.current.sessionId !== session) {
      cacheRef.current = emptyCache(session);
    }
    const cache = cacheRef.current.badges;
    const missing = ids.filter((id) => !cache.has(id));
    const publish = () => {
      const next = new Map<string, CollectionMembershipBadge>();
      for (const id of ids) {
        const badge = cache.get(id);
        if (badge) next.set(id, badge);
      }
      if (!sameBadges(badgesRef.current, next)) {
        badgesRef.current = next;
        setBadges(next);
      }
    };
    if (!missing.length) {
      publish();
      return;
    }
    void Promise.all([
      readTree(currentPort, session),
      currentPort.entryMemberships({ expectedSessionId: session, entryIds: missing }),
    ])
      .then(([names, memberships]) => {
        if (request !== sequence.current || activeSession.current !== session) return;
        const returned = new Set<string>();
        for (const membership of memberships) {
          returned.add(membership.entryId);
          const labels = membership.collectionIds
            .map((id) => names.get(id))
            .filter((name): name is string => Boolean(name));
          if (!labels.length) {
            cache.set(membership.entryId, null);
            continue;
          }
          const shown = labels.slice(0, 3);
          const other = labels.length - shown.length;
          cache.set(membership.entryId, {
            count: labels.length,
            tooltip: zhCN.shell.app.membershipTooltip(labels.length, shown.join("、"), other),
          });
        }
        for (const id of missing) {
          if (!returned.has(id)) cache.set(id, null);
        }
        publish();
      })
      .catch(() => {
        if (request !== sequence.current || activeSession.current !== session) return;
        if (badgesRef.current.size) {
          const next = new Map<string, CollectionMembershipBadge>();
          badgesRef.current = next;
          setBadges(next);
        }
      });
  }, [readTree]);

  useEffect(() => {
    const hadSession = cacheRef.current.sessionId !== "";
    const sessionChanged = cacheRef.current.sessionId !== sessionId;
    if (port) void readTree(port, sessionId);
    if (sessionChanged) {
      cacheRef.current = emptyCache(sessionId);
      sentRef.current = false;
      if (hadSession) {
        const next = new Map<string, CollectionMembershipBadge>();
        badgesRef.current = next;
        setBadges(next);
      }
    }
    return () => {
      treeRequest.current = null;
      sequence.current++;
      if (timerRef.current !== undefined) {
        clearTimeout(timerRef.current);
        timerRef.current = undefined;
      }
    };
  }, [port, readTree, sessionId]);

  const onVisibleEntriesChange = useCallback((entries: readonly CollectionEntry[]) => {
    visibleEntries.current = entries;
    if (timerRef.current !== undefined) {
      clearTimeout(timerRef.current);
      timerRef.current = undefined;
    }
    if (!sentRef.current) {
      sentRef.current = true;
      runQuery();
      return;
    }
    const scheduledSession = sessionRef.current;
    // FE-PERF-06: scrolling calls this on every window update; coalesce the
    // rest of the burst so a fast scroll does not fire one IPC request per row.
    timerRef.current = setTimeout(() => {
      timerRef.current = undefined;
      if (sessionRef.current !== scheduledSession) return;
      runQuery();
    }, MEMBERSHIP_DEBOUNCE_MS);
  }, [runQuery]);

  useEffect(() => {
    const refresh = () => {
      const session = sessionRef.current;
      const currentPort = portRef.current;
      treeRequest.current = null;
      if (currentPort) void readTree(currentPort, session);
      // A membership change invalidates every cached answer for the session.
      cacheRef.current = emptyCache(session);
      if (timerRef.current !== undefined) {
        clearTimeout(timerRef.current);
        timerRef.current = undefined;
      }
      sentRef.current = true;
      runQuery();
    };
    window.addEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
    return () => window.removeEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
  }, [readTree, runQuery]);

  return { badges, onVisibleEntriesChange };
}