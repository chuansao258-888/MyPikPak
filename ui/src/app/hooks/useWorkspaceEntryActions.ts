import { useCallback, useMemo, useRef } from "react";
import { zhCN } from "../../locales/zh-CN";
import { openDriveEntry, type OpenDriveEntryDeps } from "../openDriveEntry";
import { usePublishError } from "./usePublishError";
import type { DriveEntry, DrivePort, LocalPin } from "../../features/files";
import type { WorkspacePlaybackPort } from "../../ipc/playbackAdapter";
import type { AppRoute } from "../routes";

const MISSING_ENTRY_CODES = new Set(["drive_not_found", "not_found"]);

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
  const publishError = usePublishError(publishFeedback);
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
      if (MISSING_ENTRY_CODES.has(code ?? "")) {
        void unpinEntries([pin.entryId]);
        publishError(zhCN.shell.app.pinnedRemoved);
      } else publishError(zhCN.shell.app.openPinnedFailed);
    });
  }, [entryOpenDeps, unpinEntries, publishError]);
  const handleRevealCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, entry, () => publishError(zhCN.shell.app.openFolderFailed), true);
  }, [entryOpenDeps, publishError]);
  const handleOpenCollectionEntry = useCallback((entry: DriveEntry) => {
    openDriveEntry(entryOpenDeps, { id: entry.id, kind: entry.kind, category: entry.category }, (code) => {
      publishError(MISSING_ENTRY_CODES.has(code ?? "") ? zhCN.shell.app.entryMissing : zhCN.shell.app.openFailed);
    });
  }, [entryOpenDeps, publishError]);

  return { entryOpenDeps, handleOpenPinnedEntry, handleRevealCollectionEntry, handleOpenCollectionEntry };
}
