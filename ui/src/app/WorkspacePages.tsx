import { lazy, memo, Suspense, useEffect, useState } from "react";
import type { IconName } from "../components";
import { BatchResultNotice, InlineNotice, type BreadcrumbItem as Breadcrumb } from "../components";
import { ArchivePreviewPage, type ArchivePort } from "../features/archive";
import { CloudTasksPage, type CloudPort } from "../features/cloud-downloads";
import { FilesPage, type DriveDisplayModesController, type DriveEntry, type DrivePort, type DrivePortError, type TrashUndoResult } from "../features/files";
import type { HistoryEntry, HistoryPort } from "../features/history";
import { SharesPage, type SharePort } from "../features/shares";
import { DownloadConfirmDialog, TransfersPage, type TransferPort, type TransferTask } from "../features/transfers";
import type { TrashPort } from "../features/trash";
import { UploadAdmissionNotice, type UploadMode, type UploadPort } from "../features/uploads";
import type { useCloudFeed } from "./hooks/useCloudFeed";
import type { useFilesNavigationRequest } from "./hooks/useFilesNavigationRequest";
import type { useTransferHub } from "./hooks/useTransferHub";
import type { useUploadFlow } from "./hooks/useUploadFlow";
import type { AppRoute } from "./routes";
import type { CollectionsPort } from "../domain/collections";
import type { BatchRenameController, BatchRenameOpenRequest } from "../domain/batchRename";
import type { DuplicateScope, DuplicatesPort } from "../domain/duplicates";
import { DuplicatesView } from "../features/duplicates";
import { BatchRenameDialog, ProgressView } from "../features/batch-rename";
import { zhCN } from "../locales/zh-CN";
import { useCollectionMemberships } from "./hooks/useCollectionMemberships";
import { useCollectionQuickAdd } from "./hooks/useCollectionQuickAdd";
import { useCollectionSidebarDrop } from "./hooks/useCollectionSidebarDrop";

// PERF-R9-02: keep FilesPage eager for instant first paint; lazy-load secondary routes.
const loadCollections = () => import("../features/collections");
const loadHistory = () => import("../features/history");
const loadTrash = () => import("../features/trash");

const CollectionsPage = lazy(() => loadCollections().then((m) => ({ default: m.CollectionsPage })));
const HistoryPage = lazy(() => loadHistory().then((m) => ({ default: m.HistoryPage })));
const TrashPage = lazy(() => loadTrash().then((m) => ({ default: m.TrashPage })));

