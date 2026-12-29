import { Suspense, type ReactNode } from "react";
import { InlineNotice, PageHeader } from "../../components";
import type { CloudPage } from "../../features/cloud-downloads";
import { TransferSegments, type TransferTask } from "../../features/transfers";
import { UploadAdmissionNotice } from "../../features/uploads";
import { zhCN } from "../../locales/zh-CN";
import { ContentErrorBoundary } from "./ContentErrorBoundary";
import { CloudTasksPage, ScrapePage, TransfersPage } from "./pageLoads";
import { PageShell } from "./pageShells";
import type { WorkspacePagesProps } from "./props";

/** SCT-1, SCT-2: 传输 shows the page of the chosen segment, each with the same control in its header. */
export function TransferPages({ props, prefetchedCloud }: {
  props: WorkspacePagesProps;
  prefetchedCloud: CloudPage | null;
}) {
  const { segment, available, epoch, changeSegment, onPageReady } = props.transferSegment;
  if (!available.includes(segment)) return null;
  const segments = available.length > 1
    ? <TransferSegments segments={available} value={segment} onChange={changeSegment} /> : undefined;
  const title = zhCN.transfers.title;
  const page = (): ReactNode => {
    switch (segment) {
      case "download":
      case "upload": return <QueueSegment props={props} kind={segment} segments={segments} />;
      case "cloud": return <CloudSegment props={props} prefetchedPage={prefetchedCloud} segments={segments} />;
      case "scrape": return <ScrapeSegment props={props} segments={segments} />;
    }
  };
  return (
    <ContentErrorBoundary key={`${props.sessionId}:${segment}:${epoch}`}
      header={<PageHeader title={title} controls={segments} controlsPlacement="start" />}>
      <SegmentNotice props={props} />
      <Suspense fallback={<PageShell title={title} controls={segments} onPageReady={onPageReady} />}>{page()}</Suspense>
    </ContentErrorBoundary>
  );
}

/** Says at once what the last request came to, also while the page still loads. */
function SegmentNotice({ props: { transferSegment: { segment }, transfers, upload } }: { props: WorkspacePagesProps }) {
  if (segment === "download" && transfers.transferNotice) return <InlineNotice tone="warning" message={transfers.transferNotice} />;
  // §9: a fully accepted upload is T0/T1 (transfers page + badge); only rejections get the T3 card.
  if (segment === "upload" && upload.uploadAdmission?.items.some((item) => Boolean(item.errorCode))) {
    return <UploadAdmissionNotice result={upload.uploadAdmission} onClose={() => upload.setUploadAdmission(null)} />;
  }
  return null;
}

function QueueSegment({ props, kind, segments }: {
  props: WorkspacePagesProps;
  kind: "download" | "upload";
  segments: ReactNode;
}) {
  const {
    sessionId, transferSegment, transfers, folderFilesView, upload, filesNav, folderJobsPort, uploadPort, canDownload, canUpload, now,
    onActivePageChange, onSessionChanged,
  } = props;
  if (!transfers.queue) return null;
  return (
    <TransfersPage
      sessionId={sessionId}
      segments={segments}
      onPageReady={transferSegment.onPageReady}
      transferPort={transfers.queue}
      folderJobsPort={folderJobsPort}
      canDownload={canDownload}
      canUpload={canUpload}
      queueKind={kind}
      initialFilter={transferSegment.filters[kind]}
      onFilterChange={(filter) => transferSegment.keepFilter(kind, filter)}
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
      folderFilesView={folderFilesView?.view}
      folderFilesScrollRef={folderFilesView?.scrollRef}
      onFolderFilesViewChange={folderFilesView?.setView}
      now={now}
      onSessionChanged={onSessionChanged}
      onBackToFiles={() => {
        transfers.setTransferNotice(null);
        onActivePageChange("files");
      }}
    />
  );
}

function ScrapeSegment({ props: { transferSegment, onActivePageChange }, segments }: {
  props: WorkspacePagesProps;
  segments: ReactNode;
}) {
  return (
    <ScrapePage
      segments={segments}
      onPageReady={transferSegment.onPageReady}
      initialFilter={transferSegment.filters.scrape}
      onFilterChange={(filter) => transferSegment.keepFilter("scrape", filter)}
      onGoToLibrary={() => onActivePageChange("library")}
    />
  );
}

function CloudSegment({ props, prefetchedPage, segments }: {
  props: WorkspacePagesProps;
  prefetchedPage: CloudPage | null;
  segments: ReactNode;
}) {
  const { sessionId, transferSegment, cloud, cloudPort, canCreateCloud, canRemoveCloud, canReconcileCloud } = props;
  if (!cloudPort) return null;
  return (
    <CloudTasksPage
      sessionId={sessionId}
      segments={segments}
      onPageReady={transferSegment.onPageReady}
      port={cloudPort}
      snapshot={cloud.cloudSnapshot.snapshot}
      snapshotError={cloud.cloudSnapshot.snapshotError}
      prefetchedPage={prefetchedPage}
      canCreate={canCreateCloud}
      canRemove={canRemoveCloud}
      canReconcile={canReconcileCloud}
      initialFilter={transferSegment.filters.cloud}
      onFilterChange={(filter) => transferSegment.keepFilter("cloud", filter)}
      refreshToken={cloud.cloudRefreshToken}
      onNewTask={cloud.openCloudCreate}
      onSessionChanged={props.onSessionChanged}
      onPublishFeedback={props.onPublishFeedback}
    />
  );
}
