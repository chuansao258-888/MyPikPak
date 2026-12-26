import { Suspense, useCallback, useEffect, useRef, useState } from "react";
import { PageShell } from "./pageShells";
import { ContentErrorBoundary } from "./ContentErrorBoundary";
import { importFoldersToLibrary as runLibraryImport } from "./libraryImport";
import type { WorkspacePagesContentState } from "./props";
import {
  ArchivePreviewPage,
  BatchRenameDialog,
  CloudTasksPage,
  CollectionsPage,
  LibraryPage,
  DownloadConfirmDialog,
  HistoryPage,
  SharesPage,
  TransfersPage,
  TrashPage,
} from "./pageLoads";
import { BatchResultNotice, InlineNotice, KeepAliveActiveContext, type BreadcrumbItem as Breadcrumb } from "../../components";
import { FilesPage } from "../../features/files";
import { BatchRenameStatusTray } from "../../features/batch-rename";
import { beginDirectoryNavigation, useDirectoryListing } from "../../features/files";
import type { TransferTask } from "../../features/transfers";
import { UploadAdmissionNotice } from "../../features/uploads";
import type { DrivePortError } from "../../features/files";
import { DuplicatesView } from "../../features/duplicates";
import { zhCN } from "../../locales/zh-CN";
import { publishLibraryChanged, setLibraryImportState, useLibraryImportStatus } from "./libraryImportStatus";

