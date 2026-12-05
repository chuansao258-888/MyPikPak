import { PinnedEntriesPage, useLocalPins } from "../features/files";
import { openDriveEntry, type OpenDriveEntryDeps } from "./openDriveEntry";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AppShell, BatchResultNotice, Button, Icon, InlineNotice, AccountCard, Toast } from "../components";
import { LoginPage, type SessionPort } from "../features/login";
import { type DriveEntry, type DrivePort, type LocalPin } from "../features/files";
import type { TransferPort } from "../features/transfers";
import { UploadMenu, type UploadPort } from "../features/uploads";
import type { TrashPort } from "../features/trash";
import { ExternalSharePage, type SharePort } from "../features/shares";
import type { CloudPort } from "../features/cloud-downloads";
import { isZipFileName, type ArchivePort } from "../features/archive";
import { FloatingBubble } from "../features/floating-bubble";
import { SearchShell, type SearchPort } from "../features/search";
import type { SettingsPort } from "../features/settings";
import {
  ClipboardMagnetDialog,
  ClipboardShareDialog,
  useClipboardMagnetDetect,
  useClipboardShareDetect,
  useExternalMagnetHandoff,
  type ClipboardPort,
} from "../features/clipboard";
import { shareCodeFromMatchedUrl, type ClipboardMagnetHit, type ClipboardShareHit } from "../domain/clipboard";
import { formatBytesCompact, useAccountSummary, type AccountPort, type AccountSummaryState } from "../features/account";
import type { HistoryEntry, HistoryPort } from "../features/history";
import { createSidebarNavItems, type AppRoute } from "./routes";
import { resolveMessage, zhCN } from "../locales/zh-CN";
import brandMarkImg from "../assets/mypikpak-mark.png";
import { useAppFeedback } from "./hooks/useAppFeedback";
import { useTrashUndo } from "./hooks/useTrashUndo";
import { useSessionLifecycle, type SessionControl } from "./hooks/useSessionLifecycle";
import { useLocalTransferCount } from "./hooks/useLocalTransferCount";
import { useLogoutGuard } from "./hooks/useLogoutGuard";
import { useCloseGuard } from "./hooks/useCloseGuard";
import { usePreferences } from "./hooks/usePreferences";
import { useDriveDisplayModes } from "./hooks/useDriveDisplayModes";
import type { WindowClosePort } from "../domain/windowClose";
import { useCloudFeed } from "./hooks/useCloudFeed";
import { useTransferHub } from "./hooks/useTransferHub";
import { useUploadFlow } from "./hooks/useUploadFlow";
import { useFilesNavigationRequest } from "./hooks/useFilesNavigationRequest";
import { useStorageRefresh, withStorageQuotaRefresh } from "./hooks/useStorageRefresh";
import { useBatchRename } from "./hooks/useBatchRename";
import { WorkspacePages } from "./WorkspacePages"; import { useCollectionMemberships } from "./hooks/useCollectionMemberships"; import { useCollectionQuickAdd } from "./hooks/useCollectionQuickAdd";
import { CollectionPickerHost } from "./CollectionPickerHost";
import { WorkspaceDialogs } from "./WorkspaceDialogs";
import { useWorkspaceFeedback } from "./hooks/useWorkspaceFeedback";
import type { WorkspacePlaybackPort } from "../ipc/playbackAdapter";
import type { CollectionsPort } from "../domain/collections";

export interface AppProps {
  sessionPort: SessionPort;
  drivePort: DrivePort;
  collectionsPort?: CollectionsPort;
  transferPort?: TransferPort;
  canDownload?: boolean;
  uploadPort?: UploadPort;
  trashPort?: TrashPort;
  sharePort?: SharePort;
  cloudPort?: CloudPort;
  canCreateCloud?: boolean;
  canListCloud?: boolean;
  canReconcileCloud?: boolean;
  canRemoveCloud?: boolean;
  archivePort?: ArchivePort;
  canArchive?: boolean;
  canExtractArchive?: boolean;
  searchPort?: SearchPort;
  now?: () => Date;
  windowLabel?: string;
  canListDrive?: boolean;
  canListTrash?: boolean;
  sessionControl?: SessionControl;
  windowClosePort?: WindowClosePort;
  settingsPort?: SettingsPort;
  clipboardPort?: ClipboardPort;
  accountPort?: AccountPort;
  tarNameManagedByServer?: boolean;
  historyPort?: HistoryPort;
  workspacePlayback?: WorkspacePlaybackPort;
  onPlayHistoryEntry?: (entry: HistoryEntry) => void;
}

