import { PinnedEntriesPage, parseDrivePortError, useLocalPins } from "../features/files";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ActiveSessionProvider, BatchResultNotice, Button, FeedbackProvider, FeedbackRegion, InlineNotice, SpaceNoticeContext, Toast, useOptionalFeedback, type IconName, type SpaceNoticeContextValue } from "../components";
import { FolderPickerContext, type FolderPickerContextValue } from "../components/FolderPickerDialog";
import type { DriveEntry } from "../features/files";
import { ExternalSharePage } from "../features/shares";
import { ScrapeBall } from "./ScrapeBall";
import { ScrapeAppShell } from "./ScrapeAppShell";
import { ScrapeJobContext, ScrapeJobHost, useScrapeJobStore } from "../features/library";
import { SearchShell } from "../features/search";
import {
  ClipboardMagnetDialog,
  ClipboardShareCardDialog,
} from "../features/clipboard";
import { createClipShareCardAdapter } from "../ipc/clipboardAdapter";
import { OPEN_EXTERNAL_SHARE_EVENT } from "../domain/shareView";
import { useAccountSummary, type AccountSummaryState } from "../features/account";
import type { HistoryEntry } from "../features/history";
import type { AppRoute } from "./routes";
import { resolveMessage, zhCN } from "../locales/zh-CN";
import brandMarkImg from "../assets/mypikpak-mark.png";
import { useAppFeedback, useSelectionBarExitGate } from "./hooks/useAppFeedback";
import { useTrashUndo } from "./hooks/useTrashUndo";
import { useSessionLifecycle } from "./hooks/useSessionLifecycle";
import { useLocalTransferCount } from "./hooks/useLocalTransferCount";
import { useLogoutGuard } from "./hooks/useLogoutGuard";
import { useCloseGuard } from "./hooks/useCloseGuard";
import { usePreferences } from "./hooks/usePreferences";
import { KeyHintFormatContext, useReloadGuard, useShortcut } from "../components/shortcuts";
import { useDriveDisplayModes } from "./hooks/useDriveDisplayModes";
import { useCloudFeed } from "./hooks/useCloudFeed";
import { useTransferHub } from "./hooks/useTransferHub";
import { useFolderFilesView } from "./hooks/useFolderFilesView";
import { useTransferSegment } from "./hooks/useTransferSegment";
import { useUploadFlow } from "./hooks/useUploadFlow";
import { useFilesNavigationRequest } from "./hooks/useFilesNavigationRequest";
import { useStorageRefresh, withStorageQuotaRefresh } from "./hooks/useStorageRefresh";
import { useQuotaDialog } from "./hooks/useQuotaDialog";
import { spaceShortfall } from "../domain/driveSpace";
import type { PlaybackOrder } from "../domain/playback";
import { useBatchRename } from "./hooks/useBatchRename";
import { WorkspacePages } from "./WorkspacePages";
import { useCollectionMemberships } from "./hooks/useCollectionMemberships";
import { useCollectionQuickAdd } from "./hooks/useCollectionQuickAdd";
import { CollectionPickerHost } from "./CollectionPickerHost";
import { WorkspaceDialogs } from "./WorkspaceDialogs";
import { useWorkspaceFeedback } from "./hooks/useWorkspaceFeedback";
import { useDuplicatesFlow } from "./hooks/useDuplicatesFlow";
import { StorageQuotaCard } from "./StorageQuotaCard";
import { useClipboardWorkflow } from "./hooks/useClipboardWorkflow";
import { useRunningSaves } from "./hooks/useRunningSaves";
import { useWorkspaceEntryActions } from "./hooks/useWorkspaceEntryActions";
import { useAppNavigationActions, type ArchiveRequest } from "./hooks/useAppNavigationActions";
import { openDriveEntry } from "./openDriveEntry";
import type { AppProps } from "./types";
import { WorkspaceToolbarActions } from "./WorkspaceToolbarActions";
import { useAppSidebarNavigation } from "./hooks/useAppSidebarNavigation";
import { LoginWorkspace } from "./LoginWorkspace";
import { LoginApp } from "./LoginApp";
export type { AppProps } from "./types";

// WIN-1a: split by window at the composition root. The login window must not
// mount a single workspace hook or port, so its whole surface is LoginApp.
export function App(props: AppProps) {
  if (props.windowLabel === "login") {
    return (
      <LoginApp
        sessionPort={props.sessionPort}
        sessionControl={props.sessionControl}
        windowLabel={props.windowLabel}
      />
    );
  }
  return (
    <FeedbackProvider dismissLabel={zhCN.common.close}>
      <WorkspaceApp {...props} />
    </FeedbackProvider>
  );
}

