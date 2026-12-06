import { useCallback, useMemo, useRef } from "react";
import { openDriveEntry, type OpenDriveEntryDeps } from "../openDriveEntry";
import type { DriveEntry, DrivePort, LocalPin } from "../../features/files";
import type { WorkspacePlaybackPort } from "../../ipc/playbackAdapter";
import type { AppRoute } from "../routes";

export function useWorkspaceEntryActions({
  sessionId,
  drivePort,
  activeSessionIdRef,
  workspacePlayback,
  openMediaEntry,
  setFilesNavigate,
  setFilesSearchOrigin,
  setActivePage,
  unpinEntries,
  publishFeedback,
}: {
  sessionId: string | null;
  drivePort: DrivePort;
  activeSessionIdRef: { current: string | null };
  workspacePlayback?: WorkspacePlaybackPort;
  openMediaEntry: OpenDriveEntryDeps["openMediaEntry"];
  setFilesNavigate: OpenDriveEntryDeps["setFilesNavigate"];
  setFilesSearchOrigin: (origin: { folderId: string | null } | null) => void;
  setActivePage: (page: AppRoute) => void;
  unpinEntries: (entryIds: string[]) => Promise<void>;
  publishFeedback: (message: string, tone?: "check" | "alert") => void;
}) {
  const navSeqRef = useRef(0);
  const entryOpenDeps = useMemo<OpenDriveEntryDeps>(() => ({
    sessionId,
    getEntry: drivePort.getEntry,
    activeSessionIdRef,
    canPlayMedia: Boolean(workspacePlayback),
    openMediaEntry,
    setFilesNavigate,
    clearFilesSearchOrigin: () => setFilesSearchOrigin(null),
    openFilesPage: () => setActivePage("files"),
    navSeqRef,
  }), [sessionId, drivePort, activeSessionIdRef, workspacePlayback, openMediaEntry, setFilesNavigate, setFilesSearchOrigin, setActivePage]);

  const handleOpenPinnedEntry = useCallback((pin: LocalPin) => {
    openDriveEntry(entryOpenDeps, { id: pin.entryId, kind: pin.entryKind, category: pin.category }, (code) => {
      if (code === "drive_not_found" || code === "not_found") {
        void unpinEntries([pin.entryId]);
        publishFeedback("固定的项目已不存在，正在移除固定。", "alert");
      } else publishFeedback("无法打开固定的项目，请重试。", "alert");
    });
  }, [entryOpenDeps, unpinEntries, publishFeedback]);
  const handleRevealCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, entry, () => publishFeedback("无法打开所在文件夹，请重试。", "alert"), true);
  }, [entryOpenDeps, publishFeedback]);
  const handleOpenCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, { id: entry.id, kind: entry.kind, category: entry.category }, (code) => {
      publishFeedback(code === "drive_not_found" || code === "not_found" ? "该项目在云盘中已不存在。" : "无法打开，请重试。", "alert");
    });
  }, [entryOpenDeps, publishFeedback]);

  return { entryOpenDeps, handleOpenPinnedEntry, handleRevealCollectionEntry, handleOpenCollectionEntry };
}
