import { useCallback, useEffect, useRef, useState, type Dispatch, type MutableRefObject, type SetStateAction } from "react";
import type { BreadcrumbItem } from "../../components";
import type { DrivePort, DrivePortError } from "../../features/files";
import { zhCN } from "../../locales/zh-CN";
import type { AppRoute } from "../routes";

interface UseFilesNavigationRequestOptions {
  sessionId: string | undefined;
  activeSessionIdRef: MutableRefObject<string | null>;
  activePage: AppRoute;
  hasSearchOrigin: boolean;
  drivePort: DrivePort;
  setActivePage: Dispatch<SetStateAction<AppRoute>>;
  handleSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
}

export function useFilesNavigationRequest({
  sessionId,
  activeSessionIdRef,
  activePage,
  hasSearchOrigin,
  drivePort,
  setActivePage,
  handleSessionChanged,
}: UseFilesNavigationRequestOptions) {
  const [rootResetSignal, setRootResetSignal] = useState<number>(0);
  const [filesNavigate, setFilesNavigate] = useState<{ token: number; path: BreadcrumbItem[]; selectEntryId?: string } | null>(null);
  const filesNavToken = useRef(0);
  const navSeqRef = useRef(0);

  useEffect(() => {
    setFilesNavigate(null);
  }, [sessionId]);

  const handleFilesNav = useCallback(() => {
    if (activePage === "files" || hasSearchOrigin) {
      setRootResetSignal((n) => n + 1);
      if (activePage !== "files") setActivePage("files");
      return;
    }
    setActivePage("files");
  }, [activePage, hasSearchOrigin, setActivePage]);

  // R59-C: re-clicking the active facet page re-issues its request instead of being a no-op.
  const handleFacetNav = useCallback((page: "recent" | "starred") => {
    if (activePage === page) {
      setRootResetSignal((n) => n + 1);
      return;
    }
    setActivePage(page);
  }, [activePage, setActivePage]);

  // R59-E N1 (SRC-B04): opening a folder never bumps contentRevision and never
  // waits on the network. The breadcrumb comes from the local mirror
  // (drive_get localOnly); on a mirror miss we navigate with the known name and
  // re-send the same target so the full path fills in without a reload.
  const handleOpenExtractFolder = useCallback((folderId: string, folderName?: string | null) => {
    const expected = activeSessionIdRef.current;
    if (!expected) {
      setActivePage("files");
      return;
    }
    if (!drivePort.getEntry) {
      setRootResetSignal((n) => n + 1);
      setActivePage("files");
      return;
    }
    const requestSeq = ++navSeqRef.current;
    const stale = () => activeSessionIdRef.current !== expected || navSeqRef.current !== requestSeq;
    const navigateTo = (path: BreadcrumbItem[]) => {
      filesNavToken.current += 1;
      setFilesNavigate({ token: filesNavToken.current, path });
      setActivePage("files");
    };
    const fillFromNetwork = () => void drivePort.getEntry!({ entryId: folderId, expectedSessionId: expected }).then((detail) => {
      if (stale()) return;
      navigateTo([...detail.locationPath, { id: folderId, name: detail.name }]);
    }, (raw: unknown) => {
      if (stale()) return;
      const parsed = raw as DrivePortError;
      if (parsed.code === "session_changed") {
        handleSessionChanged(parsed, expected);
        return;
      }
      setRootResetSignal((n) => n + 1);
      setActivePage("files");
    });
    void drivePort.getEntry({ entryId: folderId, expectedSessionId: expected, localOnly: true }).then((detail) => {
      if (stale()) return;
      navigateTo([...detail.locationPath, { id: folderId, name: detail.name }]);
    }, (raw: unknown) => {
      if (stale()) return;
      const parsed = raw as DrivePortError;
      if (parsed.code === "session_changed") {
        handleSessionChanged(parsed, expected);
        return;
      }
      if (!folderName) {
        fillFromNetwork();
        return;
      }
      navigateTo([{ id: null, name: zhCN.files.rootAncestor }, { id: folderId, name: folderName }]);
      fillFromNetwork();
    });
  }, [activeSessionIdRef, drivePort, handleSessionChanged, setActivePage]);

  return {
    rootResetSignal,
    setRootResetSignal,
    filesNavigate,
    setFilesNavigate,
    handleFilesNav,
    handleFacetNav,
    handleOpenExtractFolder,
  };
}
