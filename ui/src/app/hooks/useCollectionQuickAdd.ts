import { useCallback, useEffect, useState } from "react";
import { dispatchCollectionMembershipChanged } from "../../components/collectionMembershipEvents";
import type { CollectionsPort } from "../../domain/collections";
import { readRecentCollections, rememberRecentCollections, type RecentCollection } from "../../components";

export function useCollectionQuickAdd(port: CollectionsPort | undefined, sessionId: string, accountKey: string, publishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void) {
  const [recent, setRecent] = useState<RecentCollection[]>(() => readRecentCollections(accountKey));
  useEffect(() => {
    const refresh = (event: Event) => {
      if ((event as CustomEvent<string>).detail === accountKey) setRecent(readRecentCollections(accountKey));
    };
    window.addEventListener("mypikpak:collection-recent", refresh);
    setRecent(readRecentCollections(accountKey));
    return () => window.removeEventListener("mypikpak:collection-recent", refresh);
  }, [accountKey]);
  const quickAdd = useCallback(async (entryIds: string[], collectionId: string) => {
    if (!port || !entryIds.length) return;
    try {
      const tree = await port.listTree({ expectedSessionId: sessionId });
      const node = tree.find((item) => item.collectionId === collectionId);
      if (!node) return;
      const memberships = await port.entryMemberships({ expectedSessionId: sessionId, entryIds });
      const already = new Set(memberships.filter((item) => item.collectionIds.includes(collectionId)).map((item) => item.entryId));
      const addedIds = entryIds.filter((id) => !already.has(id));
      if (!addedIds.length) { rememberRecentCollections(accountKey, tree, [collectionId]); return; }
      await port.setMemberships({ expectedSessionId: sessionId, entryIds: addedIds, addCollectionIds: [collectionId], removeCollectionIds: [] });
      dispatchCollectionMembershipChanged();
      rememberRecentCollections(accountKey, tree, [collectionId]);
      publishFeedback(`已加入 ${node.name} 等 ${addedIds.length} 个合集`, "check", { label: "撤销", onClick: () => {
        void port.setMemberships({ expectedSessionId: sessionId, entryIds: addedIds, addCollectionIds: [], removeCollectionIds: [collectionId] }).then(() => dispatchCollectionMembershipChanged()).catch(() => publishFeedback("撤销失败，请重试", "alert"));
      } });
    } catch { publishFeedback("加入合集失败，请重试", "alert"); }
  }, [port, sessionId, accountKey, publishFeedback]);
  return { recent, quickAdd };
}
