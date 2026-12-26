import { useCallback, type Dispatch, type SetStateAction } from "react";
import type { OpenedArchive } from "../../domain/drive";
import type { DriveEntry } from "../../features/files";
import type { CloudPort } from "../../features/cloud-downloads";
import type { ArchivePort } from "../../features/archive";
import { isZipFileName } from "../../features/archive";
import type { AppRoute } from "../routes";
import type { useCloudFeed } from "./useCloudFeed";
import type { OpenSegment } from "./useTransferSegment";
import type { Tab } from "../../features/floating-bubble";

type CloudFlow = ReturnType<typeof useCloudFeed>;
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
  openSegment,
  canCreateCloud,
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
  openSegment: OpenSegment;
  canCreateCloud: boolean;
  cloudPort?: CloudPort;
}) {
  const handleTrashNav = useCallback(() => {
    clearTrashRestoreNotice();
    setActivePage("trash");
    setTrashRevision((n) => n + 1);
  }, [clearTrashRestoreNotice, setActivePage, setTrashRevision]);
  const handleBubbleOpenCreate = useCallback((origin: HTMLElement | null) => {
    if (cloudPort && canCreateCloud) { cloud.openCloudCreate(origin); return; }
    cloud.openCloudTasks();
  }, [cloudPort, canCreateCloud, cloud]);
  const handleBubbleOpenFull = useCallback((tab: Tab) => {
    // BUB-3-01: 下载 opens the Transfers download queue; 完成 falls back to it too.
    if (tab === "scrape") openSegment("scrape");
    else openSegment(tab === "completed" ? "download" : tab, "active");
  }, [openSegment]);
  const handleBubbleOpenFailed = useCallback((kind: "cloud" | "upload" | "download") => {
    openSegment(kind, "failed");
  }, [openSegment]);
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
