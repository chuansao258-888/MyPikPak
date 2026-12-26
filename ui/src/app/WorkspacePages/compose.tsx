import { memo, useEffect, useState } from "react";
import type { WorkspacePagesProps } from "./props";
import { WorkspacePagesContent } from "./content";
import { areWorkspacePagesPropsEqual } from "./compare";
import { loadArchive, loadBatchRename, loadCloudDownloads, loadCollections, loadHistory, loadScrape, loadShares, loadTransfers, loadTrash } from "./pageLoads";
import { useCollectionSidebarDrop } from "../hooks/useCollectionSidebarDrop";
import { usePagePrefetch } from "../hooks/usePagePrefetch";

export const WorkspacePages = memo(function WorkspacePages(props: WorkspacePagesProps) {
  const { openCollectionPicker, activePage, sessionId, sharePort, historyPort, canListTrash, trashPort, batchRename, collectionMemberships, collectionQuickAdd } = props;
  useCollectionSidebarDrop(openCollectionPicker);
  const prefetchedSnapshots = usePagePrefetch(props);
  const inFilesGroup = activePage === "files" || activePage === "recent" || activePage === "starred";
  const [sharesVisitedSession, setSharesVisitedSession] = useState<string | null>(null);
  const [historyVisitedSession, setHistoryVisitedSession] = useState<string | null>(null);
  const [trashVisitedSession, setTrashVisitedSession] = useState<string | null>(null);
  const isSharesActive = activePage === "shares" && Boolean(sharePort?.list);
  const isHistoryActive = activePage === "history" && Boolean(historyPort);
  const isTrashActive = activePage === "trash" && canListTrash && Boolean(trashPort);

  if (isSharesActive && sharesVisitedSession !== sessionId) {
    setSharesVisitedSession(sessionId);
  } else if (!isSharesActive && sharesVisitedSession !== null && sharesVisitedSession !== sessionId) {
    setSharesVisitedSession(null);
  }

  if (isHistoryActive && historyVisitedSession !== sessionId) {
    setHistoryVisitedSession(sessionId);
  } else if (!isHistoryActive && historyVisitedSession !== null && historyVisitedSession !== sessionId) {
    setHistoryVisitedSession(null);
  }

  if (isTrashActive && trashVisitedSession !== sessionId) {
    setTrashVisitedSession(sessionId);
  } else if (!isTrashActive && trashVisitedSession !== null && trashVisitedSession !== sessionId) {
    setTrashVisitedSession(null);
  }

  const mountShares = Boolean(sharePort?.list) && (isSharesActive || sharesVisitedSession === sessionId);
  const mountHistory = Boolean(historyPort) && (isHistoryActive || historyVisitedSession === sessionId);
  const mountTrash = Boolean(trashPort) && canListTrash && (isTrashActive || trashVisitedSession === sessionId);


  const batchResults = batchRename.summary?.results ?? [];
  const batchSucceeded = batchResults.filter((result) => result.outcome === "succeeded").length;
  const batchFailed = batchResults.filter((result) => result.outcome === "failed" || result.outcome === "skipped").length;

  // PERF-R9-02: prefetch secondary chunks during idle time after first paint (skipped in test).
  useEffect(() => {
    if ((import.meta.env.MODE === "test" || import.meta.env.DEV) && new URLSearchParams(window.location.search).get("noPreload") === "1") return;
    const prefetch = () => {
      void loadCollections().catch(() => undefined);
      void loadTrash().catch(() => undefined);
      void loadHistory().catch(() => undefined);
      void loadShares().catch(() => undefined);
      void loadTransfers().catch(() => undefined);
      void loadCloudDownloads().catch(() => undefined);
      void loadScrape().catch(() => undefined);
      void loadArchive().catch(() => undefined);
      void loadBatchRename().catch(() => undefined);
    };
    const ric = window as Window & {
      requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number;
      cancelIdleCallback?: (id: number) => void;
    };
    if (typeof ric.requestIdleCallback === "function") {
      const id = ric.requestIdleCallback(prefetch, { timeout: 2_000 });
      return () => ric.cancelIdleCallback?.(id);
    }
    const timer = window.setTimeout(prefetch, 1_200);
    return () => window.clearTimeout(timer);
  }, []);

  return <WorkspacePagesContent props={props} prefetchedSnapshots={prefetchedSnapshots} inFilesGroup={inFilesGroup} isSharesActive={isSharesActive} isHistoryActive={isHistoryActive} isTrashActive={isTrashActive} mountShares={mountShares} mountHistory={mountHistory} mountTrash={mountTrash} batchSucceeded={batchSucceeded} batchFailed={batchFailed} collectionMemberships={collectionMemberships} collectionQuickAdd={collectionQuickAdd} />;
}, areWorkspacePagesPropsEqual);