export function App({
  sessionPort, drivePort, transferPort, canDownload = false, uploadPort, trashPort, sharePort,
  cloudPort, canCreateCloud = false, canListCloud = false, canReconcileCloud = false, canRemoveCloud = false,
  archivePort, canExtractArchive = false, searchPort, now, sessionControl, windowLabel,
  canListDrive = true, canListTrash = false,
  windowClosePort, settingsPort, accountPort, tarNameManagedByServer = false, historyPort, workspacePlayback, onPlayHistoryEntry,
  clipboardPort, collectionsPort,
}: AppProps) {
  const [activePage, setActivePage] = useState<AppRoute>("files");
  const [shareRequest, setShareRequest] = useState<{ sessionId: string; entries: DriveEntry[]; origin: HTMLElement | null } | null>(null);
  const [transitionKey, setTransitionKey] = useState<string>("root");
  const transitionDirection = "forward" as const;
  const [compactToolbar, setCompactToolbar] = useState<HTMLDivElement | null>(null);
  const [toolbarActionsHost, setToolbarActionsHost] = useState<HTMLDivElement | null>(null);
  const [trashRevision, setTrashRevision] = useState<number>(0);
  const [contentRevision, setContentRevision] = useState<number>(0);
  // R59-E N2 / BRW-B17: a folder opened from the cached search results offers 返回搜索结果
  // only while the files view is at that exact origin folder.
  const [filesSearchOrigin, setFilesSearchOrigin] = useState<{ folderId: string | null } | null>(null);
  const [archiveRequest, setArchiveRequest] = useState<{ fileId: string; name: string; returnPage: AppRoute } | null>(null);
  // COL-R09: one app-owned collection picker request shared by Files and search results.
  const [collectionPickerRequest, setCollectionPickerRequest] = useState<{ sessionId: string; entryIds: string[] } | null>(null);
  const canUpload = Boolean(uploadPort && transferPort);

  const clearTrashUndoRef = useRef<() => void>(() => undefined);
  const onBeforeLogoutRef = useRef<() => void>(() => undefined);
  const onSessionResetRef = useRef<() => void>(() => undefined);

  const feedback = useAppFeedback({ onBeforePublish: () => clearTrashUndoRef.current() });
  const sessionLife = useSessionLifecycle({
    sessionPort, sessionControl, windowLabel,
    enableSignedOutCard: Boolean(accountPort),
    showLoginToast: feedback.showLoginToast,
    onAuthenticatedSession: (nextId) => {
      setActivePage("files"); onSessionResetRef.current(); setTransitionKey(`${nextId}:__root__`);
    },
    onProjectionSessionChanged: (nextId) => {
      setTransitionKey(`${nextId}:__root__`); setActivePage("files"); onSessionResetRef.current(); setShareRequest(null);
    },
    onBeforeLogout: () => onBeforeLogoutRef.current(),
  });
  const { session, sessionId, isRestoring, restoreRetrying, workspace, activeSessionIdRef } = sessionLife; const searchCollectionMemberships = useCollectionMemberships(collectionsPort && sessionId ? collectionsPort : undefined, sessionId ?? ""); const searchCollectionQuickAdd = useCollectionQuickAdd(collectionsPort && !isRestoring ? collectionsPort : undefined, sessionId ?? "", session?.accountLabel ?? sessionId ?? "", feedback.publishFeedback);
  const restoringHint = restoreRetrying ? zhCN.account.restoringSessionRetrying : zhCN.account.restoringSession;
  const sidebarAccount = useAccountSummary(accountPort, sessionId ?? "", Boolean(accountPort && sessionId && !isRestoring));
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
  const prefs = usePreferences({ sessionId, settingsPort, accountPort, publishFeedback: feedback.publishFeedback });
  const displayModes = useDriveDisplayModes({ sessionId, drivePort });

  // CLIP-1: window-focus share detection (throttled ≥2 s, preference-gated).
  const [clipboardHit, setClipboardHit] = useState<ClipboardShareHit | null>(null);
  const [shareCodePrefill, setShareCodePrefill] = useState<{ code: string; passcode: string | null } | null>(null);
  useClipboardShareDetect({
    enabled: prefs.clipboardShare && !isRestoring,
    sessionId: sessionId ?? null,
    readShare: clipboardPort?.readShare,
    onFound: setClipboardHit,
  });
  const transferClipboardShare = useCallback(() => {
    if (!clipboardHit) return;
    const code = shareCodeFromMatchedUrl(clipboardHit.url);
    setClipboardHit(null);
    if (code) setShareCodePrefill({ code, passcode: clipboardHit.passcode });
  }, [clipboardHit]);

  const trash = useTrashUndo({
    sessionId, activeSessionIdRef, trashPort: quotaAwareTrashPort,
    announceApp: feedback.announceApp, setContentRevision, clearAppToast: feedback.clearAppToast,
  });
  clearTrashUndoRef.current = trash.clearTrashUndo;

  const cloud = useCloudFeed({
    sessionId, cloudPort, canListCloud: canListCloud && !isRestoring,
    publishFeedback: feedback.publishFeedback, setActivePage, setContentRevision,
    onCloudCompleted: notifyStorageChanged,
  });

  // CLIP-2c: window-focus magnet detection (throttled ≥2 s, preference-gated).
  const [magnetHit, setMagnetHit] = useState<ClipboardMagnetHit | null>(null);
  useClipboardMagnetDetect({
    enabled: prefs.clipboardMagnet && !isRestoring && canCreateCloud,
    sessionId: sessionId ?? null,
    detectMagnet: clipboardPort?.detectMagnet,
    onFound: setMagnetHit,
  });
  /** CLIP-3c: 「高级添加」hands the same grant to CloudCreateDialog. */
  const openClipboardMagnetAdvanced = useCallback(() => {
    if (!magnetHit) return;
    setMagnetHit(null);
    cloud.appendCloudGrant({ grantId: magnetHit.grantId, displayName: magnetHit.displayName });
  }, [magnetHit, cloud]);

  // MAG-1c: magnets handed over by the `magnet:` protocol go straight to the
  // create dialog (opened, never auto-submitted).
  useExternalMagnetHandoff({
    enabled: !isRestoring && canCreateCloud,
    sessionId: sessionId ?? null,
    takePendingMagnet: clipboardPort?.takePendingMagnet,
    subscribeExternalMagnet: clipboardPort?.subscribeExternalMagnet,
    onHit: (hit) => cloud.appendCloudGrant({ grantId: hit.grantId, displayName: hit.displayName }),
  });
  const transfers = useTransferHub({
    sessionId, activeSessionIdRef, transferPort, canDownload, canUpload, cloudPort, canListCloud,
    cloudSnapshot: cloud.cloudSnapshot.snapshot, askBeforeDownload: prefs.askBeforeDownload,
    setActivePage, setContentRevision, onUploadCompleted: notifyStorageChanged,
    onEnqueuedNotice: feedback.publishFeedback,
  });
  onSessionResetRef.current = () => { transfers.setTransferNotice(null); transfers.setDownloadRequest(null); };
  useEffect(() => { setArchiveRequest(null); setFilesSearchOrigin(null); setClipboardHit(null); setMagnetHit(null); setShareCodePrefill(null); }, [sessionId]);

  const { readLocalTransferCount } = useLocalTransferCount({ activeSessionIdRef, queue: transfers.queue, sessionId });
  const logoutGuard = useLogoutGuard({
    sessionId, activeSessionIdRef, transferPort, queue: transfers.queue,
    transferSnapshotReady: transfers.transferSnapshotReady, queueSummary: transfers.queueSummary,
    readLocalTransferCount, logoutInFlightRef: sessionLife.logoutInFlight, confirmZero: Boolean(accountPort),
    onPerformLogout: sessionLife.handleLogout,
  });
  const closeGuard = useCloseGuard({ sessionId, activeSessionIdRef, windowClosePort, readLocalTransferCount, abandonLogout: logoutGuard.abandonLogout });
  onBeforeLogoutRef.current = () => { logoutGuard.resetLogoutGuard(); trash.clearTrashState(); };

  const upload = useUploadFlow({
    sessionId, activeSessionIdRef, uploadPort, drivePort, activePage, transitionKey,
    announceApp: feedback.announceApp, publishFeedback: feedback.publishFeedback, setActivePage,
    handleSessionChanged: sessionLife.handleSessionChanged,
    setTransferNotice: transfers.setTransferNotice, setQueueKind: transfers.setQueueKind,
    setTransferFilter: transfers.setTransferFilter, setTransferEpoch: transfers.setTransferEpoch,
  });
  const filesNav = useFilesNavigationRequest({
    sessionId, activeSessionIdRef, activePage, drivePort, setActivePage,
    handleSessionChanged: sessionLife.handleSessionChanged,
  });
  const localPins = useLocalPins(isRestoring ? undefined : sessionId, drivePort);
  const mediaFeedback = useWorkspaceFeedback({
    sessionId, activeSessionIdRef, workspacePlayback, drivePort, setActivePage,
    onShare: (entries, origin) => setShareRequest({ sessionId: sessionId!, entries, origin }),
    onDownload: transfers.handleDownload,
    publishFeedback: feedback.publishFeedback,
    onSessionChanged: sessionLife.handleSessionChanged,
    onContentChanged: () => setContentRevision((n) => n + 1),
  });

  const handleTrashNav = useCallback(() => {
    trash.clearTrashRestoreNotice();
    setActivePage("trash");
    setTrashRevision((n) => n + 1);
  }, [trash]);
  const handleBubbleOpenCreate = (origin: HTMLElement | null) => {
    if (cloudPort && canCreateCloud) { cloud.openCloudCreate(origin); return; }
    if (!cloud.openCloudTasks()) setActivePage("transfers");
  };
  const handleBubbleOpenFull = (tab: "cloud" | "upload" | "completed") => {
    if (tab === "cloud") { if (!cloud.openCloudTasks()) setActivePage("transfers"); return; }
    if (tab === "upload") {
      if (canUpload && transferPort) transfers.setQueueKind("upload");
      transfers.setTransferFilter("active"); transfers.setTransferEpoch((n) => n + 1); setActivePage("transfers"); return;
    }
    if (transferPort || cloudPort) transfers.openTransfersQueue("download", "active");
  };
  const handleBubbleOpenFailed = (kind: "cloud" | "upload" | "download") => {
    if (kind === "cloud") { if (!cloud.openCloudTasks("failed")) setActivePage("transfers"); return; }
    if ((kind === "upload" && (!canUpload || !transferPort)) || (kind === "download" && !transferPort)) return;
    transfers.openTransfersQueue(kind, "failed");
  };
  const handleOpenArchive = useCallback((entry: { id: string; name: string }) => {
    if (!archivePort || !isZipFileName(entry.name)) return;
    setArchiveRequest({ fileId: entry.id, name: entry.name, returnPage: activePage === "archive" ? "files" : activePage });
    setActivePage("archive");
  }, [archivePort, activePage]);
  const handleCloseArchive = useCallback(() => {
    setArchiveRequest((current) => {
      setActivePage(current?.returnPage ?? "files");
      return null;
    });
  }, []);
  const handleContentRevision = useCallback(() => setContentRevision((n) => n + 1), []);
  const batchRename = useBatchRename({ sessionId: sessionId ?? null, drivePort, siblingNames: searchPort?.siblingNames, onContentRevision: handleContentRevision });
  const handleShareEntries = useCallback((entries: DriveEntry[], origin: HTMLElement | null) => {
    const currentSessionId = activeSessionIdRef.current;
    if (currentSessionId) setShareRequest({ sessionId: currentSessionId, entries, origin });
  }, [activeSessionIdRef]);
  const handlePlayHistoryEntry = useMemo(
    () => onPlayHistoryEntry ?? (workspacePlayback ? (entry: HistoryEntry) => { void mediaFeedback.openMediaEntry(entry.entryId, true, entry.category); } : undefined),
    [onPlayHistoryEntry, workspacePlayback, mediaFeedback.openMediaEntry],
  );
  const handleOpenMedia = useMemo(
    () => (workspacePlayback ? (entry: { id: string; name: string; category: string }) => { void mediaFeedback.openMediaEntry(entry.id, false, entry.category); } : undefined),
    [workspacePlayback, mediaFeedback.openMediaEntry],
  );
  const entryOpenDeps = useMemo<OpenDriveEntryDeps>(() => ({
    sessionId: sessionId ?? null,
    getEntry: drivePort.getEntry,
    activeSessionIdRef,
    canPlayMedia: Boolean(workspacePlayback),
    openMediaEntry: mediaFeedback.openMediaEntry,
    setFilesNavigate: filesNav.setFilesNavigate,
    clearFilesSearchOrigin: () => setFilesSearchOrigin(null),
    openFilesPage: () => setActivePage("files"),
  }), [sessionId, drivePort, activeSessionIdRef, workspacePlayback, mediaFeedback.openMediaEntry, filesNav.setFilesNavigate]);
  const handleOpenPinnedEntry = useCallback((pin: LocalPin) => {
    openDriveEntry(entryOpenDeps, { id: pin.entryId, kind: pin.entryKind, category: pin.category }, (code) => {
      if (code === "drive_not_found" || code === "not_found") {
        void localPins.unpinEntries([pin.entryId]);
        feedback.publishFeedback("固定的项目已不存在，正在移除固定。", "alert");
      } else feedback.publishFeedback("无法打开固定的项目，请重试。", "alert");
    });
  }, [entryOpenDeps, localPins.unpinEntries, feedback.publishFeedback]);
  const handleRevealCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, entry, () => feedback.publishFeedback("无法打开所在文件夹，请重试。", "alert"), true);
  }, [entryOpenDeps, feedback.publishFeedback]);
  const handleOpenCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, { id: entry.id, kind: entry.kind, category: entry.category }, (code) => {
      feedback.publishFeedback(code === "drive_not_found" || code === "not_found" ? "该项目在云盘中已不存在。" : "无法打开，请重试。", "alert");
    });
  }, [entryOpenDeps, feedback.publishFeedback]);
  const backToSearch = useMemo(() => (
    filesSearchOrigin
      ? {
          originFolderId: filesSearchOrigin.folderId,
          onBack: () => { setFilesSearchOrigin(null); setActivePage("search"); },
          onClear: () => setFilesSearchOrigin(null),
        }
      : undefined
  ), [filesSearchOrigin]);
  const openCollectionPicker = useCallback((entryIds: string[]) => {
    if (sessionId) setCollectionPickerRequest({ sessionId, entryIds });
  }, [sessionId]);

  const hasCloud = Boolean(cloudPort && (canCreateCloud || canListCloud));
  const showBubble = hasCloud || canUpload || Boolean(transferPort && canDownload);

  if (workspace && windowLabel === "workspace" && !session) return null;
  if (!session || !workspace) {
    return (
      <>
        <LoginPage
          key={`login:${sessionLife.loginNotice?.code ?? "clean"}`}
          sessionPort={sessionPort}
          initialNotice={sessionLife.loginNotice}
          signedOutReason={sessionLife.signedOutReason}
          onAuthenticated={sessionLife.handleAuthenticated}
        />
        {sessionControl && (sessionLife.logoutFailure || sessionLife.restoreFailed) ? (
          <div style={{ position: "fixed", bottom: 24, right: 24, zIndex: 2 }}>
            <InlineNotice
              tone="error"
              message={sessionLife.logoutFailure ? zhCN.logout.failure : zhCN.files.restoreSessionFailed}
              action={sessionLife.logoutFailure ? (
                <Button variant="secondary" disabled={sessionLife.retryingLogout}
                  onClick={() => sessionLife.retryLogout(sessionLife.logoutFailure!.revision)}>
                  {zhCN.logout.retryAction}
                </Button>
              ) : undefined}
            />
          </div>
        ) : null}
      </>
    );
  }

  return (
    <AppShell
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
      storageQuota={accountPort ? <AccountCard
        storage={sidebarAccount.summary?.quota?.storage ?? null}
        storageLabel={zhCN.account.storageQuotaLabel}
        usedLabel={sidebarAccount.summary?.quota?.storage ? formatBytesCompact(sidebarAccount.summary.quota.storage.usedBytes) : ""}
        totalLabel={sidebarAccount.summary?.quota?.storage ? formatBytesCompact(sidebarAccount.summary.quota.storage.totalBytes) : ""}
        usedSuffix={zhCN.account.usedSuffix}
        settingsLabel={zhCN.account.settingsLabel}
        placeholderLabel={zhCN.account.quotaPlaceholder} accountLabel={zhCN.account.accountCardLabel}
        displayName={sidebarAccount.summary?.accountLabel ?? session.accountLabel}
        restoringStatus={isRestoring ? restoringHint : undefined}
        onOpenAccount={prefs.openAccount} onOpenSettings={settingsPort ? prefs.openSettings : undefined}
      /> : undefined}
      navItems={createSidebarNavItems({
        activePage,
        canListFacet: Boolean(drivePort.listFacet),
        hasTransfers: Boolean(transferPort),
        transferBadge: (transfers.queueSummary?.download?.activeCount ?? 0) + (transfers.queueSummary?.upload?.activeCount ?? 0),
        showTrash: canListTrash && Boolean(trashPort),
        canListShares: Boolean(sharePort?.list),
        hasHistory: Boolean(historyPort),
        hasCollections: Boolean(collectionsPort),
        hasPins: Boolean(drivePort.listPins) && (localPins.pins.length > 0 || activePage === "pinned"),
        onFiles: () => { setFilesSearchOrigin(null); filesNav.handleFilesNav(); },
        onTransfers: transfers.handleTransfersNav,
        onTrash: handleTrashNav,
        onNavigate: (page) => {
          if (page === "recent" || page === "starred") {
            setFilesSearchOrigin(null);
            filesNav.handleFacetNav(page);
            return;
          }
          setFilesSearchOrigin(null);
          setActivePage(page);
        },
      })}
      toolbarLeading={searchPort ? <div id="mp-search-toolbar-slot" /> : (
        <span className="mp-toolbar-account" title={session.accountLabel}>{session.accountLabel}</span>
      )}
      toolbarTrailing={<>
        <div className="mp-toolbar-trailing-group">
          <div ref={setToolbarActionsHost} />
          <div className="mp-compact-sort-host" ref={setCompactToolbar} />
        </div>
        {cloudPort && canCreateCloud ? (
          <Button variant="secondary" className="mp-toolbar-action" disabled={isRestoring}
            title={isRestoring ? restoringHint : undefined}
            onClick={(event) => cloud.openCloudCreate(event.currentTarget)}>
            <Icon name="download" size={20} />
            <span>{zhCN.cloud.entry}</span>
          </Button>
        ) : null}
        {canUpload ? <UploadMenu disabled={upload.uploadBusy || isRestoring} title={isRestoring ? restoringHint : undefined} onPick={(mode) => void upload.pickUpload(mode)} /> : null}
        {!accountPort ? (
          <Button variant="secondary" className="mp-toolbar-action" disabled={logoutGuard.logoutPending}
            title={zhCN.shell.logoutAccount(session.accountLabel)}
            onClick={(event) => logoutGuard.requestLogout(event.currentTarget)}>
            <Icon name="logout" size={20} />
            <span>{zhCN.shell.logout}</span>
          </Button>
        ) : null}
      </>}
      transitionKey={["transfers", "trash", "shares", "cloud", "archive", "recent", "starred", "pinned", "search", "external", "history"].includes(activePage)
        ? `${session.sessionId}:${activePage}` : transitionKey}
      transitionDirection={transitionDirection}
    >
      <SearchShell
        activePage={activePage}
        sessionId={session.sessionId}
        searchPort={searchPort}
        drivePort={drivePort}
        shareResolve={sharePort?.resolve}
        clipboardSharePrefill={shareCodePrefill}
        canDownload={Boolean(transferPort && canDownload)}
        onNavigate={setActivePage}
        onOpenFolder={(folderId, folderName) => {
          setFilesSearchOrigin({ folderId });
          if (folderId === null) { filesNav.setRootResetSignal((n) => n + 1); return; }
          filesNav.handleOpenExtractFolder(folderId, folderName);
        }}
        onOpenLocation={drivePort.getEntry ? (hit) => openDriveEntry(entryOpenDeps, hit, () => {
          feedback.publishFeedback("无法打开所在文件夹，请重试。", "alert");
        }, (folderId) => setFilesSearchOrigin({ folderId })) : undefined}
        onShare={sharePort?.create && !isRestoring ? handleShareEntries : undefined}
        moveToTrash={!isRestoring ? quotaAwareTrashPort?.moveToTrash : undefined}
        onTrashSucceeded={trashPort?.restore && !isRestoring ? trash.handleTrashSucceeded : undefined}
        onUndoTrash={trashPort?.restore && !isRestoring ? trash.handleUndoTrash : undefined}
        canUndoTrash={Boolean(trash.trashUndo)}
        reconcileTrashMutation={!isRestoring ? trashPort?.reconcileMutation : undefined}
        onPublishFeedback={feedback.publishFeedback}
        onContentRevision={() => setContentRevision((n) => n + 1)}
        onOpenMedia={workspacePlayback ? (entry) => void mediaFeedback.openMediaEntry(entry.id, false, entry.category) : undefined}
        openingEntryIds={mediaFeedback.openingEntryIds}
        onDownload={transfers.handleDownload}
        onAddToCollections={collectionsPort && !isRestoring ? openCollectionPicker : undefined} collectionMemberships={searchCollectionMemberships.badges} onVisibleCollectionEntriesChange={searchCollectionMemberships.onVisibleEntriesChange} recentCollections={searchCollectionQuickAdd.recent} onQuickAddToCollection={(ids, collectionId) => { void searchCollectionQuickAdd.quickAdd(ids, collectionId); }}
        onBatchRename={batchRename.open}
        onSessionChanged={sessionLife.handleSessionChanged}
        now={now}
        displayModes={displayModes}
        renderExternalShare={({ code, token, onBack }) => (
          <ExternalSharePage
            key={`${session.sessionId}:external:${token}`}
            sessionId={session.sessionId}
            shareCode={code}
            port={sharePort!}
            listFolders={drivePort.listFolders}
            onBack={onBack}
            onContentRevision={() => setContentRevision((n) => n + 1)}
            onSessionChanged={sessionLife.handleSessionChanged}
            onPublishFeedback={(message, action) => feedback.publishFeedback(message, "check", action)}
          />
        )}
      >
        {feedback.toastSession === session.sessionId ? (
          <div className="mp-login-toast mp-glass" role="status"><Icon name="check" size={18} />{zhCN.files.loginSuccess}</div>
        ) : null}
        <div className="mp-sr-only" aria-live="polite">
          {feedback.appAnnouncement ? <span key={feedback.appAnnouncement.key}>{feedback.appAnnouncement.text}</span> : null}
        </div>
        {sessionLife.restoreFailed ? <InlineNotice tone="error" message={zhCN.files.restoreFailed} /> : null}
        {trash.trashRestoreNotice?.kind === "unknown" ? (
          <BatchResultNotice key={trash.trashRestoreNotice.key}
            results={trash.trashRestoreNotice.results}
            groupSucceededLabel={zhCN.files.batchSucceededLabel} groupFailedLabel={zhCN.files.batchFailedLabel}
            groupUnknownLabel={zhCN.files.batchUnknownLabel} retryFailedLabel={zhCN.files.retryFailedLabel}
            reconcileLabel={zhCN.files.reconcileLabel} closeLabel={zhCN.files.openTrashAction}
            onReconcile={trashPort?.reconcileMutation ? () => { void trash.reconcileTrashRestore(); } : undefined}
            onClose={handleTrashNav} />
        ) : trash.trashRestoreNotice ? (
          <InlineNotice tone="error"
            message={trash.trashRestoreNotice.kind === "missing" ? zhCN.files.trashUndoMissingParent : zhCN.files.trashUndoFailed}
            action={<Button variant="secondary" size="sm" onClick={handleTrashNav}>{zhCN.files.openTrashAction}</Button>} />
        ) : null}
        {upload.uploadError && !upload.draft ? <InlineNotice tone="error" message={resolveMessage(upload.uploadError.messageKey)} /> : null}
        <WorkspacePages
          collectionsPort={collectionsPort}
          openCollectionPicker={collectionsPort && !isRestoring ? openCollectionPicker : undefined}
          localPins={drivePort.listPins && drivePort.pinEntry && drivePort.unpinEntry ? localPins : undefined}
          activePage={activePage} sessionId={session.sessionId} isRestoring={isRestoring} now={now} drivePort={drivePort}
          canListDrive={canListDrive} transferPort={transferPort} canDownload={canDownload} canUpload={canUpload}
          uploadPort={uploadPort} trashPort={quotaAwareTrashPort} canListTrash={canListTrash} sharePort={sharePort}
          cloudPort={cloudPort} canCreateCloud={canCreateCloud} canListCloud={canListCloud}
          canReconcileCloud={canReconcileCloud} canRemoveCloud={canRemoveCloud} archivePort={archivePort}
          canExtractArchive={canExtractArchive} historyPort={historyPort}
          historyReloadToken={mediaFeedback.historyReloadToken}
          onPlayHistoryEntry={handlePlayHistoryEntry}
          onOpenMedia={handleOpenMedia}
          onOpenCollectionEntry={handleOpenCollectionEntry}
          onRevealCollectionEntry={handleRevealCollectionEntry}
          accountLabel={session.accountLabel}
          openingEntryIds={mediaFeedback.openingEntryIds}
          hostActionRequest={mediaFeedback.hostActionRequest}
          onHostActionConsumed={mediaFeedback.consumeHostActionRequest}
          compactToolbar={compactToolbar} toolbarActionsHost={toolbarActionsHost}
          contentRevision={contentRevision} trashRevision={trashRevision} canUndoTrash={Boolean(trash.trashUndo)}
          archiveRequest={archiveRequest} transfers={transfers} cloud={cloud} upload={upload} filesNav={filesNav}
          displayModes={displayModes}
          backToSearch={backToSearch}
          tarNameManagedByServer={tarNameManagedByServer}
          onActivePageChange={setActivePage}
          onSessionChanged={sessionLife.handleSessionChanged}
          onContentRevision={handleContentRevision}
          onPublishFeedback={feedback.publishFeedback}
          onShare={handleShareEntries}
          onTrashSucceeded={trash.handleTrashSucceeded} onUndoTrash={trash.handleUndoTrash}
          onOpenArchive={handleOpenArchive} onCloseArchive={handleCloseArchive}
          batchRename={batchRename} onBatchRename={batchRename.open}
        />
        {activePage === "pinned" ? (
          <PinnedEntriesPage
            key={session.sessionId}
            pins={localPins.pins}
            canUnpin={Boolean(drivePort.unpinEntry)}
            onOpen={handleOpenPinnedEntry}
            onUnpin={(ids) => { void localPins.unpinEntries(ids); }}
          />
        ) : null}
        <WorkspaceDialogs
          activePage={activePage} sessionId={session.sessionId} accountLabel={session.accountLabel} now={now} drivePort={drivePort}
          sharePort={sharePort} shareRequest={shareRequest} onCloseShareRequest={() => setShareRequest(null)}
          onContentRevision={() => setContentRevision((n) => n + 1)}
          onSessionChanged={sessionLife.handleSessionChanged}
          cloudPort={cloudPort} canCreateCloud={canCreateCloud} canReconcileCloud={canReconcileCloud}
          settingsPort={settingsPort} accountPort={accountPort} accountSummaryState={accountSummaryState} preferences={prefs}
          displayModes={displayModes}
          upload={upload} cloud={cloud} logoutGuard={logoutGuard}
          closeGuard={closeGuard}
        />
        {collectionsPort && !isRestoring && collectionPickerRequest && collectionPickerRequest.sessionId === session.sessionId ? (
          <CollectionPickerHost
            port={collectionsPort}
            sessionId={session.sessionId} accountKey={session.accountLabel ?? session.sessionId}
            entryIds={collectionPickerRequest.entryIds}
            onClose={() => setCollectionPickerRequest(null)}
          />
        ) : null}
        {trash.trashUndo?.toast ? (
          <Toast key={trash.trashUndo.key} message={zhCN.files.trashedToast(trash.trashUndo.ids.length)}
            action={{ label: zhCN.files.undoAction, onClick: () => { void trash.handleUndoTrash(); } }}
            onDone={trash.clearTrashUndo} />
        ) : null}
      </SearchShell>
      {feedback.appToast ? (
        <Toast key={feedback.appToast.key} message={feedback.appToast.message} icon={feedback.appToast.icon}
          action={feedback.appToast.action} onDone={feedback.dismissAppToast} />
      ) : null}
      {/* CLIP-3a: one clipboard modal at a time, magnet first; a pending share
          hit shows once the magnet dialog is dismissed. */}
      {magnetHit && cloudPort && canCreateCloud ? (
        <ClipboardMagnetDialog hit={magnetHit} sessionId={session.sessionId} port={cloudPort}
          target={cloud.cloudTarget} onTargetChange={cloud.setCloudTarget}
          listFolders={drivePort.listFolders}
          onOpenAdvanced={openClipboardMagnetAdvanced}
          onOpenTasks={() => { setMagnetHit(null); cloud.openCloudTasks("active"); }}
          onClose={() => setMagnetHit(null)} />
      ) : clipboardHit ? (
        <ClipboardShareDialog hit={clipboardHit} sessionId={session.sessionId}
          resolve={sharePort} onTransfer={transferClipboardShare}
          onClose={() => setClipboardHit(null)} />
      ) : null}
      {showBubble ? (
        <FloatingBubble key={`${session.sessionId}:bubble`} sessionId={session.sessionId}
          summary={transfers.queueSummary} cloudPort={canRemoveCloud ? cloudPort : undefined}
          transferPort={transferPort} canRemoveCloud={canRemoveCloud}
          onChanged={() => setContentRevision((n) => n + 1)}
          onOpenCreate={handleBubbleOpenCreate}
          onOpenFull={handleBubbleOpenFull} onOpenFailed={handleBubbleOpenFailed} />
      ) : null}
    </AppShell>
  );
}