export interface WorkspacePagesProps {
  collectionsPort?: CollectionsPort;
  duplicatesPort?: DuplicatesPort;
  duplicatesScope: DuplicateScope | null;
  onOpenDuplicates: (scope: DuplicateScope) => void;
  onBackDuplicates: () => void;
  /** COL-R09: the App-owned shared collections picker (single dialog owner). */
  openCollectionPicker?: (entryIds: string[]) => void;
  localPins?: ReturnType<typeof import("../features/files").useLocalPins>;
  activePage: AppRoute;
  sessionId: string;
  isRestoring?: boolean;
  now?: () => Date;
  drivePort: DrivePort;
  canListDrive: boolean;
  transferPort?: TransferPort;
  canDownload: boolean;
  canUpload: boolean;
  uploadPort?: UploadPort;
  trashPort?: TrashPort;
  canListTrash: boolean;
  sharePort?: SharePort;
  cloudPort?: CloudPort;
  canCreateCloud: boolean;
  canListCloud: boolean;
  canReconcileCloud: boolean;
  canRemoveCloud: boolean;
  tarNameManagedByServer: boolean;
  archivePort?: ArchivePort;
  canExtractArchive: boolean;
  historyPort?: HistoryPort;
  historyReloadToken?: number;
  onPlayHistoryEntry?: (entry: HistoryEntry) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  /** COL-R10-02: shared open path (media → player, folder → Files, other file → its location). */
  onOpenCollectionEntry?: (entry: DriveEntry) => void;
  onRevealCollectionEntry?: (entry: DriveEntry) => void;
  accountLabel?: string;
  /** M8-R98b-2: entries whose player open has not been revealed yet. */
  openingEntryIds?: ReadonlySet<string>;
  hostActionRequest?: { token: number; action: string; entry: DriveEntry } | null;
  onHostActionConsumed?: () => void;
  compactToolbar: HTMLDivElement | null;
  toolbarActionsHost: HTMLDivElement | null;
  contentRevision: number;
  trashRevision: number;
  canUndoTrash: boolean;
  archiveRequest: { fileId: string; name: string } | null;
  transfers: ReturnType<typeof useTransferHub>;
  cloud: ReturnType<typeof useCloudFeed>;
  upload: ReturnType<typeof useUploadFlow>;
  filesNav: ReturnType<typeof useFilesNavigationRequest>;
  displayModes?: DriveDisplayModesController;
  /** R59-E N2 / BRW-B17: set while the folder view was opened from the cached search results. */
  backToSearch?: { originFolderId: string | null; onBack: () => void; onClear: () => void };
  onActivePageChange: (page: AppRoute) => void;
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onContentRevision: () => void;
  onPublishFeedback: (
    message: string,
    icon?: IconName,
    action?: { label: string; onClick: () => void },
    onDone?: () => void,
  ) => void;
  onShare: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onTrashSucceeded: (entryIds: string[], options: { toast: boolean }) => void;
  onUndoTrash: () => Promise<TrashUndoResult>;
  onOpenArchive: (entry: { id: string; name: string }) => void;
  onCloseArchive: () => void;
  /** BRN-01/BRN-06: App-owned batch rename executor plus its source entry callback. */
  batchRename: BatchRenameController;
  onBatchRename: (request: BatchRenameOpenRequest) => void;
}