export function WorkspacePagesContent({ props, prefetchedSnapshots, inFilesGroup, isSharesActive, isHistoryActive, isTrashActive, mountShares, mountHistory, mountTrash, batchSucceeded, batchFailed, collectionMemberships, collectionQuickAdd }: WorkspacePagesContentState) {
  const { collectionsPort, collectionWorksPort, libraryPort, duplicatesPort, duplicatesScope, onOpenDuplicates, onBackDuplicates, openCollectionPicker, localPins, activePage, sessionId, isRestoring = false, now, drivePort, namesTaken, searchDrive, canListDrive, transferPort, folderJobsPort, canDownload, canUpload, uploadPort, dropPort, trashPort, canListTrash, sharePort, cloudPort, canCreateCloud, canListCloud, canReconcileCloud, canRemoveCloud, tarNameManagedByServer, archivePort, canExtractArchive, historyPort, historyReloadToken = 0, onPlayHistoryEntry, onOpenMedia, onOpenCollectionEntry, onRevealCollectionEntry, onRevealWorkFolder, onDownloadWork, onAddWorkToCollection, accountLabel, hostActionRequest, onHostActionConsumed, compactToolbar, toolbarActionsHost, contentRevision, trashRevision, canUndoTrash, trashRestore, archiveRequest, transfers, cloud, upload, filesNav, displayModes, backToSearch, onActivePageChange, onSessionChanged, onContentRevision, onPublishFeedback, onShare, onTrashSucceeded, onUndoTrash, onOpenArchive, onCloseArchive, batchRename, onBatchRename, onCurrentFolderChange } = props;
  const { queue, transferNotice, queueKind, transferFilter, transferEpoch, downloadRequest } = transfers;
  const collectionFolderPageRef = useRef<HTMLDivElement>(null);
  const collectionFolderTailRef = useRef<HTMLDivElement>(null);
  const [collectionFolderTarget, setCollectionFolderTarget] = useState<{ id: string; breadcrumbs: Breadcrumb[] } | null>(null);
  const [libraryMounted, setLibraryMounted] = useState(activePage === "library");
  useEffect(() => { if (activePage === "library") setLibraryMounted(true); }, [activePage]);
  useEffect(() => {
    if (!libraryPort) return;
    let unsubscribe: (() => void) | undefined;
    let live = true;
    void libraryPort.onLibraryChanged((event) => { publishLibraryChanged(sessionId, event); })
      .then((dispose) => { if (live) unsubscribe = dispose; else dispose(); })
      .catch(() => undefined);
    return () => { live = false; unsubscribe?.(); };
  }, [libraryPort, sessionId]);
  const collectionFolderListing = useDirectoryListing({ sessionId, drivePort, canList: activePage === "library" && Boolean(collectionFolderTarget), facet: null, refreshFacetSnapshots: false, rootResetSignal: 0, contentRevision, trashRestore, pageRef: collectionFolderPageRef, tailRef: collectionFolderTailRef, onSessionChanged, displayModes });
  const libraryImportSnapshot = useLibraryImportStatus(sessionId);
  const importFoldersToLibrary = useCallback((folderIds: string[]) => {
    if (!libraryPort) return Promise.resolve();
    return runLibraryImport({ libraryPort, sessionId, onPublishFeedback }, folderIds);
  }, [libraryPort, sessionId, onPublishFeedback]);
  useEffect(() => { setCollectionFolderTarget(null); }, [sessionId]);
  const navigateCollectionFolder = useCallback((folderId: string | null, breadcrumbs: Breadcrumb[]) => {
    if (!folderId) { setCollectionFolderTarget(null); return; }
    setCollectionFolderTarget({ id: folderId, breadcrumbs });
    collectionFolderListing.updateFiles((state) => beginDirectoryNavigation(state, { parentId: folderId, breadcrumbs }));
  }, [collectionFolderListing.updateFiles]);
  // BRW-B18-R6: the collection folder view shares the listing, so restore tints must reach it too.
  const collectionFolderListingBridge = {
    entries: collectionFolderListing.state.items,
    restoringIds: collectionFolderListing.restoringIds,
    pageRef: collectionFolderPageRef,
    tailRef: collectionFolderTailRef,
    onNavigate: navigateCollectionFolder,
    loadStatus: collectionFolderListing.state.loadStatus,
    paginationStatus: collectionFolderListing.state.paginationStatus,
  };
  const batchResults = batchRename.summary?.results ?? [];
  const batchNoticeItems = batchResults.map((result) => ({ entryId: result.entryId, name: result.outcome === "succeeded" ? batchRename.summary?.kind === "undo" ? result.originalName : result.newName : result.originalName, outcome: result.outcome }));
  const hasUploadAdmissionRejection = Boolean(upload.uploadAdmission?.items.some((item) => Boolean(item.errorCode)));
  return (
    <>
      {activePage === "transfers" && queue ? (
        <ContentErrorBoundary key={`${sessionId}:transfers`}>
          {transferNotice ? <InlineNotice tone="warning" message={transferNotice} /> : null}
          {/* §9: a fully accepted upload is T0/T1 (transfers page + badge); only rejections get the T3 card. */}
          {queueKind === "upload" && upload.uploadAdmission && hasUploadAdmissionRejection ? (
            <UploadAdmissionNotice result={upload.uploadAdmission} onClose={() => upload.setUploadAdmission(null)} />
          ) : null}
          <Suspense fallback={<PageShell title={zhCN.transfers.title} />}><TransfersPage
            key={`${sessionId}:${queueKind}:${transferEpoch}`}
            sessionId={sessionId}
            transferPort={queue}
            folderJobsPort={folderJobsPort}
            canDownload={canDownload}
            canUpload={canUpload}
            queueKind={queueKind}
            initialFilter={transferFilter}
            hubTasks={transfers.transferRows}
            hubSnapshotReady={transfers.transferSnapshotReady}
            hubOptimistic={transfers.optimisticOverrides}
            hubFolderJobs={transfers.folderJobs}
            hubUploadPace={transfers.uploadPace}
            hubUploadFolderTotal={transfers.uploadFolderTotal}
            onRetryPending={transfers.retryPendingDownload}
            onRemovePendingRows={transfers.removePendingRows}
            onOptimisticControl={transfers.setHubOptimistic}
            onHubReconcile={transfers.reconcileHubSnapshot}
            onHubFolderReconcile={transfers.reconcileFolderJobs}
            onQueueChange={(kind) => {
              transfers.setTransferFilter(undefined);
              transfers.setQueueKind(kind);
              transfers.setTransferEpoch((value) => value + 1);
            }}
            onReselectUpload={canUpload ? (task: TransferTask) => void upload.pickUpload("files", task) : undefined}
            onReconcileUpload={uploadPort?.reconcileUpload
              ? (id) => uploadPort.reconcileUpload!({ uploadId: id, expectedSessionId: sessionId })
              : undefined}
            onOpenUploadFolder={(folderId, name) => {
              if (!folderId) {
                filesNav.setRootResetSignal((n) => n + 1);
                onActivePageChange("files");
                return;
              }
              filesNav.handleOpenExtractFolder(folderId, name);
            }}
            now={now}
            onSessionChanged={onSessionChanged}
            onBackToFiles={() => {
              transfers.setTransferNotice(null);
              onActivePageChange("files");
            }}
          /></Suspense>
        </ContentErrorBoundary>
      ) : null}
      <KeepAliveActiveContext.Provider value={inFilesGroup}>
      <div className="mp-files-keepalive" style={{ display: inFilesGroup ? undefined : "none" }} aria-hidden={!inFilesGroup || undefined} inert={!inFilesGroup}>
          <ContentErrorBoundary key={`${sessionId}:files`}><FilesPage
            onImportToLibrary={libraryPort && !isRestoring ? (ids) => { void importFoldersToLibrary(ids); } : undefined}
            onAddToCollections={openCollectionPicker}
            recentCollections={collectionQuickAdd.recent}
            onQuickAddToCollection={(entryIds, collectionId) => { void collectionQuickAdd.quickAdd(entryIds, collectionId); }}
            collectionMemberships={collectionMemberships.badges}
            onVisibleCollectionEntriesChange={collectionMemberships.onVisibleEntriesChange}
            localPins={localPins}
            active={inFilesGroup}
            key={sessionId}
            dropPort={dropPort}
            onUploadDrop={(event, target) => { void upload.dropUpload(event, target); }}
            facet={activePage === "recent" ? "recent" : activePage === "starred" ? "starred" : null}
            backToSearch={activePage === "files" ? backToSearch : undefined}
            displayModes={displayModes}
            sessionId={sessionId}
            drivePort={drivePort}
            namesTaken={namesTaken}
            canList={canListDrive}
            now={now}
            rootResetSignal={filesNav.rootResetSignal}
            onSessionChanged={onSessionChanged}
            onDownload={transferPort && canDownload && !isRestoring ? transfers.handleDownload : undefined}
            onShare={sharePort?.create && !isRestoring ? onShare : undefined}
            toolbarActionsHost={inFilesGroup ? toolbarActionsHost : null}
            contentRevision={contentRevision}
            trashRestore={trashRestore}
            moveToTrash={!isRestoring ? trashPort?.moveToTrash : undefined}
            onTrashSucceeded={trashPort?.restore && !isRestoring ? onTrashSucceeded : undefined}
            onUndoTrash={trashPort?.restore && !isRestoring ? onUndoTrash : undefined}
            canUndoTrash={canUndoTrash}
            onPublishFeedback={onPublishFeedback}
            reconcileTrashMutation={!isRestoring ? trashPort?.reconcileMutation : undefined}
            onOpenArchive={archivePort && !isRestoring ? onOpenArchive : undefined}
            onOpenMedia={onOpenMedia}
            hostActionRequest={hostActionRequest}
            onHostActionConsumed={onHostActionConsumed}
            navigateRequest={filesNav.filesNavigate as { token: number; path: Breadcrumb[]; selectEntryId?: string } | null}
            onNavigateConsumed={() => filesNav.setFilesNavigate(null)}
            tarTasks={cloud.tarTasks}
            createTarPack={cloudPort?.createTarPack && cloudPort?.getTarStatus && canListCloud && !isRestoring ? cloudPort.createTarPack : undefined}
            tarNameManagedByServer={tarNameManagedByServer}
            unpackTar={canListCloud && !isRestoring ? cloudPort?.unpackTar : undefined}
            getTarStatus={cloudPort?.getTarStatus}
            onBatchRename={onBatchRename}
            onFindDuplicates={duplicatesPort && !isRestoring ? onOpenDuplicates : undefined}
            onCurrentFolderChange={onCurrentFolderChange}
          /></ContentErrorBoundary>
      </div>
      </KeepAliveActiveContext.Provider>
      {duplicatesPort && duplicatesScope ? <KeepAliveActiveContext.Provider value={activePage === "duplicates"}><div className="mp-duplicates-keepalive" style={{ display: activePage === "duplicates" ? "flex" : "none", flex: "1 1 auto", minHeight: 0 }} aria-hidden={activePage !== "duplicates" || undefined} inert={activePage !== "duplicates"}>
        <ContentErrorBoundary key={`${sessionId}:duplicates`}>
        <DuplicatesView key={`${sessionId}:${duplicatesScope.kind}:${duplicatesScope.kind === "folder" ? duplicatesScope.id : duplicatesScope.kind === "entries" ? duplicatesScope.ids.join(",") : "all"}`} port={duplicatesPort} drivePort={drivePort} sessionId={sessionId} scope={duplicatesScope} active={activePage === "duplicates"} onBack={onBackDuplicates} onContentRevision={onContentRevision} onOpenFolder={(entry) => {
          if (!entry.parentId) {
            filesNav.setRootResetSignal((n) => n + 1);
            onActivePageChange("files");
            return;
          }
          filesNav.handleOpenExtractFolder(entry.parentId, entry.parentPath.split(" / ").at(-1));
        }} />
        </ContentErrorBoundary>
      </div></KeepAliveActiveContext.Provider> : null}
      {downloadRequest && transferPort ? (
            <Suspense fallback={null}>
              <DownloadConfirmDialog
                entries={downloadRequest.entries}
                openRequest={downloadRequest}
                sessionId={sessionId}
                transferPort={transferPort}
                onClose={() => transfers.setDownloadRequest(null)}
                onStartDownload={(entries, destination, onEnqueued) => transfers.startDownload(entries, destination, onEnqueued)}
                onEnqueued={downloadRequest.onEnqueued}
                onSessionChanged={onSessionChanged}
              />
            </Suspense>
          ) : null}
      {libraryMounted && libraryPort ? <KeepAliveActiveContext.Provider value={activePage === "library"}><div className="mp-library-keepalive" style={{ display: activePage === "library" ? "flex" : "none", flex: "1 1 auto", minHeight: 0 }} aria-hidden={activePage !== "library" || undefined} inert={activePage !== "library"}><ContentErrorBoundary key={`${sessionId}:library`}><Suspense fallback={<PageShell title={zhCN.shell.navLibrary} />}><LibraryPage libraryPort={libraryPort} worksPort={collectionWorksPort} drivePort={drivePort} sessionId={sessionId} accountKey={accountLabel ?? sessionId} onOpenMedia={onOpenMedia} resolveFolder={drivePort.getEntry ? async (id) => { const entry = await drivePort.getEntry!({ entryId: id, expectedSessionId: sessionId, localOnly: true }); return { name: entry.name, path: entry.locationPath.map((part) => part.name).concat(entry.name).join(" / ") }; } : undefined} onPublishFeedback={onPublishFeedback} importFolders={importFoldersToLibrary} importStatus={libraryImportSnapshot} onImportStateChange={(state) => setLibraryImportState(sessionId, state)}
        toolbarActionsHost={toolbarActionsHost} compactToolbar={compactToolbar} active={activePage === "library"}
        onRevealWorkFolder={onRevealWorkFolder} onDownloadWork={onDownloadWork} onAddWorkToCollection={onAddWorkToCollection}
        collectionsContent={(segmentActive, onLibraryRoot) => collectionsPort ? <div className="mp-collections-keepalive" style={{ display: segmentActive && activePage === "library" ? "flex" : "none", flex: "1 1 auto", minHeight: 0, flexDirection: "column" }} aria-hidden={!segmentActive || activePage !== "library" || undefined} inert={!segmentActive || activePage !== "library"}><CollectionsPage hostedInLibrary port={collectionsPort} worksPort={collectionWorksPort} searchDrive={searchDrive} folderListing={collectionFolderListingBridge} sessionId={sessionId} accountLabel={accountLabel} drivePort={drivePort} onNavigateFiles={() => onActivePageChange("files")}
        trashPort={!isRestoring ? trashPort : undefined} onOpenMedia={onOpenMedia} onOpenEntry={onOpenCollectionEntry} onRevealEntry={drivePort.getEntry && !isRestoring ? onRevealCollectionEntry : undefined} onDownload={transferPort && canDownload && !isRestoring ? transfers.handleDownload : undefined}
        onShare={sharePort?.create && !isRestoring ? onShare : undefined} onPublishFeedback={onPublishFeedback} onBatchRename={onBatchRename} onLibraryRoot={onLibraryRoot} active={segmentActive && activePage === "library"} /></div> : null} /></Suspense></ContentErrorBoundary></div></KeepAliveActiveContext.Provider> : null}
      {mountTrash && trashPort ? (
        <KeepAliveActiveContext.Provider value={isTrashActive}>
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
          <ContentErrorBoundary key={`${sessionId}:trash`}><Suspense fallback={<PageShell title={zhCN.trash.title} />}><TrashPage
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
            prefetchedSnapshot={prefetchedSnapshots.sessionId === sessionId ? prefetchedSnapshots.trash : null}
          /></Suspense></ContentErrorBoundary>
        </div>
        </KeepAliveActiveContext.Provider>
      ) : null}
      {mountShares && sharePort?.list ? (
        <KeepAliveActiveContext.Provider value={isSharesActive}>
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
          <ContentErrorBoundary key={`${sessionId}:shares`}><Suspense fallback={<PageShell title="Shares" />}><SharesPage
            sessionId={sessionId}
            port={sharePort}
            active={isSharesActive}
            now={now}
            contentRevision={contentRevision}
            onSessionChanged={onSessionChanged}
            onPublishFeedback={onPublishFeedback}
            prefetchedSnapshot={prefetchedSnapshots.sessionId === sessionId ? prefetchedSnapshots.shares : null}
          /></Suspense></ContentErrorBoundary>
        </div>
        </KeepAliveActiveContext.Provider>
      ) : null}
      {activePage === "cloud" && cloudPort && canListCloud ? (
        <ContentErrorBoundary key={`${sessionId}:cloud`}>
        <Suspense fallback={<PageShell title={zhCN.cloud.entry} />}><CloudTasksPage
          key={`${sessionId}:${cloud.cloudPageEpoch}`}
          sessionId={sessionId}
          port={cloudPort}
          snapshot={cloud.cloudSnapshot.snapshot}
          snapshotError={cloud.cloudSnapshot.snapshotError}
          prefetchedPage={prefetchedSnapshots.sessionId === sessionId ? prefetchedSnapshots.cloud : null}
          canCreate={canCreateCloud}
          canRemove={canRemoveCloud}
          canReconcile={canReconcileCloud}
          initialFilter={cloud.cloudInitialFilter}
          refreshToken={cloud.cloudRefreshToken}
          onNewTask={cloud.openCloudCreate}
          onPageReady={cloud.onCloudPageReady}
          onSessionChanged={onSessionChanged}
          onPublishFeedback={onPublishFeedback}
        /></Suspense>
        </ContentErrorBoundary>
      ) : null}
      {activePage === "archive" && archiveRequest && archivePort ? (
        <ContentErrorBoundary key={`${sessionId}:archive`}>
        <Suspense fallback={<PageShell title={archiveRequest.name} />}>
        <ArchivePreviewPage
          key={`${sessionId}:${archiveRequest.id}`}
          sessionId={sessionId}
          archiveFileId={archiveRequest.id}
          archiveName={archiveRequest.name}
          folder={archiveRequest.folder}
          port={archivePort}
          canExtract={canExtractArchive}
          listFolders={drivePort.listFolders}
          onBack={onCloseArchive}
          onOpenFolder={filesNav.handleOpenExtractFolder}
          onSessionChanged={onSessionChanged}
          onPublishFeedback={onPublishFeedback}
        />
        </Suspense>
        </ContentErrorBoundary>
      ) : null}
      {mountHistory && historyPort ? (
        <KeepAliveActiveContext.Provider value={isHistoryActive}>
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
          <ContentErrorBoundary key={`${sessionId}:history`}><Suspense fallback={<PageShell title={zhCN.history.title} />}><HistoryPage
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
            prefetchedSnapshot={prefetchedSnapshots.sessionId === sessionId ? prefetchedSnapshots.history : null}
          /></Suspense></ContentErrorBoundary>
        </div>
        </KeepAliveActiveContext.Provider>
      ) : null}
      {batchRename.request ? (
        <Suspense fallback={null}>
          <BatchRenameDialog controller={batchRename} port={batchRename.port} sessionId={sessionId} />
        </Suspense>
      ) : null}
      {batchRename.progress ? (
        <BatchRenameStatusTray
          open={Boolean(batchRename.progress.running && !batchRename.dialogOpen)}
          progress={batchRename.progress}
          onStop={batchRename.stop}
        />
      ) : null}
      {batchRename.summary ? (
        <>
          <span className="mp-sr-only" role="status">
            {batchRename.summary?.kind === "undo"
              ? zhCN.batchRename.undoSummary(batchSucceeded, batchFailed)
              : zhCN.batchRename.summary(batchSucceeded, batchFailed)}
          </span>
          <BatchResultNotice
            key={batchRename.summary.id}
            results={batchNoticeItems}
            groupSucceededLabel={batchRename.summary?.kind === "undo"
              ? zhCN.batchRename.undoSucceededLabel
              : zhCN.batchRename.renamedSucceededLabel}
            groupFailedLabel={zhCN.batchRename.failedLabel}
            groupSkippedLabel={zhCN.shell.components.batchSkipped}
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
    </>
  );
}
