import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MutableRefObject } from "react";
import type { BreadcrumbItem, CollectionEntry, CollectionViewMode } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { DetailResult } from "../DriveDetails";
import {
  beginDirectoryNavigation,
  parseDriveDetail,
  parseDrivePortError,
  selectFilesEntry,
  setFilesViewMode,
  toggleSelectAllLoaded,
} from "../state/reducer";
import { canOpenMediaEntry } from "../state/selectors";
import type { DriveEntry, DrivePort, DrivePortError, FilesState } from "../state/types";

interface UseFilesNavigationOptions {
  sessionId: string;
  state: FilesState;
  stateRef: MutableRefObject<FilesState>;
  collectionScope: MutableRefObject<{ sessionId: string; epoch: number }>;
  mountedRef: MutableRefObject<boolean>;
  drivePortRef: MutableRefObject<DrivePort>;
  onSessionChangedRef: MutableRefObject<(error: DrivePortError, expectedSessionId: string) => void>;
  pageRef: MutableRefObject<HTMLDivElement | null>;
  updateFiles: (updater: (prev: FilesState) => FilesState) => void;
  navigateRequest?: { token: number; path: BreadcrumbItem[] } | null;
  onNavigateConsumed?: () => void;
  onOpenFolderOutsideFacet?: (entry: DriveEntry) => void;
  onOpenArchive?: (entry: { id: string; name: string }) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
}

