import { useCallback, useEffect, useState } from "react";
import { dispatchCollectionMembershipChanged } from "../../components/collectionMembershipEvents";
import { useOptionalFeedback } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import type { CollectionsPort } from "../../domain/collections";
import { readRecentCollections, rememberRecentCollections, type RecentCollection } from "../../components";

export function useCollectionQuickAdd(port: CollectionsPort | undefined, sessionId: string, accountKey: string, publishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void) {
  const [recent, setRecent] = useState<RecentCollection[]>(() => readRecentCollections(accountKey));
  const feedback = useOptionalFeedback();
  const publishError = useCallback((message: string) => {
    if (feedback) feedback.publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
    else publishFeedback(message);
  }, [feedback, publishFeedback]);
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
      publishFeedback(zhCN.shell.app.quickAdded(node.name, addedIds.length), "check", { label: zhCN.shell.app.undo, onClick: () => {
        void port.setMemberships({ expectedSessionId: sessionId, entryIds: addedIds, addCollectionIds: [], removeCollectionIds: [collectionId] }).then(() => dispatchCollectionMembershipChanged()).catch(() => publishError(zhCN.shell.app.undoFailed));
      } });
    } catch { publishError(zhCN.shell.app.quickAddFailed); }
  }, [port, sessionId, accountKey, publishFeedback, publishError]);
  return { recent, quickAdd };
}
