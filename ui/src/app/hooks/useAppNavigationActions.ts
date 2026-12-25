import { useCallback, type Dispatch, type SetStateAction } from "react";
import type { OpenedArchive } from "../../domain/drive";
import type { DriveEntry } from "../../features/files";
import type { TransferPort } from "../../features/transfers";
import type { CloudPort } from "../../features/cloud-downloads";
import type { ArchivePort } from "../../features/archive";
import { isZipFileName } from "../../features/archive";
import type { AppRoute } from "../routes";
import type { useCloudFeed } from "./useCloudFeed";
import type { useTransferHub } from "./useTransferHub";

type CloudFlow = ReturnType<typeof useCloudFeed>;
type TransferFlow = ReturnType<typeof useTransferHub>;
export type ArchiveRequest = OpenedArchive & { returnPage: AppRoute };

export function useAppNavigationActions({
  activePage,
  setActivePage,
  setTrashRevision,
  clearTrashRestoreNotice,
  archivePort,
  setArchiveRequest,
  archiveRequest,
  setContentRevision,
  activeSessionIdRef,
  setShareRequest,
  sessionId,
  setCollectionPickerRequest,
  cloud,
  transfers,
  canUpload,
  canCreateCloud,
  transferPort,
  cloudPort,
}: {
  activePage: AppRoute;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setTrashRevision: Dispatch<SetStateAction<number>>;
  clearTrashRestoreNotice: () => void;
  archivePort?: ArchivePort;
  setArchiveRequest: Dispatch<SetStateAction<ArchiveRequest | null>>;
  archiveRequest: ArchiveRequest | null;
  setContentRevision: Dispatch<SetStateAction<number>>;
  activeSessionIdRef: { current: string | null };
  setShareRequest: Dispatch<SetStateAction<{ sessionId: string; entries: DriveEntry[]; origin: HTMLElement | null } | null>>;
  sessionId: string | undefined;
  setCollectionPickerRequest: Dispatch<SetStateAction<{ sessionId: string; entryIds: string[] } | null>>;
  cloud: CloudFlow;
  transfers: TransferFlow;
  canUpload: boolean;
  canCreateCloud: boolean;
  transferPort?: TransferPort;
  cloudPort?: CloudPort;
}) {
  const handleTrashNav = useCallback(() => {
    clearTrashRestoreNotice();
    setActivePage("trash");
    setTrashRevision((n) => n + 1);
  }, [clearTrashRestoreNotice, setActivePage, setTrashRevision]);
  const handleBubbleOpenCreate = useCallback((origin: HTMLElement | null) => {
    if (cloudPort && canCreateCloud) { cloud.openCloudCreate(origin); return; }
    if (!cloud.openCloudTasks()) setActivePage("transfers");
  }, [cloudPort, canCreateCloud, cloud, setActivePage]);
  const handleBubbleOpenFull = useCallback((tab: "download" | "upload" | "cloud" | "completed") => {
    if (tab === "cloud") { if (!cloud.openCloudTasks("active", true)) setActivePage("transfers"); return; }
    if (tab === "upload") {
      if (canUpload && transferPort) transfers.setQueueKind("upload");
      transfers.setTransferFilter("active"); transfers.setTransferEpoch((n) => n + 1); setActivePage("transfers"); return;
    }
    // BUB-3-01: 下载 opens the Transfers download queue; 完成 falls back to it too.
    if (transferPort || cloudPort) transfers.openTransfersQueue("download", "active");
  }, [cloud, setActivePage, canUpload, transferPort, transfers, cloudPort]);
  const handleBubbleOpenFailed = useCallback((kind: "cloud" | "upload" | "download") => {
    if (kind === "cloud") { if (!cloud.openCloudTasks("failed", true)) setActivePage("transfers"); return; }
    if ((kind === "upload" && (!canUpload || !transferPort)) || (kind === "download" && !transferPort)) return;
    transfers.openTransfersQueue(kind, "failed");
  }, [cloud, setActivePage, canUpload, transferPort, transfers]);
  const handleOpenArchive = useCallback((entry: OpenedArchive) => {
    if (!archivePort || !isZipFileName(entry.name)) return;
    setArchiveRequest({ ...entry, returnPage: activePage === "archive" ? "files" : activePage });
    setActivePage("archive");
  }, [archivePort, activePage, setActivePage, setArchiveRequest]);
  const handleCloseArchive = useCallback(() => {
    setActivePage(archiveRequest?.returnPage ?? "files");
    setArchiveRequest(null);
  }, [archiveRequest, setActivePage, setArchiveRequest]);
  const handleContentRevision = useCallback(() => setContentRevision((n) => n + 1), [setContentRevision]);
  const handleShareEntries = useCallback((entries: DriveEntry[], origin: HTMLElement | null) => {
    const currentSessionId = activeSessionIdRef.current;
    if (currentSessionId) setShareRequest({ sessionId: currentSessionId, entries, origin });
  }, [activeSessionIdRef, setShareRequest]);
  const openCollectionPicker = useCallback((entryIds: string[]) => {
    if (sessionId) setCollectionPickerRequest({ sessionId, entryIds });
  }, [sessionId, setCollectionPickerRequest]);

  return {
    handleTrashNav,
    handleBubbleOpenCreate,
    handleBubbleOpenFull,
    handleBubbleOpenFailed,
    handleOpenArchive,
    handleCloseArchive,
    handleContentRevision,
    handleShareEntries,
    openCollectionPicker,
  };
}