export const WorkspacePages = memo(function WorkspacePages({
  collectionsPort,
  duplicatesPort,
  duplicatesScope,
  onOpenDuplicates,
  onBackDuplicates,
  openCollectionPicker,
  localPins,
  activePage,
  sessionId,
  isRestoring = false,
  now,
  drivePort,
  canListDrive,
  transferPort,
  canDownload,
  canUpload,
  uploadPort,
  trashPort,
  canListTrash,
  sharePort,
  cloudPort,
  canCreateCloud,
  canListCloud,
  canReconcileCloud,
  canRemoveCloud,
  tarNameManagedByServer,
  archivePort,
  canExtractArchive,
  historyPort,
  historyReloadToken = 0,
  onPlayHistoryEntry,
  onOpenMedia,
  onOpenCollectionEntry,
  onRevealCollectionEntry,
  accountLabel,
  openingEntryIds,
  hostActionRequest,
  onHostActionConsumed,
  compactToolbar,
  toolbarActionsHost,
  contentRevision,
  trashRevision,
  canUndoTrash,
  archiveRequest,
  transfers,
  cloud,
  upload,
  filesNav,
  displayModes,
  backToSearch,
  onActivePageChange,
  onSessionChanged,
  onContentRevision,
  onPublishFeedback,
  onShare,
  onTrashSucceeded,
  onUndoTrash,
  onOpenArchive,
  onCloseArchive,
  batchRename,
  onBatchRename,
}: WorkspacePagesProps) {
  const collectionMemberships = useCollectionMemberships(collectionsPort, sessionId);
  const collectionQuickAdd = useCollectionQuickAdd(collectionsPort, sessionId, accountLabel ?? sessionId, onPublishFeedback);
  useCollectionSidebarDrop(openCollectionPicker);
  const { queue, transferNotice, queueKind, transferFilter, transferEpoch, downloadRequest } = transfers;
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
  const batchNoticeItems = batchResults.map((result) => ({
    entryId: result.entryId,
    name: result.outcome === "succeeded"
      ? batchRename.summary?.kind === "undo" ? result.originalName : result.newName
      : result.originalName,
    outcome: result.outcome,
  }));

  // PERF-R9-02: prefetch secondary chunks during idle time after first paint (skipped in test).
  useEffect(() => {
    if (import.meta.env.MODE === "test") return;
    const prefetch = () => {
      void loadCollections().catch(() => undefined);
      void loadTrash().catch(() => undefined);
      void loadHistory().catch(() => undefined);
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

  return (
    <Suspense fallback={null}>
      {activePage === "transfers" && queue ? (
        <>
          {transferNotice ? <InlineNotice tone="warning" message={transferNotice} /> : null}
          {/* §9: a fully accepted upload is T0/T1 (transfers page + badge); only rejections get the T3 card. */}
          {queueKind === "upload" && upload.uploadAdmission && upload.uploadAdmission.items.some((item) => !item.uploadId && !item.emptyDirectory) ? (
            <UploadAdmissionNotice result={upload.uploadAdmission} onClose={() => upload.setUploadAdmission(null)} />
          ) : null}
          <TransfersPage
            key={`${sessionId}:${queueKind}:${transferEpoch}`}
            sessionId={sessionId}
            transferPort={queue}
            canDownload={canDownload}
            canUpload={canUpload}
            queueKind={queueKind}
            initialFilter={transferFilter}
            onQueueChange={(kind) => {
              transfers.setTransferFilter(undefined);
              transfers.setQueueKind(kind);
            }}
            onReselectUpload={canUpload ? (task: TransferTask) => void upload.pickUpload("files", task) : undefined}
            onReconcileUpload={uploadPort?.reconcileUpload
              ? (id) => uploadPort.reconcileUpload!({ uploadId: id, expectedSessionId: sessionId })
              : undefined}
            now={now}
            onSessionChanged={onSessionChanged}
            onBackToFiles={() => {
              transfers.setTransferNotice(null);
              onActivePageChange("files");
            }}
          />
        </>
      ) : (
        <div className="mp-files-keepalive" style={{ display: inFilesGroup ? undefined : "none" }}>
          <FilesPage
            onAddToCollections={openCollectionPicker}
            recentCollections={collectionQuickAdd.recent}
            onQuickAddToCollection={(entryIds, collectionId) => { void collectionQuickAdd.quickAdd(entryIds, collectionId); }}
            collectionMemberships={collectionMemberships.badges}
            onVisibleCollectionEntriesChange={collectionMemberships.onVisibleEntriesChange}
            localPins={localPins}
            active={inFilesGroup}
            key={sessionId}
            facet={activePage === "recent" ? "recent" : activePage === "starred" ? "starred" : null}
            backToSearch={activePage === "files" ? backToSearch : undefined}
            displayModes={displayModes}
            sessionId={sessionId}
            drivePort={drivePort}
            canList={canListDrive}
            compactToolbar={inFilesGroup ? compactToolbar : null}
            now={now}
            rootResetSignal={filesNav.rootResetSignal}
            onUpload={canUpload && !isRestoring ? (mode: UploadMode) => void upload.pickUpload(mode) : undefined}
            onSessionChanged={onSessionChanged}
            onDownload={transferPort && canDownload && !isRestoring ? transfers.handleDownload : undefined}
            onShare={sharePort?.create && !isRestoring ? onShare : undefined}
            toolbarActionsHost={inFilesGroup ? toolbarActionsHost : null}
            contentRevision={contentRevision}
            moveToTrash={!isRestoring ? trashPort?.moveToTrash : undefined}
            onTrashSucceeded={trashPort?.restore && !isRestoring ? onTrashSucceeded : undefined}
            onUndoTrash={trashPort?.restore && !isRestoring ? onUndoTrash : undefined}
            canUndoTrash={canUndoTrash}
            onPublishFeedback={onPublishFeedback}
            reconcileTrashMutation={!isRestoring ? trashPort?.reconcileMutation : undefined}
            onOpenArchive={archivePort && !isRestoring ? onOpenArchive : undefined}
            onOpenMedia={onOpenMedia}
            openingEntryIds={openingEntryIds}
            hostActionRequest={hostActionRequest}
            onHostActionConsumed={onHostActionConsumed}
            navigateRequest={filesNav.filesNavigate as { token: number; path: Breadcrumb[]; selectEntryId?: string } | null}
            onNavigateConsumed={() => filesNav.setFilesNavigate(null)}
            tarTasks={cloud.visibleTarTasks}
            createTarPack={cloudPort?.createTarPack && cloudPort?.getTarStatus && canListCloud && !isRestoring ? cloudPort.createTarPack : undefined}
            tarNameManagedByServer={tarNameManagedByServer}
            getTarStatus={cloudPort?.getTarStatus}
            onTarStatusResolved={(operationId, snapshot) => {
              if (snapshot.operationId !== operationId) return;
              cloud.setTarOverrides((previous) => ({ ...previous, [operationId]: snapshot }));
            }}
            onRemoveTarTask={(operationId) => cloud.setDismissedTarIds((previous) => new Set(previous).add(operationId))}
            onBatchRename={onBatchRename}
            onFindDuplicates={duplicatesPort && !isRestoring ? onOpenDuplicates : undefined}
          />
        </div>
      )}
      {duplicatesPort && duplicatesScope ? <div className="mp-duplicates-keepalive" style={{ display: activePage === "duplicates" ? "flex" : "none", flex: "1 1 auto", minHeight: 0 }} aria-hidden={activePage !== "duplicates" || undefined} inert={activePage !== "duplicates"}>
        <DuplicatesView key={`${sessionId}:${duplicatesScope.kind}:${duplicatesScope.kind === "folder" ? duplicatesScope.id : duplicatesScope.kind === "entries" ? duplicatesScope.ids.join(",") : "all"}`} port={duplicatesPort} drivePort={drivePort} sessionId={sessionId} scope={duplicatesScope} active={activePage === "duplicates"} onBack={onBackDuplicates} onContentRevision={onContentRevision} onOpenFolder={(entry) => { if (entry.parentId) filesNav.handleOpenExtractFolder(entry.parentId, entry.parentPath.split(" / ").at(-1)); }} />
      </div> : null}
      {(inFilesGroup || activePage === "collections") && downloadRequest && transferPort ? (
            <DownloadConfirmDialog
              entries={downloadRequest.entries}
              sessionId={sessionId}
              transferPort={transferPort}
              onClose={() => transfers.setDownloadRequest(null)}
              onEnqueued={transfers.handleEnqueued}
              onSessionChanged={onSessionChanged}
            />
          ) : null}
      {activePage === "collections" && collectionsPort && <CollectionsPage port={collectionsPort} sessionId={sessionId} accountLabel={accountLabel} drivePort={drivePort} onNavigateFiles={() => onActivePageChange("files")}
        trashPort={!isRestoring ? trashPort : undefined} onOpenMedia={onOpenMedia} onOpenEntry={onOpenCollectionEntry} onRevealEntry={drivePort.getEntry && !isRestoring ? onRevealCollectionEntry : undefined} onDownload={transferPort && canDownload && !isRestoring ? transfers.handleDownload : undefined}
        onShare={sharePort?.create && !isRestoring ? onShare : undefined} onPublishFeedback={onPublishFeedback} onBatchRename={onBatchRename} />}
      {mountTrash && trashPort ? (
        <div
          key={`${sessionId}:trash`}
          className="mp-trash-keepalive"
          style={{
            display: isTrashActive ? "flex" : "none",
            flex: "1 1 auto",
            minHeight: 0,
            flexDirection: "column",
          }}
          aria-hidden={!isTrashActive || undefined}
          inert={!isTrashActive}
        >
          <TrashPage
            sessionId={sessionId}
            trashPort={trashPort}
            canList={canListTrash}
            active={isTrashActive}
            refreshSignal={trashRevision}
            listFolders={drivePort.listFolders}
            now={now}
            onSessionChanged={onSessionChanged}
            onContentRevision={onContentRevision}
            onPublishFeedback={onPublishFeedback}
          />
        </div>
      ) : null}
      {mountShares && sharePort?.list ? (
        <div
          key={`${sessionId}:shares`}
          className="mp-shares-keepalive"
          style={{
            display: isSharesActive ? "flex" : "none",
            flex: "1 1 auto",
            minHeight: 0,
            flexDirection: "column",
          }}
          aria-hidden={!isSharesActive || undefined}
          inert={!isSharesActive}
        >
          <SharesPage
            sessionId={sessionId}
            port={sharePort}
            active={isSharesActive}
            now={now}
            contentRevision={contentRevision}
            onSessionChanged={onSessionChanged}
            onPublishFeedback={onPublishFeedback}
          />
        </div>
      ) : null}
      {activePage === "cloud" && cloudPort && canListCloud ? (
        <CloudTasksPage
          key={`${sessionId}:${cloud.cloudPageEpoch}`}
          sessionId={sessionId}
          port={cloudPort}
          snapshot={cloud.cloudSnapshot.snapshot}
          snapshotError={cloud.cloudSnapshot.snapshotError}
          canCreate={canCreateCloud}
          canRemove={canRemoveCloud}
          canReconcile={canReconcileCloud}
          initialFilter={cloud.cloudInitialFilter}
          refreshToken={cloud.cloudRefreshToken}
          onNewTask={cloud.openCloudCreate}
          onSessionChanged={onSessionChanged}
          onPublishFeedback={onPublishFeedback}
        />
      ) : null}
      {activePage === "archive" && archiveRequest && archivePort ? (
        <ArchivePreviewPage
          key={`${sessionId}:${archiveRequest.fileId}`}
          sessionId={sessionId}
          archiveFileId={archiveRequest.fileId}
          archiveName={archiveRequest.name}
          port={archivePort}
          canExtract={canExtractArchive}
          listFolders={drivePort.listFolders}
          onBack={onCloseArchive}
          onOpenFolder={filesNav.handleOpenExtractFolder}
          onSessionChanged={onSessionChanged}
          onPublishFeedback={onPublishFeedback}
        />
      ) : null}
      {mountHistory && historyPort ? (
        <div
          key={`${sessionId}:history`}
          className="mp-history-keepalive"
          style={{
            display: isHistoryActive ? "flex" : "none",
            flex: "1 1 auto",
            minHeight: 0,
            flexDirection: "column",
          }}
          aria-hidden={!isHistoryActive || undefined}
          inert={!isHistoryActive}
        >
          <HistoryPage
            sessionId={sessionId}
            historyPort={historyPort}
            thumbnailPort={drivePort}
            active={isHistoryActive}
            reloadToken={historyReloadToken}
            now={now}
            onPlayEntry={onPlayHistoryEntry}
            onOpenContainingFolder={(entry) => {
              if (!drivePort.getEntry) return; const input = { entryId: entry.entryId, expectedSessionId: sessionId };
              void drivePort.getEntry({ ...input, localOnly: true }).catch(() => drivePort.getEntry!(input)).then((detail) => {
                const parent = detail.locationPath.at(-1);
                if (!parent?.id) {
                  filesNav.setRootResetSignal((value) => value + 1);
                  onActivePageChange("files");
                  return;
                }
                filesNav.handleOpenExtractFolder(parent.id, parent.name);
              }).catch((raw: unknown) => {
                const error = raw as DrivePortError;
                if (error.code === "session_changed") onSessionChanged(error, sessionId);
                else onPublishFeedback(zhCN.history.openFolderFailed, "alert");
              });
            }}
            onSessionChanged={onSessionChanged}
            onPublishFeedback={onPublishFeedback}
          />
        </div>
      ) : null}
      <BatchRenameDialog controller={batchRename} port={batchRename.port} sessionId={sessionId} />
      {batchRename.progress?.running && !batchRename.dialogOpen ? (
        <div className="mp-batch-rename-status mp-glass">
          <ProgressView progress={batchRename.progress} onStop={batchRename.stop} />
        </div>
      ) : null}
      {batchRename.summary ? (
        <>
          <span className="mp-sr-only" role="status">
            {batchRename.summary?.kind === "undo"
              ? zhCN.batchRename.undoSummary(batchSucceeded, batchFailed)
              : zhCN.batchRename.summary(batchSucceeded, batchFailed)}
          </span>
          <BatchResultNotice
            results={batchNoticeItems}
            groupSucceededLabel={batchRename.summary?.kind === "undo"
              ? zhCN.batchRename.undoSucceededLabel
              : zhCN.batchRename.renamedSucceededLabel}
            groupFailedLabel={zhCN.batchRename.failedLabel}
            groupUnknownLabel={zhCN.files.batchUnknownLabel}
            retryFailedLabel={zhCN.batchRename.viewFailed}
            reconcileLabel={zhCN.files.reconcileLabel}
            closeLabel={zhCN.files.closeLabel}
            action={batchRename.canUndo && batchSucceeded > 0
              ? { label: zhCN.files.undoAction, onClick: batchRename.startUndo }
              : null}
            onRetryFailed={batchFailed > 0 ? () => batchRename.showFailed() : undefined}
            onClose={batchRename.dismissSummary}
          />
        </>
      ) : null}
    </Suspense>
  );
}, areWorkspacePagesPropsEqual);

// PERF-R9-01: isolate WorkspacePages from high-frequency transfer/cloud ticks
// that only drive FloatingBubble when the user is on another page.
function areWorkspacePagesPropsEqual(prev: WorkspacePagesProps, next: WorkspacePagesProps): boolean {
  if (
    prev.activePage !== next.activePage
    || prev.sessionId !== next.sessionId
    || prev.accountLabel !== next.accountLabel
    || prev.isRestoring !== next.isRestoring
    || prev.now !== next.now
    || prev.collectionsPort !== next.collectionsPort
    || prev.duplicatesPort !== next.duplicatesPort
    || prev.duplicatesScope !== next.duplicatesScope
    || prev.onOpenDuplicates !== next.onOpenDuplicates
    || prev.onBackDuplicates !== next.onBackDuplicates
    || prev.onRevealCollectionEntry !== next.onRevealCollectionEntry
    || prev.openCollectionPicker !== next.openCollectionPicker
    || prev.drivePort !== next.drivePort
    || prev.canListDrive !== next.canListDrive
    || prev.transferPort !== next.transferPort
    || prev.canDownload !== next.canDownload
    || prev.canUpload !== next.canUpload
    || prev.uploadPort !== next.uploadPort
    || prev.trashPort !== next.trashPort
    || prev.canListTrash !== next.canListTrash
    || prev.sharePort !== next.sharePort
    || prev.cloudPort !== next.cloudPort
    || prev.canCreateCloud !== next.canCreateCloud
    || prev.canListCloud !== next.canListCloud
    || prev.canReconcileCloud !== next.canReconcileCloud
    || prev.canRemoveCloud !== next.canRemoveCloud
    || prev.tarNameManagedByServer !== next.tarNameManagedByServer
    || prev.archivePort !== next.archivePort
    || prev.canExtractArchive !== next.canExtractArchive
    || prev.historyPort !== next.historyPort
    || prev.historyReloadToken !== next.historyReloadToken
    || prev.onPlayHistoryEntry !== next.onPlayHistoryEntry
    || prev.onOpenMedia !== next.onOpenMedia
    || prev.openingEntryIds !== next.openingEntryIds
    || prev.hostActionRequest !== next.hostActionRequest
    || prev.onHostActionConsumed !== next.onHostActionConsumed
    || prev.compactToolbar !== next.compactToolbar
    || prev.toolbarActionsHost !== next.toolbarActionsHost
    || prev.contentRevision !== next.contentRevision
    || prev.trashRevision !== next.trashRevision
    || prev.canUndoTrash !== next.canUndoTrash
    || prev.archiveRequest !== next.archiveRequest
    || prev.backToSearch !== next.backToSearch
    || prev.onActivePageChange !== next.onActivePageChange
    || prev.onSessionChanged !== next.onSessionChanged
    || prev.onContentRevision !== next.onContentRevision
    || prev.onPublishFeedback !== next.onPublishFeedback
    || prev.onShare !== next.onShare
    || prev.onTrashSucceeded !== next.onTrashSucceeded
    || prev.onUndoTrash !== next.onUndoTrash
    || prev.onOpenArchive !== next.onOpenArchive
    || prev.onCloseArchive !== next.onCloseArchive
    || prev.onBatchRename !== next.onBatchRename
  ) {
    return false;
  }
  if (
    prev.batchRename.port !== next.batchRename.port
    || prev.batchRename.request !== next.batchRename.request
    || prev.batchRename.dialogOpen !== next.batchRename.dialogOpen
    || prev.batchRename.progress !== next.batchRename.progress
    || prev.batchRename.summary !== next.batchRename.summary
    || prev.batchRename.failedTargets !== next.batchRename.failedTargets
    || prev.batchRename.canUndo !== next.batchRename.canUndo
  ) {
    return false;
  }
  if (
    prev.localPins?.pins !== next.localPins?.pins
    || prev.localPins?.pinEntries !== next.localPins?.pinEntries
    || prev.localPins?.unpinEntries !== next.localPins?.unpinEntries
  ) {
    return false;
  }
  if (
    prev.filesNav.rootResetSignal !== next.filesNav.rootResetSignal
    || prev.filesNav.filesNavigate !== next.filesNav.filesNavigate
    || prev.filesNav.handleOpenExtractFolder !== next.filesNav.handleOpenExtractFolder
  ) {
    return false;
  }
  if (prev.displayModes !== next.displayModes) return false;
  if (
    prev.transfers.downloadRequest !== next.transfers.downloadRequest
    || prev.transfers.handleDownload !== next.transfers.handleDownload
    || prev.transfers.handleEnqueued !== next.transfers.handleEnqueued
  ) {
    return false;
  }
  if (
    next.activePage === "transfers"
    && (
      prev.transfers.queue !== next.transfers.queue
      || prev.transfers.queueKind !== next.transfers.queueKind
      || prev.transfers.transferFilter !== next.transfers.transferFilter
      || prev.transfers.transferEpoch !== next.transfers.transferEpoch
      || prev.transfers.transferNotice !== next.transfers.transferNotice
      || prev.upload.uploadAdmission !== next.upload.uploadAdmission
    )
  ) {
    return false;
  }
  if (
    next.activePage === "cloud"
    && (
      prev.cloud.cloudSnapshot !== next.cloud.cloudSnapshot
      || prev.cloud.cloudPageEpoch !== next.cloud.cloudPageEpoch
      || prev.cloud.cloudInitialFilter !== next.cloud.cloudInitialFilter
      || prev.cloud.cloudRefreshToken !== next.cloud.cloudRefreshToken
      || prev.cloud.openCloudCreate !== next.cloud.openCloudCreate
    )
  ) {
    return false;
  }
  const inFiles = next.activePage === "files" || next.activePage === "recent" || next.activePage === "starred";
  if (
    inFiles
    && (
      prev.cloud.visibleTarTasks !== next.cloud.visibleTarTasks
      || prev.cloud.openCloudCreate !== next.cloud.openCloudCreate
      || prev.upload.pickUpload !== next.upload.pickUpload
    )
  ) {
    return false;
  }
  return true;
}
