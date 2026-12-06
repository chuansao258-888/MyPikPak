import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MutableRefObject } from "react";
import type { BreadcrumbItem, CollectionEntry, CollectionViewMode } from "../../../components";
import { queryPageHeading } from "../../../components/PinnedHeaderSlot";
import { zhCN } from "../../../locales/zh-CN";
import type { DetailResult } from "../DriveDetails";
import {
  beginDirectoryNavigation,
  parseDriveDetail,
  parseDrivePortError,
  restoreFacetList,
  setFilesViewMode,
} from "../state/reducer";
import { readFacetSnapshot } from "../state/facetSnapshots";
import { selectFilesEntry, toggleSelectAllLoaded } from "../state/selection";
import { canOpenMediaEntry } from "../state/selectors";
import { folderDisplayKey } from "../state/displayModeMemory";
import { FolderScrollMemory } from "../state/folderScrollMemory";
import type { DriveDisplayModesController } from "../state/displayModeMemory";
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
  /** UI-R62 B: marks an explicit folder navigation so the incoming list transition plays. */
  markFolderNavigation?: (direction: "forward" | "back") => void;
  updateFiles: (updater: (prev: FilesState) => FilesState) => void;
  navigateRequest?: { token: number; path: BreadcrumbItem[]; selectEntryId?: string } | null;
  onNavigateConsumed?: () => void;
  /** BRW-B16: queue the facet snapshot's scroll for the facet-list restore (owned by useDirectoryListing). */
  restoreFacetScroll?: (top: number, rows: number) => void;
  onOpenArchive?: (entry: { id: string; name: string }) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  displayModes?: DriveDisplayModesController;
  searchOrigin?: { folderId: string | null; onClear: () => void };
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
  markFolderNavigation,
  updateFiles,
  navigateRequest,
  onNavigateConsumed,
  restoreFacetScroll,
  onOpenArchive,
  onOpenMedia,
  displayModes,
  searchOrigin,
}: UseFilesNavigationOptions) {
  const focusAfterNavigation = useRef(false);
  const lastNavigateToken = useRef<number>(0);
  // COL-R10-02: an entry opened from elsewhere navigates first, then gets
  // selected once the target folder's list actually carries it.
  const [pendingSelect, setPendingSelect] = useState<string | null>(null);
  const pendingScrollEntryId = useRef<string | null>(null);
  const restoreScrollFrame = useRef<number | null>(null);
  const detailRequest = useRef(0);
  const restoredEpoch = useRef(0);
  const scrollMemory = useRef(new FolderScrollMemory(sessionId));
  scrollMemory.current.switchSession(sessionId);

  const rememberCurrentFolder = useCallback(() => {
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    const focusedEntry = document.activeElement instanceof HTMLElement
      ? document.activeElement.closest<HTMLElement>("[data-entry-id]")?.dataset.entryId ?? null
      : null;
    scrollMemory.current.remember(stateRef.current.parentId, {
      scrollTop: scroll?.scrollTop ?? 0,
      selectionAnchorId: focusedEntry ?? stateRef.current.selectedIds.at(-1) ?? null,
    });
  }, [pageRef, stateRef]);

  // UI-R62 B (amended): navigation goes straight through — never waits for an animation.
  // Remember the leaving folder's scroll, then mark the direction so the incoming list
  // transition plays on the same commit.
  const transitionFolder = useCallback((direction: "forward" | "back", commit: () => void) => {
    rememberCurrentFolder();
    markFolderNavigation?.(direction);
    commit();
  }, [markFolderNavigation, rememberCurrentFolder]);

  const [details, setDetails] = useState<{
    entryId: string; sessionId: string; epoch: number; anchor: HTMLElement; initialEntry: DriveEntry | null; result: DetailResult | null;
  } | null>(null);
  const [context, setContext] = useState<{
    entry: CollectionEntry; sessionId: string; epoch: number; anchor: HTMLElement; x: number; y: number;
  } | null>(null);
  const [blankContext, setBlankContext] = useState<{
    sessionId: string; anchor: HTMLElement; x: number; y: number;
  } | null>(null);

  const navTargetDisplay = useCallback((targetId: string | null, facet: FilesState["facet"]) => {
    const resolved = displayModes?.resolve(folderDisplayKey(targetId, facet));
    return resolved
      ? {
          query: { sortField: resolved.sortField, sortDirection: resolved.sortDirection, foldersFirst: resolved.foldersFirst },
          viewMode: resolved.viewMode,
        }
      : {};
  }, [displayModes]);

  const navigateToFolder = useCallback((targetId: string | null) => {
    setPendingSelect(null);
    pendingScrollEntryId.current = null;
    if (targetId === null) {
      focusAfterNavigation.current = true;
      transitionFolder("back", () => updateFiles((prev) => beginDirectoryNavigation(prev, {
          parentId: null,
          breadcrumbs: [{ id: null, name: zhCN.files.rootAncestor }],
          ...navTargetDisplay(null, prev.facet),
        })));
      return;
    }
    const port = drivePortRef.current;
    if (!port.getEntry) return;
    const expected = sessionId;
    void port.getEntry({ entryId: targetId, expectedSessionId: expected }).then((detail) => {
      if (stateRef.current.sessionId !== expected) return;
      focusAfterNavigation.current = true;
      transitionFolder("back", () => updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: targetId,
        breadcrumbs: [...detail.locationPath, { id: targetId, name: detail.name }],
        ...navTargetDisplay(targetId, prev.facet),
      })));
    }, () => undefined);
  }, [drivePortRef, navTargetDisplay, sessionId, stateRef, transitionFolder, updateFiles]);

  /** BRW-B16.3: leaving a facet folder back to the facet list paints its B15 snapshot. */
  const returnToFacetList = useCallback(() => {
    const facet = stateRef.current.facet;
    if (!facet) return;
    setPendingSelect(null);
    pendingScrollEntryId.current = null;
    const snapshot = readFacetSnapshot(sessionId, facet);
    if (snapshot) restoreFacetScroll?.(snapshot.scrollTop, snapshot.state.items.length);
    transitionFolder("back", () => updateFiles((prev) => restoreFacetList(prev, snapshot?.state ?? null, navTargetDisplay(null, facet))));
  }, [navTargetDisplay, restoreFacetScroll, sessionId, stateRef, transitionFolder, updateFiles]);

  const handleNavigateCrumb = useCallback((segment: BreadcrumbItem) => {
    if (segment.id === null && stateRef.current.facet && stateRef.current.parentId !== null) {
      returnToFacetList();
      return;
    }
    const idx = stateRef.current.breadcrumbs.findIndex((b) => b.id === segment.id);
    if (idx === -1 || idx === stateRef.current.breadcrumbs.length - 1) return;
    setPendingSelect(null);
    pendingScrollEntryId.current = null;
    if (searchOrigin) {
      const originIdx = stateRef.current.breadcrumbs.findIndex((b) => b.id === searchOrigin.folderId);
      if (originIdx === -1 || idx < originIdx) searchOrigin.onClear();
    }
    transitionFolder("back", () => updateFiles((prev) => beginDirectoryNavigation(prev, {
      parentId: segment.id,
      breadcrumbs: prev.breadcrumbs.slice(0, idx + 1),
      ...navTargetDisplay(segment.id, prev.facet),
    })));
  }, [navTargetDisplay, returnToFacetList, searchOrigin, stateRef, transitionFolder, updateFiles]);

  useEffect(() => {
    if (!navigateRequest || navigateRequest.token === lastNavigateToken.current) return;
    lastNavigateToken.current = navigateRequest.token;
    setPendingSelect(navigateRequest.selectEntryId ?? null);
    const target = navigateRequest.path.at(-1);
    if (target) {
      if (stateRef.current.parentId === target.id
        && navigateRequest.path.length > stateRef.current.breadcrumbs.length) {
        // R59-E N1: same folder, fuller breadcrumb from the late network fill —
        // patch the path row only, never a reload. An open of the folder the
        // user already sees keeps the normal reload (fresh extract results).
        updateFiles((prev) => prev.parentId === target.id
          ? { ...prev, breadcrumbs: navigateRequest.path }
          : prev);
        onNavigateConsumed?.();
        return;
      }
      const direction = navigateRequest.path.length > stateRef.current.breadcrumbs.length ? "forward" : "back";
      focusAfterNavigation.current = true;
      transitionFolder(direction, () => updateFiles((prev) => beginDirectoryNavigation(prev, {
        parentId: target.id,
        breadcrumbs: navigateRequest.path,
        ...navTargetDisplay(target.id, prev.facet),
      })));
    }
    onNavigateConsumed?.();
  }, [navTargetDisplay, navigateRequest, onNavigateConsumed, stateRef, transitionFolder, updateFiles]);

  useEffect(() => {
    if (!pendingSelect) return;
    if (state.loadStatus === "error") {
      setPendingSelect(null);
      return;
    }
    if (state.items.some((item) => item.id === pendingSelect)) {
      pendingScrollEntryId.current = pendingSelect;
      setPendingSelect(null);
      updateFiles((prev) => selectFilesEntry(prev, pendingSelect, false));
    } else if ((state.loadStatus === "ready" || state.loadStatus === "empty") && state.nextCursor === null) {
      setPendingSelect(null);
    }
  }, [pendingSelect, state.items, state.loadStatus, state.nextCursor, updateFiles]);

  const handleOpenEntry = useCallback((entry: CollectionEntry) => {
    // BRW-B16.1: a folder opened inside a facet stays on the facet tab and lists
    // its children through the normal folder path (the facet tab only steers the
    // sidebar highlight and the crumb root; the request goes to listDirectory).
    if (entry.kind === "folder") {
      setPendingSelect(null);
      pendingScrollEntryId.current = null;
      transitionFolder("forward", () => updateFiles((prev) =>
        beginDirectoryNavigation(prev, {
          parentId: entry.id,
          breadcrumbs: [...prev.breadcrumbs, { id: entry.id, name: entry.name }],
          ...navTargetDisplay(entry.id, prev.facet),
        })));
      return;
    }
    if (canOpenMediaEntry(entry, onOpenMedia) && onOpenMedia) {
      onOpenMedia({ id: entry.id, name: entry.name, category: entry.category });
      return;
    }
    onOpenArchive?.({ id: entry.id, name: entry.name });
  }, [navTargetDisplay, onOpenArchive, onOpenMedia, transitionFolder, updateFiles]);

  const handleSelectEntry = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    updateFiles((prev) => selectFilesEntry(prev, entryId, modifiers));
  }, [updateFiles]);

  const handleToggleSelectAll = useCallback(() => {
    updateFiles((prev) => toggleSelectAllLoaded(prev));
  }, [updateFiles]);

  const handleChangeViewMode = useCallback((mode: CollectionViewMode) => {
    displayModes?.saveView(folderDisplayKey(stateRef.current.parentId, stateRef.current.facet), mode);
    updateFiles((prev) => setFilesViewMode(prev, mode));
  }, [displayModes, stateRef, updateFiles]);

  useLayoutEffect(() => {
    const scroll = pageRef.current?.closest<HTMLElement>(".mp-content-scroll");
    if (focusAfterNavigation.current) {
      queryPageHeading(pageRef.current)?.focus({ preventScroll: true });
      focusAfterNavigation.current = false;
    }
    // BRW-B15: the facet LIST scroll belongs to the facet snapshot; BRW-B16: a folder
    // inside a facet uses the normal folder scroll memory.
    if (!scroll || (state.facet && state.parentId === null)
      || restoredEpoch.current === state.collectionEpoch) return;
    if (state.loadStatus !== "ready" && state.loadStatus !== "empty") {
      scroll.scrollTop = 0;
      return;
    }

    if (pendingScrollEntryId.current) {
      // A restored scroll must not clobber the deep-link scroll-into-view.
      restoredEpoch.current = state.collectionEpoch;
      return;
    }
    restoredEpoch.current = state.collectionEpoch;
    const memory = scrollMemory.current.read(state.parentId);
    const restoredTop = memory?.scrollTop ?? 0;
    scroll.scrollTop = restoredTop;
    const epoch = state.collectionEpoch;
    if (restoreScrollFrame.current !== null) cancelAnimationFrame(restoreScrollFrame.current);
    restoreScrollFrame.current = requestAnimationFrame(() => {
      restoreScrollFrame.current = null;
      if (stateRef.current.collectionEpoch !== epoch || !scroll.isConnected) return;
      scroll.scrollTop = restoredTop;
      scroll.dispatchEvent(new Event("scroll"));
    });
    if (memory?.selectionAnchorId && state.items.some((item) => item.id === memory.selectionAnchorId)) {
      updateFiles((prev) => prev.collectionEpoch === state.collectionEpoch
        ? selectFilesEntry(prev, memory.selectionAnchorId!, { additive: false, range: false })
        : prev);
    }
  }, [pageRef, state.collectionEpoch, state.items, state.loadStatus, state.parentId, stateRef, updateFiles]);

  useLayoutEffect(() => {
    const entryId = pendingScrollEntryId.current;
    if (!entryId) return;
    pendingScrollEntryId.current = null;
    if (restoreScrollFrame.current !== null) {
      cancelAnimationFrame(restoreScrollFrame.current);
      restoreScrollFrame.current = null;
    }
    const nodes = pageRef.current?.querySelectorAll<HTMLElement>("[data-entry-id]");
    const target = nodes ? Array.from(nodes).find((node) => node.dataset.entryId === entryId) : undefined;
    target?.scrollIntoView?.({ block: "nearest" });
  }, [pageRef, state.collectionEpoch, state.items, state.selectedIds]);

  const detail = details?.sessionId === sessionId && details.epoch === state.collectionEpoch ? details : null;
  const openContext = context?.sessionId === sessionId && context.epoch === state.collectionEpoch ? context : null;
  const openBlankContext = blankContext?.sessionId === sessionId ? blankContext : null;

  const requestDetails = useCallback((entryId: string, anchor: HTMLElement) => {
    const port = drivePortRef.current;
    if (!port.getEntry) return;
    const request = ++detailRequest.current;
    const epoch = stateRef.current.collectionEpoch;
    const initialEntry = stateRef.current.items.find((item) => item.id === entryId) ?? null;
    setDetails({ entryId, sessionId, anchor, epoch, initialEntry, result: null });
    const current = () => mountedRef.current && detailRequest.current === request
      && collectionScope.current.sessionId === sessionId && collectionScope.current.epoch === epoch;
    const fail = (error: unknown) => {
      if (!current()) return;
      const parsed = parseDrivePortError(error);
      setDetails({ entryId, sessionId, anchor, epoch, initialEntry, result: { error: parsed } });
      if (parsed.code === "session_changed") onSessionChangedRef.current(parsed, sessionId);
    };
    void port.getEntry({ entryId, expectedSessionId: sessionId }).then((output) => {
      if (!current()) return;
      const data = parseDriveDetail(output);
      if (!data || data.id !== entryId) {
        fail({ code: "drive_invalid_response", messageKey: "drive.invalid_response", retry: "none" });
        return;
      }
      setDetails({ entryId, sessionId, anchor, epoch, initialEntry, result: { data } });
    }, fail);
  }, [collectionScope, drivePortRef, mountedRef, onSessionChangedRef, sessionId, stateRef]);

  const closeDetails = useCallback((restoreFocus: boolean) => {
    detailRequest.current += 1;
    setDetails(null);
    if (restoreFocus) queueMicrotask(() => {
      const target = detail?.anchor.isConnected ? detail.anchor : queryPageHeading(pageRef.current);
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