function WorkspaceApp({
  sessionPort, drivePort, transferPort, folderJobsPort, canDownload = false, uploadPort, dropPort, trashPort, sharePort,
  cloudPort, canCreateCloud = false, canListCloud = false, canReconcileCloud = false, canRemoveCloud = false,
  archivePort, canExtractArchive = false, searchPort, now, sessionControl, windowLabel,
  canListDrive = true, canListTrash = false,
  windowClosePort, settingsPort, accountPort, tarNameManagedByServer = false, historyPort, workspacePlayback, onPlayHistoryEntry,
  clipboardPort, clipSharePort, collectionsPort, collectionWorksPort, libraryPort, duplicatesPort,
}: AppProps) {
  const [activePage, setActivePage] = useState<AppRoute>("files");
  const [externalShareOpen, setExternalShareOpen] = useState(false);
  const [externalShareCode, setExternalShareCode] = useState<string | null>(null);
  const [shareRequest, setShareRequest] = useState<{ sessionId: string; entries: DriveEntry[]; origin: HTMLElement | null } | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const [currentFilesFolderId, setCurrentFilesFolderId] = useState<string | null>(null);
  const transitionDirection = "forward" as const;
  const [compactToolbar, setCompactToolbar] = useState<HTMLDivElement | null>(null);
  const [toolbarActionsHost, setToolbarActionsHost] = useState<HTMLDivElement | null>(null);
  const [trashRevision, setTrashRevision] = useState<number>(0);
  const [contentRevision, setContentRevision] = useState<number>(0);
  // R59-E N2 / BRW-B17: a folder opened from the cached search results offers 返回搜索结果
  // only while the files view is at that exact origin folder.
  const [filesSearchOrigin, setFilesSearchOrigin] = useState<{ folderId: string | null } | null>(null);
  const clearSearchForSidebarNavigationRef = useRef<() => void>(() => undefined);
  const registerSidebarSearchClear = useCallback((clear: () => void) => {
    clearSearchForSidebarNavigationRef.current = clear;
  }, []);
  const [archiveRequest, setArchiveRequest] = useState<ArchiveRequest | null>(null);
  // COL-R09: one app-owned collection picker request shared by Files and search results.
  const [collectionPickerRequest, setCollectionPickerRequest] = useState<{
    sessionId: string;
    entryIds: string[];
    restore?: { changes: Record<string, boolean>; error: string };
  } | null>(null);
  const canUpload = Boolean(uploadPort && transferPort);
  // FB-22: one local-index folder search and picker copy provider for every FolderPickerDialog caller.
  const folderPicker = useMemo<FolderPickerContextValue>(
    () => {
      const searchFolderPage: FolderPickerContextValue["searchFolderPage"] = searchPort
        ? async (input) => {
            const page = await searchPort.query({ ...input, filter: "folder" });
            return { ...page, items: page.items.filter((item) => item.kind === "folder") };
          }
        : undefined;
      return {
        searchFolderPage,
        labels: {
          searchPlaceholder: zhCN.files.pickerSearchPlaceholder,
          searchLabel: zhCN.files.pickerSearchLabel,
          searchEmptyLabel: zhCN.files.pickerSearchEmptyLabel,
          blockedTargetLabel: zhCN.files.pickerBlockedTargetLabel,
        },
        searchFolders: searchFolderPage
          ? async (input) => {
              const page = await searchFolderPage(input);
              return page.items.map((item) => ({
                id: item.id,
                name: item.name,
                path: item.locationLabel ? `${item.locationLabel} / ${item.name}` : undefined,
                ancestorIds: item.ancestorIds,
              }));
            }
          : undefined,
      };
    },
    [searchPort],
  );

  // Suppress native browser/WebView2 context menus everywhere outside editable text fields.
  useEffect(() => {
    const suppressNativeContextMenu = (event: MouseEvent) => {
      const target = event.target;
      if (target instanceof HTMLElement && (target.isContentEditable || target.closest("input, textarea"))) {
        return;
      }
      event.preventDefault();
    };
    document.addEventListener("contextmenu", suppressNativeContextMenu);
    return () => document.removeEventListener("contextmenu", suppressNativeContextMenu);
  }, []);

  const clearTrashUndoRef = useRef<() => void>(() => undefined);
  const trashUndoHeldRef = useRef(false);
  const onUndoEndedRef = useRef<() => void>(() => undefined);
  const onBeforeLogoutRef = useRef<() => void>(() => undefined);
  const onSessionResetRef = useRef<() => void>(() => undefined);

  const feedback = useAppFeedback({
    onBeforePublish: () => clearTrashUndoRef.current(),
    isHeld: () => trashUndoHeldRef.current,
  });
  onUndoEndedRef.current = feedback.resumeToastQueue;
  const inlineFeedback = useOptionalFeedback();
  const publishError = useCallback((message: string) => {
    if (inlineFeedback) inlineFeedback.publish({ kind: "error", tone: "error", message, region: "app", replaceKey: "app-error" });
    else feedback.publishFeedback(message);
  }, [inlineFeedback, feedback.publishFeedback]);
  // R17: alert icons from child surfaces route to the T3 error region, never a 4 s toast.
  const publishNotice = useCallback((
    message: string,
    icon?: IconName,
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => {
    if (icon === "alert") {
      publishError(message);
      onDone?.();
      return;
    }
    return feedback.publishFeedback(message, icon, action, onDone);
  }, [feedback.publishFeedback, publishError]);
  const sessionLife = useSessionLifecycle({
    sessionPort, sessionControl, windowLabel,
    enableSignedOutCard: Boolean(accountPort),
    onLoginSuccess: () => feedback.announceApp(zhCN.files.loginSuccess),
    onAuthenticatedSession: (nextId) => {
      setActivePage("files"); onSessionResetRef.current(); setTransitionKey(`${nextId}:__root__`);
    },
    onProjectionSessionChanged: (nextId) => {
      setTransitionKey(`${nextId}:__root__`); setActivePage("files"); onSessionResetRef.current(); setShareRequest(null);
    },
    onBeforeLogout: () => onBeforeLogoutRef.current(),
  });
  const { session, sessionId, isRestoring, restoreRetrying, workspace, activeSessionIdRef } = sessionLife;
  const accountKey = session?.accountLabel ?? sessionId ?? "";
  const scrapeJob = useScrapeJobStore();
  // FE-P2-03: one membership/quick-add state for search results and the Files page,
  // so `collectionsPort.listTree` runs once per mount instead of once per consumer.
  const collectionMemberships = useCollectionMemberships(
    collectionsPort && sessionId ? collectionsPort : undefined,
    sessionId ?? "",
    accountKey,
  );
  const collectionQuickAdd = useCollectionQuickAdd(
    collectionsPort && !isRestoring ? collectionsPort : undefined,
    sessionId ?? "",
    accountKey,
    feedback.publishFeedback,
  );
  const restoringHint = restoreRetrying ? zhCN.account.restoringSessionRetrying : zhCN.account.restoringSession;
  const sidebarAccount = useAccountSummary(
    accountPort,
    sessionId ?? "",
    Boolean(accountPort && sessionId && !isRestoring),
    session?.accountLabel,
  );
  // ACC-Q02: one summary per session — the account dialog reads this same app-level state.
  const accountSummaryState: AccountSummaryState = {
    summary: sidebarAccount.summary,
    loading: sidebarAccount.loading,
    error: sidebarAccount.error,
    reload: sidebarAccount.loadSummary,
  };
  // ACC-Q01: one debounced, single-flight re-read of the sidebar quota after committed changes.
  const notifyStorageChanged = useStorageRefresh({
    load: sidebarAccount.loadSummary,
    enabled: Boolean(accountPort && sessionId),
    resetKey: sessionId ?? "",
  });
  const quotaAwareTrashPort = useMemo(
    () => (accountPort && trashPort ? withStorageQuotaRefresh(trashPort, notifyStorageChanged) : trashPort),
    [accountPort, trashPort, notifyStorageChanged],
  );
  // SPC-B04/B06: one 空间明细 entry and one ACC-Q01 re-read for every SpaceNotice.
  const quotaDialog = useQuotaDialog(sessionId ?? "");
  const storageQuota = sidebarAccount.summary?.quota?.storage ?? null;
  const spaceNotice = useMemo<SpaceNoticeContextValue>(
    () => ({
      openQuota: quotaDialog.openQuota,
      refreshSpace: notifyStorageChanged,
      shortfall: (needBytes) => spaceShortfall(needBytes, storageQuota),
    }),
    [quotaDialog.openQuota, notifyStorageChanged, storageQuota],
  );
  const prefs = usePreferences({ sessionId, settingsPort, accountPort, publishFeedback: feedback.publishFeedback });
  const setWallpaperFromEntry = prefs.setWallpaperFromEntry;
  const handleSetWallpaper = useCallback(
    (entryId: string) => { void setWallpaperFromEntry(entryId); },
    [setWallpaperFromEntry],
  );
  const onSetWallpaper = settingsPort?.wallpaperFromEntry && !isRestoring ? handleSetWallpaper : undefined;
  useReloadGuard();
  // LC-46: Ctrl+, opens the settings at every width; with no explicit origin (body focused)
  // the focus returns to the sidebar's settings button after closing.
  useShortcut("app.settings", "mod+,", () => {
    if (!settingsPort || prefs.settingsOpen) return;
    const active = document.activeElement;
    const origin = active instanceof HTMLElement && active !== document.body
      ? active
      : document.querySelector<HTMLElement>(".mp-sidebar [data-settings-trigger], .mp-sidebar [data-tool-id='settings']");
    prefs.openSettings(origin);
  }, { enabled: Boolean(settingsPort), preventDefault: true });
  const displayModes = useDriveDisplayModes({ sessionId, drivePort });

  const handleUndoEnded = useCallback(() => {
    onUndoEndedRef.current();
  }, []);
  const trash = useTrashUndo({
    sessionId, activeSessionIdRef, trashPort: quotaAwareTrashPort,
    announceApp: feedback.announceApp, clearAppToast: feedback.clearAppToast,
    holdRef: trashUndoHeldRef, onUndoEnded: handleUndoEnded,
  });
  clearTrashUndoRef.current = trash.clearTrashUndo;
  // FB-06 (user 2026-12-19): the trash undo capsule shares the bottom-centre slot with the
  // selection bar and waits for its exit window before mounting.
  const trashToastReady = useSelectionBarExitGate(trash.trashUndo?.toast ? trash.trashUndo.key : null);

  const transferSegment = useTransferSegment({
    sessionId, activePage, setActivePage,
    hasTransfers: Boolean(transferPort), canUpload, hasCloud: Boolean(cloudPort && canListCloud), hasLibrary: Boolean(libraryPort),
  });
  const { openSegment, showSegment } = transferSegment;
  const cloud = useCloudFeed({
    sessionId, accountKey: session?.accountLabel || sessionId || null,
    cloudPort, canListCloud: canListCloud && !isRestoring,
    openSegment,
    // FB-24: a completed cloud task may land as server-renamed `name(1)`; refresh the listing.
    onCloudCompleted: () => { notifyStorageChanged(); setContentRevision((n) => n + 1); },
  });

  const defaultClipSharePort = useMemo(() => createClipShareCardAdapter(), []);
  const activeClipSharePort = clipSharePort ?? defaultClipSharePort;
  const openExternalShareFromClipboard = useCallback(
    (input: { shareCode: string; passcode: string | null }) => {
      window.dispatchEvent(
        new CustomEvent(OPEN_EXTERNAL_SHARE_EVENT, {
          detail: { code: input.shareCode, passcode: input.passcode },
        }),
      );
    },
    [],
  );
  const openFolderFromClipboardRef = useRef<(input: { folderId: string | null; folderName: string }) => void>(() => undefined);
  const openFolderFromClipboard = useCallback(
    (input: { folderId: string | null; folderName: string }) => {
      openFolderFromClipboardRef.current(input);
    },
    [],
  );
  const runningSaves = useRunningSaves({
    sessionId: isRestoring ? null : (sessionId ?? null),
    clipSharePort: activeClipSharePort,
    sharePort,
    cloudPort,
    moveEntries: drivePort.moveEntries,
    activeShareCode: externalShareCode,
    publishToast: feedback.publishFeedback,
    publishWhenFree: feedback.publishWhenFree,
    withdrawToast: feedback.withdrawAppToast,
    onOpenFolder: (folderId, folderName) => openFolderFromClipboard({ folderId, folderName }),
    onOpenCloudTasks: (taskIds) => cloud.openAddedTasks(taskIds),
    onOpenShareCode: openExternalShareFromClipboard,
    onContentRevision: () => setContentRevision((n) => n + 1),
    onCloudCreated: () => cloud.setCloudRefreshToken((n) => n + 1),
    announceSave: clipboardPort?.saveAnnounce
      ? (input) => { void clipboardPort.saveAnnounce?.(input).catch(() => undefined); }
      : undefined,
  });
  const handleSaveOrder = useCallback((order: import("../domain/clipboard").ClipPopupSaveOrder) => {
    if (order.kind === "share") {
      runningSaves.startShareGrantSave({
        grantId: order.share.grantId,
        title: order.title,
        itemCount: order.itemCount,
        sizeBytes: order.sizeBytes,
        passcode: order.passcode,
        target: { id: order.targetFolderId, name: order.targetFolderName },
        stayInShared: order.stayInShared,
      });
    } else {
      runningSaves.startLinksSave({
        surface: order.items.length === 1 ? "magnet-card" : "cloud-create",
        target: { id: order.targetFolderId, name: order.targetFolderName },
        hit: order.items.length === 1 ? order.items[0] : undefined,
        lines: order.items.map((item, index) => ({
          index,
          kind: item.kind === "magnet" ? "magnet" : "url",
          grantId: item.grantId,
          displayName: item.displayName,
        })),
      });
    }
  }, [runningSaves.startLinksSave, runningSaves.startShareGrantSave]);

  const clipboard = useClipboardWorkflow({
    enabled: !isRestoring,
    sessionId: sessionId ?? null,
    clipboardPort,
    clipboardShare: prefs.clipboardShare,
    clipboardMagnet: prefs.clipboardMagnet,
    canCreateCloud,
    cloudCreateOpen: cloud.cloudCreateOpen,
    appendCloudGrant: cloud.appendCloudGrant,
    onOpenShare: openExternalShareFromClipboard,
    onOpenFolder: openFolderFromClipboard,
    onSaveOrder: handleSaveOrder,
  });
  const folderScanHandlerRef = useRef<(event: { grantId: string; files: number; bytes: number; done: boolean }) => void>(() => undefined);
  const transfers = useTransferHub({
    sessionId, activeSessionIdRef, transferPort, folderJobsPort,
    onFolderScan: (event) => folderScanHandlerRef.current(event),
    canDownload, canUpload, cloudPort, canListCloud,
    cloudSnapshot: cloud.cloudSnapshot.snapshot, askBeforeDownload: prefs.askBeforeDownload,
    openSegment, setContentRevision, onUploadCompleted: notifyStorageChanged,
    onSessionChanged: sessionLife.handleSessionChanged,
    onEnqueuedNotice: feedback.publishFeedback,
    onWithdrawNotice: feedback.withdrawAppToast,
  });
  const folderFilesView = useFolderFilesView(sessionId);
  onSessionResetRef.current = () => { transfers.setTransferNotice(null); transfers.setDownloadRequest(null); };
  useEffect(() => { setArchiveRequest(null); setFilesSearchOrigin(null); setCurrentFilesFolderId(null); setCollectionPickerRequest(null); clipboard.setClipboardHit(null); clipboard.setMagnetHit(null); feedback.clearToastQueue(); feedback.clearAppToast(); inlineFeedback?.clearRegion("app"); }, [sessionId]);
  // LNK-4/F8: a card opening with a remembered folder checks it once in the background.
  useEffect(() => {
    if (!clipboard.magnetHit) return;
    cloud.verifyCloudTarget(drivePort.listFolders, sessionId);
  }, [clipboard.magnetHit, cloud.verifyCloudTarget, drivePort.listFolders, sessionId]);

  const { readLocalTransferCount } = useLocalTransferCount({ activeSessionIdRef, queue: transfers.queue, sessionId, folderJobsPort });
  const logoutGuard = useLogoutGuard({
    sessionId, activeSessionIdRef, transferPort, queue: transfers.queue,
    transferSnapshotReady: transfers.transferSnapshotReady, queueSummary: transfers.queueSummary,
    readLocalTransferCount, logoutInFlightRef: sessionLife.logoutInFlight, confirmZero: Boolean(accountPort),
    onPerformLogout: sessionLife.handleLogout,
  });
  const closeGuard = useCloseGuard({ sessionId, activeSessionIdRef, windowClosePort, readLocalTransferCount, abandonLogout: logoutGuard.abandonLogout });
  onBeforeLogoutRef.current = () => { logoutGuard.resetLogoutGuard(); trash.clearTrashState(); };

  const upload = useUploadFlow({
    sessionId, activeSessionIdRef, uploadPort, dropPort, drivePort, activePage, currentFilesFolderId,
    namesTaken: searchPort?.namesTaken,
    announceApp: feedback.announceApp, publishFeedback: publishNotice, publishWhenFree: feedback.publishWhenFree, withdrawFeedback: feedback.withdrawAppToast, openSegment, showSegment,
    handleSessionChanged: sessionLife.handleSessionChanged,
    setTransferNotice: transfers.setTransferNotice,
    onFoldersEnqueued: transfers.applyEnqueuedFolders,
  });
  folderScanHandlerRef.current = upload.applyFolderScan;
  const filesNav = useFilesNavigationRequest({
    sessionId, activeSessionIdRef, activePage, hasSearchOrigin: filesSearchOrigin !== null, drivePort, setActivePage,
    handleSessionChanged: sessionLife.handleSessionChanged,
  });
  openFolderFromClipboardRef.current = (input) => {
    setFilesSearchOrigin({ folderId: input.folderId });
    if (input.folderId === null) {
      filesNav.setRootResetSignal((n) => n + 1);
      setActivePage("files");
      return;
    }
    filesNav.handleOpenExtractFolder(input.folderId, input.folderName);
  };
  const duplicatesFlow = useDuplicatesFlow({ sessionId: sessionId ?? "", port: duplicatesPort, activePage, setActivePage });
  // CONS-R7: a rolled-back pin/unpin shows the write error (T3) instead of failing silently.
  const localPins = useLocalPins(isRestoring ? undefined : sessionId, drivePort,
    (error) => publishError(resolveMessage(parseDrivePortError(error).messageKey)));
  const mediaFeedback = useWorkspaceFeedback({
    sessionId, activeSessionIdRef, workspacePlayback, drivePort, setActivePage,
    externalShareOpen,
    onShare: (entries, origin) => setShareRequest({ sessionId: sessionId!, entries, origin }),
    onDownload: (entries) => transfers.handleDownload(entries),
    publishFeedback: feedback.publishFeedback,
    onSessionChanged: sessionLife.handleSessionChanged,
    onContentChanged: () => setContentRevision((n) => n + 1),
  });
  const entryActions = useWorkspaceEntryActions({
    sessionId: sessionId ?? null,
    drivePort,
    activeSessionIdRef,
    workspacePlayback,
    openMediaEntry: mediaFeedback.openMediaEntry,
    setFilesNavigate: filesNav.setFilesNavigate,
    setFilesSearchOrigin,
    setActivePage,
    unpinEntries: localPins.unpinEntries,
    publishFeedback: feedback.publishFeedback,
  });
  const appActions = useAppNavigationActions({
    activePage,
    setActivePage,
    setTrashRevision,
    clearTrashRestoreNotice: trash.clearTrashRestoreNotice,
    archivePort,
    setArchiveRequest,
    setContentRevision,
    activeSessionIdRef,
    setShareRequest,
    sessionId,
    setCollectionPickerRequest,
    cloud,
    openSegment,
    canCreateCloud,
    cloudPort,
    archiveRequest,
  });
  const batchRename = useBatchRename({ sessionId: sessionId ?? null, drivePort, siblingNames: searchPort?.siblingNames, onContentRevision: appActions.handleContentRevision });
  const handlePlayHistoryEntry = useMemo(
    () => onPlayHistoryEntry ?? (workspacePlayback ? (entry: HistoryEntry) => { void mediaFeedback.openMediaEntry(entry.entryId, true, entry.category); } : undefined),
    [onPlayHistoryEntry, workspacePlayback, mediaFeedback.openMediaEntry],
  );
  const handleOpenMedia = useMemo(
    () => (workspacePlayback ? (entry: { id: string; name: string; category: string }, autoResume = false, order?: PlaybackOrder) => { void mediaFeedback.openMediaEntry(entry.id, autoResume, entry.category, order); } : undefined),
    [workspacePlayback, mediaFeedback.openMediaEntry],
  );
  const backToSearch = useMemo(() => (
    filesSearchOrigin
      ? {
          originFolderId: filesSearchOrigin.folderId,
          onBack: () => { setActivePage("search"); },
          onClear: () => setFilesSearchOrigin(null),
        }
      : undefined
  ), [filesSearchOrigin]);

  const hasCloud = Boolean(cloudPort && (canCreateCloud || canListCloud));
  const showBubble = hasCloud || canUpload || Boolean(transferPort && canDownload);
  const navItems = useAppSidebarNavigation({
    activePage,
    setActivePage,
    setFilesSearchOrigin,
    clearSearchForSidebarNavigation: () => clearSearchForSidebarNavigationRef.current(),
    filesNav,
    canListFacet: Boolean(drivePort.listFacet),
    hasTransfers: transferSegment.available.length > 0,
    transferBadge: (transfers.queueSummary?.download?.activeCount ?? 0) + (transfers.queueSummary?.upload?.activeCount ?? 0),
    showTrash: canListTrash && Boolean(trashPort),
    canListShares: Boolean(sharePort?.list),
    hasHistory: Boolean(historyPort),
    hasLibrary: Boolean(libraryPort),
    hasPins: Boolean(drivePort.listPins) && (localPins.pins.length > 0 || activePage === "pinned"),
    onTransfers: () => openSegment(),
    onTrash: appActions.handleTrashNav,
  });

  if (workspace && windowLabel === "workspace" && !session) return null;
  if (!session || !workspace) {
    return <LoginWorkspace sessionPort={sessionPort} sessionControl={sessionControl} sessionLife={sessionLife} />;
  }

  const restoredMagnetOutcome =
    runningSaves.activeRecord?.surface === "magnet-card"
    && runningSaves.activeRecord.result?.kind === "links"
      ? {
          phase: "result" as const,
          admission: runningSaves.activeRecord.result.items[0] ?? null,
          failed: runningSaves.activeRecord.result.status !== "unknown",
          errorCode: runningSaves.activeRecord.result.errorCode,
        }
      : undefined;

  return (
    <ActiveSessionProvider sessionIdRef={activeSessionIdRef}>
    <KeyHintFormatContext.Provider value={zhCN.shell.components.keyHint}>
    <FolderPickerContext.Provider value={folderPicker}>
    <SpaceNoticeContext.Provider value={spaceNotice}>
    <ScrapeJobContext.Provider value={scrapeJob}>
    {libraryPort && !isRestoring ? <ScrapeJobHost key={session.sessionId} store={scrapeJob} libraryPort={libraryPort}
      sessionId={session.sessionId} accountKey={accountKey}
      folderName={drivePort.getEntry ? async (entryId) => (await drivePort.getEntry!({ entryId, expectedSessionId: session.sessionId, localOnly: true })).name : undefined}
      openResults={(chip) => openSegment("scrape", chip)}
      notice={{ publish: publishNotice, pageShown: activePage === "transfers" && transferSegment.segment === "scrape" }} /> : null}
    <ScrapeAppShell summary={transfers.queueSummary}
      wallpaperSrc={prefs.wallpaperSrc}
      wallpaperStyle={prefs.wallpaperStyle}
      onWallpaperError={prefs.handleWallpaperError}
      brandName={zhCN.brandName}
      brandLogoSrc={brandMarkImg}
      navAriaLabel={zhCN.shell.navAriaLabel}
      toolsAriaLabel={zhCN.shell.toolsAriaLabel}
      toolbarAriaLabel={zhCN.shell.toolbarAriaLabel}
      badgeDescription={zhCN.shell.activeCount}
      footerItems={accountPort ? undefined : prefs.sidebarFooterItems}
      storageQuota={accountPort ? <StorageQuotaCard summary={sidebarAccount.summary} accountLabel={session.accountLabel} restoringStatus={isRestoring ? restoringHint : undefined} onOpenAccount={prefs.openAccount} onOpenSettings={settingsPort ? prefs.openSettings : undefined} /> : undefined}
      navItems={navItems}
      toolbarLeading={searchPort ? <div id="mp-search-toolbar-slot" /> : (
        <span className="mp-toolbar-account mp-text-truncate" title={session.accountLabel}>{session.accountLabel}</span>
      )}
      toolbarTrailing={<>
        <div className="mp-toolbar-trailing-group">
          <div ref={setToolbarActionsHost} />
          <div className="mp-compact-more-host" ref={setCompactToolbar} />
        </div>
        <WorkspaceToolbarActions
          cloudEnabled={Boolean(cloudPort && canCreateCloud)} cloudDisabled={isRestoring} restoringHint={restoringHint}
          onOpenCloudCreate={cloud.openCloudCreate} canUpload={canUpload} uploadBusy={upload.uploadBusy}
          onPickUpload={(mode) => void upload.pickUpload(mode)} showLogout={!accountPort}
          logoutPending={logoutGuard.logoutPending} accountLabel={session.accountLabel}
          onLogout={(origin) => logoutGuard.requestLogout(origin)} />
      </>}
      transitionKey={["transfers", "trash", "shares", "archive", "recent", "starred", "pinned", "search", "external", "history", "library", "duplicates"].includes(activePage)
        ? `${session.sessionId}:${activePage}` : transitionKey}
      transitionDirection={transitionDirection}
    >
      <SearchShell
        activePage={activePage}
        sessionId={session.sessionId}
        searchPort={searchPort}
        drivePort={drivePort}
        localPins={drivePort.listPins && drivePort.pinEntry && drivePort.unpinEntry ? localPins : undefined}
        shareResolve={sharePort?.resolve}
        canDownload={Boolean(transferPort && canDownload)}
        onNavigate={setActivePage}
        onClearSearch={() => {
          const shouldResetRoot = currentFilesFolderId !== null || filesSearchOrigin !== null;
          setFilesSearchOrigin(null);
          if (shouldResetRoot) filesNav.setRootResetSignal((n) => n + 1);
          setActivePage("files");
        }}
        onRegisterSidebarSearchClear={registerSidebarSearchClear}
        onOpenFolder={(folderId, folderName) => {
          setFilesSearchOrigin({ folderId });
          if (folderId === null) { filesNav.setRootResetSignal((n) => n + 1); setActivePage("files"); return; }
          filesNav.handleOpenExtractFolder(folderId, folderName);
        }}
        onOpenLocation={drivePort.getEntry ? (hit) => openDriveEntry(entryActions.entryOpenDeps, hit, () => {
          publishError(zhCN.shell.app.openFolderFailed);
        }, (folderId) => setFilesSearchOrigin({ folderId })) : undefined}
        onShare={sharePort?.create && !isRestoring ? appActions.handleShareEntries : undefined}
        moveToTrash={!isRestoring ? quotaAwareTrashPort?.moveToTrash : undefined}
        onTrashSucceeded={trashPort?.restore && !isRestoring ? trash.handleTrashSucceeded : undefined}
        onUndoTrash={trashPort?.restore && !isRestoring ? trash.handleUndoTrash : undefined}
        canUndoTrash={Boolean(trash.trashUndo)}
        reconcileTrashMutation={!isRestoring ? trashPort?.reconcileMutation : undefined}
        onPublishFeedback={publishNotice}
        onContentRevision={() => setContentRevision((n) => n + 1)}
        onOpenMedia={workspacePlayback ? (entry) => void mediaFeedback.openMediaEntry(entry.id, false, entry.category) : undefined}
        onDownload={transfers.handleDownload}
        onSetWallpaper={onSetWallpaper}
        onAddToCollections={collectionsPort && !isRestoring ? appActions.openCollectionPicker : undefined}
        collectionMemberships={collectionMemberships.badges}
        onVisibleCollectionEntriesChange={collectionMemberships.onVisibleEntriesChange}
        recentCollections={collectionQuickAdd.recent}
        onQuickAddToCollection={(ids, collectionId) => { void collectionQuickAdd.quickAdd(ids, collectionId); }}
        onBatchRename={batchRename.open}
        onSessionChanged={sessionLife.handleSessionChanged}
        now={now}
        displayModes={displayModes}
        onExternalShareChange={(open, code) => {
          setExternalShareOpen(open);
          setExternalShareCode(open ? (code ?? null) : null);
        }}
        renderExternalShare={({ code, passcode, token, onBack }) => {
          const shareRecord = runningSaves.sharePageRecordFor(code);
          const ownerSaveState = shareRecord?.result?.kind === "share" && shareRecord.shareInput?.mode === "code"
            ? {
                status: shareRecord.state,
                target: shareRecord.shareInput.target,
                results: shareRecord.result.results ?? [],
                receipt: shareRecord.result.receipt ?? null,
                landedFolder: shareRecord.result.landedFolder,
                moveFailed: shareRecord.result.moveFailed,
                createdIds: shareRecord.result.createdIds,
                pendingMoves: shareRecord.result.pendingMoves,
                errorMessage: shareRecord.result.errorMessage ?? null,
              }
            : null;
          return (
          <ExternalSharePage
            key={`${session.sessionId}:external:${token}`}
            sessionId={session.sessionId}
            shareCode={code}
            initialPasscode={passcode ?? undefined}
            port={sharePort!}
            listFolders={drivePort.listFolders}
            moveEntries={drivePort.moveEntries}
            onOpenMedia={workspacePlayback ? (entry) => void mediaFeedback.openMediaEntry(entry.id, false, entry.category ?? "other") : undefined}
            saveSharedRequest={mediaFeedback.saveSharedRequest}
            onSaveSharedRequestConsumed={mediaFeedback.consumeSaveSharedRequest}
            onOpenFolder={(folderId, folderName) => {
              setFilesSearchOrigin({ folderId });
              if (folderId === null) { filesNav.setRootResetSignal((n) => n + 1); setActivePage("files"); return; }
              filesNav.handleOpenExtractFolder(folderId, folderName);
            }}
            onBack={onBack}
            onContentRevision={() => setContentRevision((n) => n + 1)}
            onSessionChanged={sessionLife.handleSessionChanged}
            onPublishFeedback={(message, action) => feedback.publishFeedback(message, "check", action)}
            onSaveToOwner={(input) => { runningSaves.startSharePageSave(input); }}
            ownerSaveState={ownerSaveState}
            onRetryOwnerMove={shareRecord ? () => { void runningSaves.retryShareMove(shareRecord.key); } : undefined}
            onReconcileOwner={shareRecord ? () => { void runningSaves.reconcileSharePage(shareRecord.key); } : undefined}
            onDismissOwner={shareRecord ? () => runningSaves.dismiss(shareRecord.key) : undefined}
          />
          );
        }}
      >
        <div className="mp-sr-only" aria-live="polite">
          {feedback.appAnnouncement ? <span key={feedback.appAnnouncement.key}>{feedback.appAnnouncement.text}</span> : null}
        </div>
        <FeedbackRegion id="app" />
        {sessionLife.restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
        {trash.trashRestoreNotice?.kind === "unknown" ? (
          <BatchResultNotice key={trash.trashRestoreNotice.key}
            results={trash.trashRestoreNotice.results}
            groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel} groupSkippedLabel={zhCN.shell.components.batchSkipped}
            groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
            reconcileLabel={zhCN.files.reconcileLabel} closeLabel={zhCN.files.openTrashAction}
            onReconcile={trashPort?.reconcileMutation ? () => { void trash.reconcileTrashRestore(); } : undefined}
            onClose={appActions.handleTrashNav} />
        ) : trash.trashRestoreNotice ? (
          <InlineNotice tone="error"
            message={trash.trashRestoreNotice.kind === "missing" ? zhCN.files.trashUndoMissingParent : zhCN.files.trashUndoFailed}
            action={<Button variant="secondary" size="sm" onClick={appActions.handleTrashNav}>{zhCN.files.openTrashAction}</Button>} />
        ) : null}
        {upload.uploadError && !upload.draft ? <InlineNotice tone="error" message={resolveMessage(upload.uploadError.messageKey)} /> : null}
        <WorkspacePages
          collectionsPort={collectionsPort}
          libraryPort={libraryPort}
          collectionMemberships={collectionMemberships}
          collectionQuickAdd={collectionQuickAdd}
          collectionWorksPort={collectionWorksPort}
          duplicatesPort={duplicatesPort}
          duplicatesScope={duplicatesFlow.scope}
          duplicatesOpenToken={duplicatesFlow.openToken}
          onOpenDuplicates={duplicatesFlow.open}
          onBackDuplicates={duplicatesFlow.back}
          openCollectionPicker={collectionsPort && !isRestoring ? appActions.openCollectionPicker : undefined}
          localPins={drivePort.listPins && drivePort.pinEntry && drivePort.unpinEntry ? localPins : undefined}
          activePage={activePage} sessionId={session.sessionId} isRestoring={isRestoring} now={now} drivePort={drivePort}
          namesTaken={searchPort?.namesTaken}
          searchDrive={searchPort ? (input) => searchPort.query(input) : undefined}
          canListDrive={canListDrive} transferPort={transferPort} folderJobsPort={folderJobsPort} canDownload={canDownload} canUpload={canUpload}
          uploadPort={uploadPort} dropPort={dropPort} trashPort={quotaAwareTrashPort} canListTrash={canListTrash} sharePort={sharePort}
          cloudPort={cloudPort} canCreateCloud={canCreateCloud} canListCloud={canListCloud}
          canReconcileCloud={canReconcileCloud} canRemoveCloud={canRemoveCloud} archivePort={archivePort}
          canExtractArchive={canExtractArchive} historyPort={historyPort}
          historyReloadToken={mediaFeedback.historyReloadToken}
          onPlayHistoryEntry={handlePlayHistoryEntry}
          onOpenMedia={handleOpenMedia}
          onOpenCollectionEntry={entryActions.handleOpenCollectionEntry}
          onRevealCollectionEntry={entryActions.handleRevealCollectionEntry}
          onRevealWorkFolder={(folderId) => entryActions.handleOpenCollectionEntry({ id: folderId, name: folderId, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false })}
          onDownloadWork={transfers.handleDownload}
          onAddWorkToCollection={collectionsPort && !isRestoring ? (folderId) => appActions.openCollectionPicker([folderId]) : undefined}
          accountLabel={session.accountLabel}
          hostActionRequest={mediaFeedback.hostActionRequest}
          onHostActionConsumed={mediaFeedback.consumeHostActionRequest}
          compactToolbar={compactToolbar} toolbarActionsHost={toolbarActionsHost}
          contentRevision={contentRevision} trashRevision={trashRevision} canUndoTrash={Boolean(trash.trashUndo)}
          trashRestore={trash.trashRestore}
          archiveRequest={archiveRequest} transfers={transfers} folderFilesView={folderFilesView} transferSegment={transferSegment} cloud={cloud} upload={upload} filesNav={filesNav}
          displayModes={displayModes}
          backToSearch={backToSearch}
          tarNameManagedByServer={tarNameManagedByServer}
          onActivePageChange={setActivePage}
          onCurrentFolderChange={setCurrentFilesFolderId}
          onSessionChanged={sessionLife.handleSessionChanged}
          onContentRevision={appActions.handleContentRevision}
          onPublishFeedback={publishNotice}
          onShare={appActions.handleShareEntries}
          onSetWallpaper={onSetWallpaper}
          onTrashSucceeded={trash.handleTrashSucceeded} onUndoTrash={trash.handleUndoTrash}
          onOpenArchive={appActions.handleOpenArchive} onCloseArchive={appActions.handleCloseArchive}
          batchRename={batchRename} onBatchRename={batchRename.open}
        />
        {activePage === "pinned" ? (
          <PinnedEntriesPage
            key={session.sessionId}
            pins={localPins.pins}
            knownMeta={localPins.knownMeta}
            canUnpin={Boolean(drivePort.unpinEntry)}
            onOpen={entryActions.handleOpenPinnedEntry}
            onUnpin={(ids) => { void localPins.unpinEntries(ids); }}
            onSetWallpaper={onSetWallpaper}
          />
        ) : null}
        <WorkspaceDialogs
          activePage={activePage} sessionId={session.sessionId} accountLabel={session.accountLabel} now={now} drivePort={drivePort}
          sharePort={sharePort} shareRequest={shareRequest} onCloseShareRequest={() => setShareRequest(null)}
          onContentRevision={() => setContentRevision((n) => n + 1)}
          onSessionChanged={sessionLife.handleSessionChanged}
          cloudPort={cloudPort} canCreateCloud={canCreateCloud} canReconcileCloud={canReconcileCloud}
          settingsPort={settingsPort} accountPort={accountPort} accountSummaryState={accountSummaryState} preferences={prefs}
          libraryPort={libraryPort}
          displayModes={displayModes}
          upload={upload} cloud={cloud} logoutGuard={logoutGuard}
          closeGuard={closeGuard}
          quota={quotaDialog}
          onSubmitCloudLinks={(input) => {
            cloud.setCloudCreateOpen(false);
            runningSaves.startLinksSave({ surface: "cloud-create", target: input.target, lines: input.lines });
          }}
          restoredCloudCreate={runningSaves.activeRecord?.surface === "cloud-create" && runningSaves.activeRecord.linksInput && runningSaves.activeRecord.result?.kind === "links"
            ? {
                recordKey: runningSaves.activeRecord.key,
                target: runningSaves.activeRecord.linksInput.target,
                lines: runningSaves.activeRecord.linksInput.lines,
                items: runningSaves.activeRecord.result.items,
                onClose: runningSaves.closeActiveRecord,
                onReconcileItem: (operationId) => { void runningSaves.reconcileLink(runningSaves.activeRecord!.key, operationId); },
              }
            : null}
          onFindDuplicates={duplicatesPort && !isRestoring ? () => duplicatesFlow.open({ kind: "all" }) : undefined}
        />
        {collectionsPort && !isRestoring && collectionPickerRequest && collectionPickerRequest.sessionId === session.sessionId ? (
          <CollectionPickerHost
            port={collectionsPort}
            sessionId={session.sessionId} accountKey={session.accountLabel ?? session.sessionId}
            entryIds={collectionPickerRequest.entryIds}
            restore={collectionPickerRequest.restore}
            onClose={() => setCollectionPickerRequest(null)}
            onReopen={(ids, restore) => setCollectionPickerRequest({ sessionId: session.sessionId, entryIds: ids, restore })}
            onPublishFeedback={publishNotice}
            publishWhenFree={feedback.publishWhenFree}
          />
        ) : null}
        {trash.trashUndo?.toast && trashToastReady ? (
          <Toast key={trash.trashUndo.key} message={zhCN.files.trashedToast(trash.trashUndo.ids.length)}
            action={{ label: zhCN.files.undoAction, onClick: () => { void trash.handleUndoTrash(); } }}
            onDone={trash.clearTrashUndo} />
        ) : null}
      </SearchShell>
      {feedback.appToast ? (
        <Toast key={feedback.appToast.key} message={feedback.appToast.message} icon={feedback.appToast.icon}
          action={feedback.appToast.action} renewal={feedback.appToast.renewal} onDone={feedback.dismissAppToast} />
      ) : null}
      {/* LC-124 R3: restored failed/partial/unknown save record, or live clipboard modal (at most one visible). */}
      {restoredMagnetOutcome && runningSaves.activeRecord?.linksInput?.hit && cloudPort && canCreateCloud ? (
        <ClipboardMagnetDialog
          key={runningSaves.activeRecord.key}
          hit={runningSaves.activeRecord.linksInput.hit}
          sessionId={session.sessionId}
          port={cloudPort}
          target={runningSaves.activeRecord.linksInput.target}
          onTargetChange={cloud.setCloudTarget}
          listFolders={drivePort.listFolders}
          onOpenAdvanced={() => {
            const hit = runningSaves.activeRecord?.linksInput?.hit;
            runningSaves.closeActiveRecord();
            if (hit) {
              cloud.appendCloudGrant({
                grantId: hit.grantId,
                displayName: hit.displayName,
                kind: hit.kind === "magnet" ? "magnet" : "url",
              });
            }
          }}
          initialOutcome={restoredMagnetOutcome}
          onReconcile={(operationId) => { void runningSaves.reconcileLink(runningSaves.activeRecord!.key, operationId); }}
          onSubmit={(target) => {
            const record = runningSaves.activeRecord!;
            const hit = record.linksInput!.hit!;
            runningSaves.startLinksSave({
              key: record.key,
              surface: "magnet-card",
              target,
              hit,
              lines: [{ index: 0, kind: hit.kind === "magnet" ? "magnet" : "url", grantId: hit.grantId, displayName: hit.displayName }],
            });
          }}
          onClose={runningSaves.closeActiveRecord}
        />
      ) : runningSaves.activeRecord?.surface === "clipboard-share" && runningSaves.activeRecord.shareInput?.mode === "grant" && runningSaves.activeRecord.result?.kind === "share" ? (
        <ClipboardShareCardDialog
          key={runningSaves.activeRecord.key}
          share={{ grantId: runningSaves.activeRecord.shareInput.grantId, hasPasscode: Boolean(runningSaves.activeRecord.shareInput.passcode) }}
          sessionId={session.sessionId}
          port={activeClipSharePort}
          listFolders={drivePort.listFolders}
          initialState={{
            phase: runningSaves.activeRecord.result.status === "saved" ? "failed" : runningSaves.activeRecord.result.status,
            title: runningSaves.activeRecord.shareInput.title,
            itemCount: runningSaves.activeRecord.shareInput.itemCount,
            sizeBytes: runningSaves.activeRecord.shareInput.sizeBytes,
            passcode: runningSaves.activeRecord.shareInput.passcode,
            passcodeError: runningSaves.activeRecord.result.passcodeError === "invalid"
              ? zhCN.clipboard.sharePasscodeInvalid
              : runningSaves.activeRecord.result.passcodeError === "required"
                ? zhCN.clipboard.sharePasscodeRequired
                : null,
            target: runningSaves.activeRecord.shareInput.target,
            stayInShared: runningSaves.activeRecord.shareInput.stayInShared,
            failureReason: runningSaves.activeRecord.result.errorMessage,
            savedCount: runningSaves.activeRecord.result.savedCount,
            failedCount: runningSaves.activeRecord.result.failedCount,
            landedFolder: runningSaves.activeRecord.result.landedFolder,
            unavailableReason: runningSaves.activeRecord.result.unavailableReason,
          }}
          onSave={(input) => {
            const key = runningSaves.activeRecord!.key;
            runningSaves.startShareGrantSave({ key, ...input });
          }}
          onClose={runningSaves.closeActiveRecord}
          onOpenFolder={(folderId, folderName) => {
            runningSaves.closeActiveRecord();
            openFolderFromClipboard({ folderId, folderName });
          }}
          onViewFiles={runningSaves.closeActiveRecord}
        />
      ) : clipboard.magnetHit && cloudPort && canCreateCloud ? (
        <ClipboardMagnetDialog key={clipboard.magnetHit.grantId} hit={clipboard.magnetHit}
          sessionId={session.sessionId} port={cloudPort}
          target={cloud.cloudTarget} onTargetChange={cloud.setCloudTarget}
          listFolders={drivePort.listFolders}
          onOpenAdvanced={clipboard.openClipboardMagnetAdvanced}
          onSubmit={(target) => {
            const hit = clipboard.magnetHit!;
            clipboard.setMagnetHit(null);
            runningSaves.startLinksSave({
              surface: "magnet-card",
              target,
              hit,
              lines: [{ index: 0, kind: hit.kind === "magnet" ? "magnet" : "url", grantId: hit.grantId, displayName: hit.displayName }],
            });
          }}
          onClose={() => clipboard.setMagnetHit(null)} />
      ) : clipboard.clipboardHit ? (
        <ClipboardShareCardDialog
          key={clipboard.clipboardHit.grantId}
          share={clipboard.clipboardHit}
          sessionId={session.sessionId}
          port={activeClipSharePort}
          listFolders={drivePort.listFolders}
          onSave={(input) => {
            clipboard.setClipboardHit(null);
            runningSaves.startShareGrantSave(input);
          }}
          onClose={() => clipboard.setClipboardHit(null)}
          onOpenFolder={(folderId, folderName) => {
            clipboard.setClipboardHit(null);
            openFolderFromClipboard({ folderId, folderName });
          }}
          onViewFiles={() => clipboard.setClipboardHit(null)}
        />
      ) : null}
      {showBubble ? (
        <ScrapeBall key={`${session.sessionId}:bubble`} sessionId={session.sessionId}
          pageShown={activePage === "transfers" && transferSegment.segment === "scrape"}
          summary={transfers.queueSummary} cloudPort={canRemoveCloud ? cloudPort : undefined}
          transferPort={transferPort} folderJobsPort={folderJobsPort} canRemoveCloud={canRemoveCloud}
          onDeletePending={transfers.revokePendingDownload}
          onError={publishError}
          onChanged={() => setContentRevision((n) => n + 1)}
          onOpenCreate={appActions.handleBubbleOpenCreate}
          onOpenFull={appActions.handleBubbleOpenFull} onOpenFailed={appActions.handleBubbleOpenFailed} />
      ) : null}
    </ScrapeAppShell>
    </ScrapeJobContext.Provider>
    </SpaceNoticeContext.Provider>
    </FolderPickerContext.Provider>
    </KeyHintFormatContext.Provider>
    </ActiveSessionProvider>
  );
}
