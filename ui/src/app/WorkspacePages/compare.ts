import type { WorkspacePagesProps } from "./props";

export function areWorkspacePagesPropsEqual(prev: WorkspacePagesProps, next: WorkspacePagesProps): boolean {
  if (
    prev.activePage !== next.activePage
    || prev.sessionId !== next.sessionId
    || prev.accountLabel !== next.accountLabel
    || prev.isRestoring !== next.isRestoring
    || prev.now !== next.now
    || prev.collectionsPort !== next.collectionsPort
    || prev.libraryPort !== next.libraryPort
    || prev.collectionMemberships.badges !== next.collectionMemberships.badges
    || prev.collectionMemberships.onVisibleEntriesChange !== next.collectionMemberships.onVisibleEntriesChange
    || prev.collectionQuickAdd.recent !== next.collectionQuickAdd.recent
    || prev.collectionQuickAdd.quickAdd !== next.collectionQuickAdd.quickAdd
    || prev.collectionWorksPort !== next.collectionWorksPort
    || prev.duplicatesPort !== next.duplicatesPort
    || prev.duplicatesScope !== next.duplicatesScope
    || prev.onOpenDuplicates !== next.onOpenDuplicates
    || prev.onBackDuplicates !== next.onBackDuplicates
    || prev.onRevealCollectionEntry !== next.onRevealCollectionEntry
    || prev.onOpenCollectionEntry !== next.onOpenCollectionEntry
    || prev.openCollectionPicker !== next.openCollectionPicker
    || prev.drivePort !== next.drivePort
    || prev.namesTaken !== next.namesTaken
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
    || prev.hostActionRequest !== next.hostActionRequest
    || prev.onHostActionConsumed !== next.onHostActionConsumed
    || prev.compactToolbar !== next.compactToolbar
    || prev.toolbarActionsHost !== next.toolbarActionsHost
    || prev.contentRevision !== next.contentRevision
    || prev.trashRevision !== next.trashRevision
    || prev.trashRestore !== next.trashRestore
    || prev.canUndoTrash !== next.canUndoTrash
    || prev.archiveRequest !== next.archiveRequest
    || prev.backToSearch !== next.backToSearch
    || prev.onActivePageChange !== next.onActivePageChange
    || prev.onCurrentFolderChange !== next.onCurrentFolderChange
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
    || prev.batchRename.busyNotice !== next.batchRename.busyNotice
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
      || prev.transfers.transferRows !== next.transfers.transferRows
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