export function useFilesNavigation({
  sessionId,
  state,
  stateRef,
  collectionScope,
  mountedRef,
  drivePortRef,
  onSessionChangedRef,
  pageRef,
  updateFiles,
  navigateRequest,
  onNavigateConsumed,
  onOpenFolderOutsideFacet,
  onOpenArchive,
  onOpenMedia,
}: UseFilesNavigationOptions) {
  const focusAfterNavigation = useRef(false);
  const lastNavigateToken = useRef<number>(0);
  const detailRequest = useRef(0);

  const [details, setDetails] = useState<{
    entryId: string; sessionId: string; epoch: number; anchor: HTMLElement; result: DetailResult | null;
  } | null>(null);
  const [context, setContext] = useState<{
    entry: CollectionEntry; sessionId: string; epoch: number; anchor: HTMLElement; x: number; y: number;
  } | null>(null);
  const [blankContext, setBlankContext] = useState<{
    sessionId: string; anchor: HTMLElement; x: number; y: number;
  } | null>(null);

  const navigateToFolder = useCallback((targetId: string | null) => {
    if (targetId === null) {
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: null,
        breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
      }));
      return;
    }
    const port = drivePortRef.current;
    if (!port.getEntry) return;
    const expected = sessionId;
    void port.getEntry({ entryId: targetId, expectedSessionId: expected }).then((detail) => {
      if (stateRef.current.sessionId !== expected) return;
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: targetId,
        breadcrumbs: [...detail.locationPath, { id: targetId, name: detail.name }],
      }));
    }, () => undefined);
  }, [drivePortRef, sessionId, stateRef, updateFiles]);

  const handleNavigateCrumb = useCallback((segment: BreadcrumbItem) => {
    updateFiles((prev) => {
      const idx = prev.breadcrumbs.findIndex((b) => b.id === segment.id);
      if (idx === -1 || idx === prev.breadcrumbs.length - 1) {
        return prev;
      }
      return beginDirectoryNavigation(prev, {
        parentId: segment.id,
        breadcrumbs: prev.breadcrumbs.slice(0, idx + 1),
      });
    });
  }, [updateFiles]);

  useEffect(() => {
    if (!navigateRequest || navigateRequest.token === lastNavigateToken.current) return;
    lastNavigateToken.current = navigateRequest.token;
    const target = navigateRequest.path.at(-1);
    if (target) {
      focusAfterNavigation.current = true;
      updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: target.id,
        breadcrumbs: navigateRequest.path,
      }));
    }
    onNavigateConsumed?.();
  }, [navigateRequest, onNavigateConsumed, updateFiles]);

  const handleOpenEntry = useCallback((entry: CollectionEntry) => {
    if (stateRef.current.facet && entry.kind === "folder") {
      onOpenFolderOutsideFacet?.(stateRef.current.items.find((item) => item.id === entry.id) ?? {
        id: entry.id, name: entry.name, kind: "folder", category: entry.category,
        sizeBytes: null, modifiedAt: null, starred: Boolean(entry.starred),
      });
      return;
    }
    if (entry.kind === "folder") {
      updateFiles((prev) =>
        beginDirectoryNavigation(prev, {
          parentId: entry.id,
          breadcrumbs: [...prev.breadcrumbs, { id: entry.id, name: entry.name }],
        }),
      );
      return;
    }
    if (canOpenMediaEntry(entry, onOpenMedia) && onOpenMedia) {
      onOpenMedia({ id: entry.id, name: entry.name, category: entry.category });
      return;
    }
    onOpenArchive?.({ id: entry.id, name: entry.name });
  }, [onOpenArchive, onOpenFolderOutsideFacet, onOpenMedia, stateRef, updateFiles]);

  const handleSelectEntry = useCallback((entryId: string, additive: boolean) => {
    updateFiles((prev) => selectFilesEntry(prev, entryId, additive));
  }, [updateFiles]);

  const handleToggleSelectAll = useCallback(() => {
    updateFiles((prev) => toggleSelectAllLoaded(prev));
  }, [updateFiles]);

  const handleChangeViewMode = useCallback((mode: CollectionViewMode) => {
    updateFiles((prev) => setFilesViewMode(prev, mode));
  }, [updateFiles]);

  useLayoutEffect(() => {
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (scroll) scroll.scrollTop = 0;
    if (focusAfterNavigation.current) {
      pageRef.current?.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
      focusAfterNavigation.current = false;
    }
  }, [pageRef, state.collectionEpoch]);

  const detail = details?.sessionId === sessionId && details.epoch === state.collectionEpoch ? details : null;
  const openContext = context?.sessionId === sessionId && context.epoch === state.collectionEpoch ? context : null;
  const openBlankContext = blankContext?.sessionId === sessionId ? blankContext : null;

  const requestDetails = useCallback((entryId: string, anchor: HTMLElement) => {
    const port = drivePortRef.current;
    if (!port.getEntry) return;
    const request = ++detailRequest.current;
    const epoch = stateRef.current.collectionEpoch;
    setDetails({ entryId, sessionId, anchor, epoch, result: null });
    const current = () => mountedRef.current && detailRequest.current === request
      && collectionScope.current.sessionId === sessionId && collectionScope.current.epoch === epoch;
    const fail = (error: unknown) => {
      if (!current()) return;
      const parsed = parseDrivePortError(error);
      setDetails({ entryId, sessionId, anchor, epoch, result: { error: parsed } });
      if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
    };
    void port.getEntry({ entryId, expectedSessionId: sessionId }).then((output) => {
      if (!current()) return;
      const data = parseDriveDetail(output);
      if (!data || data.id !== entryId) {
        fail({ code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" });
        return;
      }
      setDetails({ entryId, sessionId, anchor, epoch, result: { data } });
    }, fail);
  }, [collectionScope, drivePortRef, mountedRef, onSessionChangedRef, sessionId, stateRef]);

  const closeDetails = useCallback((restoreFocus: boolean) => {
    detailRequest.current += 1;
    setDetails(null);
    if (restoreFocus) queueMicrotask(() => {
      const target = detail?.anchor.isConnected ? detail.anchor : pageRef.current?.querySelector<HTMLElement>("h1");
      target?.focus({ preventScroll: true });
    });
  }, [detail, pageRef]);

  return {
    focusAfterNavigation,
    detail,
    openContext,
    openBlankContext,
    setContext,
    setBlankContext,
    navigateToFolder,
    handleNavigateCrumb,
    handleOpenEntry,
    handleSelectEntry,
    handleToggleSelectAll,
    handleChangeViewMode,
    requestDetails,
    closeDetails,
  };
}
