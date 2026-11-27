import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { BreadcrumbItem } from "../../components";
import type { DrivePort, DrivePortError } from "../../features/files";
import type { AppRoute } from "../routes";

interface UseFilesNavigationRequestOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  activePage: AppRoute;
  drivePort: DrivePort;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  setContentRevision: Dispatch<SetStateAction<number>>;
  handleSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
}

export function useFilesNavigationRequest({
  sessionId,
  activeSessionIdRef,
  activePage,
  drivePort,
  setActivePage,
  setContentRevision,
  handleSessionChanged,
}: UseFilesNavigationRequestOptions) {
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [filesNavigate, setFilesNavigate] = useState<{ token: number; path: BreadcrumbItem[] } | null>(null);
  const filesNavToken = useRef(0);

  useEffect(() => {
    setFilesNavigate(null);
  }, [sessionId]);

  const handleFilesNav = useCallback(() => {
    if (activePage === "files") {
      setRootResetSignal((n) => n + 1);
      return;
    }
    setActivePage("files");
  }, [activePage, setActivePage]);

  // R59-C: re-clicking the active facet page re-issues its request instead of being a no-op.
  const handleFacetNav = useCallback((page: "recent" | "starred") => {
    if (activePage === page) {
      setRootResetSignal((n) => n + 1);
      return;
    }
    setActivePage(page);
  }, [activePage, setActivePage]);

  const handleOpenExtractFolder = useCallback((folderId: string) => {
    const expected = activeSessionIdRef.current;
    setContentRevision((n) => n + 1);
    const goFiles = () => setActivePage("files");
    if (!expected) {
      goFiles();
      return;
    }
    if (!drivePort.getEntry) {
      setRootResetSignal((n) => n + 1);
      goFiles();
      return;
    }
    void drivePort.getEntry({ entryId: folderId, expectedSessionId: expected }).then((detail) => {
      if (activeSessionIdRef.current !== expected) return;
      filesNavToken.current += 1;
      setFilesNavigate({
        token: filesNavToken.current,
        path: [...detail.locationPath, { id: folderId, name: detail.name }],
      });
      goFiles();
    }, (raw: unknown) => {
      if (activeSessionIdRef.current !== expected) return;
      const parsed = raw as DrivePortError;
      if (parsed.code === "session_changed") {
        handleSessionChanged(parsed, expected);
        return;
      }
      setRootResetSignal((n) => n + 1);
      goFiles();
    });
  }, [activeSessionIdRef, drivePort, handleSessionChanged, setActivePage, setContentRevision]);

  const openFolderFromFacet = useCallback((entry: { id: string }) => {
    handleOpenExtractFolder(entry.id);
  }, [handleOpenExtractFolder]);

  return {
    rootResetSignal,
    setRootResetSignal,
    filesNavigate,
    setFilesNavigate,
    handleFilesNav,
    handleFacetNav,
    handleOpenExtractFolder,
    openFolderFromFacet,
  };
}
