import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { FilterChip, FilterChips } from "../../components/FilterChips";
import { MenuItem } from "../../components/MenuItem";
import { newFolderCommand, refreshCommand, selectAllCommand, useKeptScroll, usePagePanel, viewCommand } from "../../components/page";
import { PAGE_KEYS, useKeyHint } from "../../components/shortcuts";
import { DriveDetails } from "./DriveDetails";
import { DriveMenu, DriveMenuSeparator } from "./DriveMenu";
import { DriveSort } from "./DriveSort";
import { NameDialog } from "./dialogs/NameDialog";
import { TarPackDialog } from "./dialogs/TarPackDialog";
import { BatchDialogs } from "./dialogs/BatchDialogs";
import { TarFinishedToast } from "./dialogs/TarFinishedToast";
import { createSelectionActionGroups, SelectionBar } from "./components/SelectionBar";

import { FilesBody } from "./components/FilesBody";
import { BackUpButton } from "./components/BackUpButton";
import { Button, CollectionRecentSubmenu, ContentHeaderTools, FilesBreadcrumbs, Icon, IconButton, PageHeader, SelectAllButton, SelectionActionMenuItems, SelectionSummary, useActivationEpoch, type BreadcrumbItem, type CollectionEntry, type RecentCollection } from "../../components";
import { zhCN } from "../../locales/zh-CN";
import { DropOverlay, useFileDrop, type DropPort, type UploadDroppedEvent, type UploadTarget } from "../uploads";
import { toCollectionEntry } from "./format";
import { useFilesAnnouncements } from "./hooks/useFilesAnnouncements";
import { useDirectoryListing } from "./hooks/useDirectoryListing";
import { useFacetSnapshotPrefetch } from "./hooks/useFacetSnapshotPrefetch";
import { useFilesRefresh } from "./hooks/useFilesRefresh";
import "./files.css";
import { useFilesNavigation } from "./hooks/useFilesNavigation";
import { useThumbnails } from "./hooks/useThumbnails";
import { thumbnailUrlCache } from "../../components/thumbnailUrlCache";
import { useBatchOperations, type TrashUndoResult } from "./hooks/useBatchOperations";
import { useNameDialog } from "./hooks/useNameDialog";
import { useTarPack } from "./hooks/useTarPack";
import { beginDirectoryNavigation, facetTitle, patchFilesEntry } from "./state/reducer";
import { selectFilesEntry } from "./state/selection";
import {
  canOpenMediaEntry, canPackSelectionAsTar, canUnpackSelection, duplicateScopeOfSelection, getAvailableFilters, getFilesPageTitle,
  getSelectedEntries, hasWriteCapabilities, isSelectionBarOpen, runningTarActions,
} from "./state/selectors";
import type { DriveDisplayModesController } from "./state/displayModeMemory";
import type { BatchItemResult, DriveEntry, DriveFacet, DrivePort, DrivePortError } from "./state/types";
import type { BatchRenameOpenRequest } from "../../domain/batchRename";
import type { OpenedArchive } from "../../domain/drive";
import type { NamesTakenLookup } from "../../domain/namesTaken";
import type { TarPackInput, TarPackResult, TarTaskSnapshot, TarUnpackInput } from "../../domain/cloud";
import type { DuplicateScope } from "../../domain/duplicates";
import { DURATION, EASE, runInterruptibleAnimation } from "../../components/motion";

const systemNow = () => new Date();
export type { TrashUndoResult };

export interface FilesPageProps {
  onAddToCollections?: (entryIds: string[]) => void;
  onImportToLibrary?: (folderIds: string[]) => void;
  recentCollections?: RecentCollection[];
  onQuickAddToCollection?: (entryIds: string[], collectionId: string) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onVisibleCollectionEntriesChange?: (entries: readonly CollectionEntry[]) => void;
  active?: boolean;
  localPins?: ReturnType<typeof import("./hooks/useLocalPins").useLocalPins>;
  sessionId: string;
  drivePort: DrivePort;
  /** NAM-2/NAM-3: exact-name lookup for the name dialog inline hint. */
  namesTaken?: NamesTakenLookup;
  canList?: boolean;
  toolbarActionsHost?: HTMLElement | null;
  now?: () => Date;
  rootResetSignal: number;
  /** Bumped when another page changed the drive (e.g. trash restore); re-reads the current directory first page. */
  contentRevision?: number;
  /** BRW-B18a: a completed trash restore; the listing re-inserts (same scope) and silently revalidates. */
  trashRestore?: { key: number; restoredIds: string[] } | null;
  /**
   * OQ-03/§2.7: App owns `{sessionId, confirmedIds}`. FilesPage reports the succeeded subset;
   * `toast` is true only for an all-success batch (partial batches show one persistent T3).
   */
  onTrashSucceeded?: (entryIds: string[], options: { toast: boolean }) => void;
  /** App-owned one-shot undo used by the partial T3; App validates the stored target. */
  onUndoTrash?: () => Promise<TrashUndoResult>;
  /** Mirrors App's authoritative target so a persistent partial T3 cannot expose a stale action. */
  canUndoTrash?: boolean;
  onPublishFeedback?: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void;
  moveToTrash?: (input: { entryIds: string[]; expectedSessionId: string; requestId: string }) => Promise<BatchItemResult[]>;
  reconcileTrashMutation?: DrivePort["reconcileMutation"];
  onSessionChanged: (error: DrivePortError, expectedSessionId: string) => void;
  onDownload?: (entries: DriveEntry[], onEnqueued?: () => void) => void;
  onSetWallpaper?: (entryId: string) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onOpenArchive?: (entry: OpenedArchive) => void;
  onOpenMedia?: (entry: { id: string; name: string; category: string }) => void;
  hostActionRequest?: { token: number; action: string; entry: DriveEntry } | null;
  onHostActionConsumed?: () => void;
  navigateRequest?: { token: number; path: BreadcrumbItem[]; selectEntryId?: string } | null;
  onNavigateConsumed?: () => void;
  /** FE-NAV-03: lets App route uploads to the folder currently shown. */
  onCurrentFolderChange?: (folderId: string | null) => void;
  tarTasks?: TarTaskSnapshot[];
  createTarPack?: (input: TarPackInput) => Promise<TarPackResult>;
  tarNameManagedByServer?: boolean;
  unpackTar?: (input: TarUnpackInput) => Promise<TarPackResult>;
  getTarStatus?: (input: { operationId: string; expectedSessionId: string }) => Promise<TarTaskSnapshot>;
  /** M7-D02/BRW-B16: recent/starred facet tab; the facet list loads through listFacet, folders opened inside it through the normal folder path. */
  facet?: DriveFacet | null;
  /** R59-E N2 / BRW-B17: the folder view was opened from the search results page; title-row back returns there only at originFolderId. */
  backToSearch?: { originFolderId: string | null; onBack: () => void; onClear: () => void };
  displayModes?: DriveDisplayModesController;
  /** BRN-01/BRN-08: App-owned batch rename entry; the page keeps its own list in sync. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
  onFindDuplicates?: (scope: DuplicateScope) => void;
  /** TRF-DD01: native drop events; the overlay only arms on the drive root or a folder inside it. */
  dropPort?: DropPort;
  onUploadDrop?: (event: UploadDroppedEvent, target: UploadTarget) => void;
}

export function FilesPage({
  onAddToCollections,
  onImportToLibrary,
  recentCollections = [],
  onQuickAddToCollection,
  collectionMemberships,
  onVisibleCollectionEntriesChange,
  active = true, localPins, sessionId, drivePort, namesTaken, canList = true, toolbarActionsHost, now = systemNow,
  rootResetSignal, contentRevision = 0, trashRestore, onTrashSucceeded, onUndoTrash, canUndoTrash = false,
  onPublishFeedback, moveToTrash, reconcileTrashMutation, onSessionChanged,
  onDownload, onSetWallpaper, onShare, onOpenArchive, onOpenMedia, hostActionRequest, onHostActionConsumed,
  navigateRequest, onNavigateConsumed, onCurrentFolderChange,
  tarTasks = [], createTarPack, tarNameManagedByServer = false, unpackTar, getTarStatus,
  facet = null, backToSearch, displayModes, onBatchRename, onFindDuplicates,
  dropPort, onUploadDrop,
}: FilesPageProps) {
  const page = useRef<HTMLDivElement>(null);
  const tail = useRef<HTMLDivElement>(null);
  const listTransitionRef = useRef<Animation | null>(null);
  const [folderTransition, setFolderTransition] = useState<{ token: number; direction: "forward" | "back" }>({ token: 0, direction: "forward" });
  const [isCompactViewport, setIsCompactViewport] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.innerWidth <= 1120 : false,
  );
  const [highlightedEntryIds, setHighlightedEntryIds] = useState<string[]>([]);
  const batchHighlightTimer = useRef<number | null>(null);
  useEffect(() => () => { if (batchHighlightTimer.current !== null) window.clearTimeout(batchHighlightTimer.current); }, []);

  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const mq = window.matchMedia("(max-width: 1120px)");
    const update = () => setIsCompactViewport(mq.matches);
    update();
    mq.addEventListener("change", update);
    return () => mq.removeEventListener("change", update);
  }, []);

  const { announcement, announce, showToast, showError } = useFilesAnnouncements({ onPublishFeedback });
  useFacetSnapshotPrefetch({ sessionId, drivePort, canList, displayModes });
  const listing = useDirectoryListing({
    sessionId, drivePort, canList, facet, rootResetSignal, contentRevision, trashRestore,
    pageRef: page, tailRef: tail, onSessionChanged,
    displayModes,
  });
  const { state, stateRef, collectionScope, mountedRef, drivePortRef, onSessionChangedRef, updateFiles } = listing;
  const filesScroll = useKeptScroll({
    active,
    scopeKey: `${sessionId}:${state.facet ?? "files"}:${state.parentId ?? "root"}`,
    containerRef: page,
    restoreHere: false,
  });
  useEffect(() => { onCurrentFolderChange?.(state.parentId); }, [onCurrentFolderChange, state.parentId]);
  const activationEpoch = useActivationEpoch(active);
  const refresh = useFilesRefresh({
    active, activationEpoch, sessionId, drivePort, stateRef, mountedRef,
    onRetryInitial: listing.handleRetryInitial, onPublishFeedback,
  });
  // THC-S16 (PR-2): the files grid/list wires img onLoad to onThumbnailLoad,
  // so unloaded handles get one late upgrade ask per tile per view.
  const { thumbnailUrls, folderPreviews, onVisibleEntriesChange, onThumbnailError, onThumbnailLoad } = useThumbnails({ sessionId, drivePort, scope: `${state.collectionEpoch}:${activationEpoch}`, upgrade: true });
  const onVisibleFileEntriesChange = useCallback((entries: readonly CollectionEntry[]) => { onVisibleEntriesChange(entries); onVisibleCollectionEntriesChange?.(entries); }, [onVisibleEntriesChange, onVisibleCollectionEntriesChange]);

  // UI-R62 B (amended): no outgoing phase. Navigation and data loading start immediately and
  // are never delayed by an animation. The incoming list transition is keyed only to an
  // explicit folder-navigation token, so silent refreshes, facet switches and search never animate.
  const markFolderNavigation = useCallback((direction: "forward" | "back") => {
    setFolderTransition((current) => ({ token: current.token + 1, direction }));
  }, []);

  // UI-R62 B incoming transition: runs before paint, keyed to the navigation token so it fires
  // for cached (instant) answers too and never re-runs when later data arrives in the same folder.
  const enteredTokenRef = useRef(0);
  useLayoutEffect(() => {
    if (folderTransition.token === 0 || enteredTokenRef.current === folderTransition.token) return;
    const list = page.current?.querySelector<HTMLElement>(".mp-file-region");
    if (!list) return;
    enteredTokenRef.current = folderTransition.token;
    const offset = folderTransition.direction === "back" ? -16 : 16;
    runInterruptibleAnimation(
      list,
      listTransitionRef,
      [{ opacity: 0, transform: `translateX(${offset}px)` }, { opacity: 1, transform: "translateX(0)" }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.normal, easing: EASE.standard },
    );
  }, [folderTransition, state.loadStatus, state.items, state.viewMode]);

  const nav = useFilesNavigation({
    sessionId, state, stateRef, collectionScope, mountedRef, drivePortRef, onSessionChangedRef,
    pageRef: page, updateFiles, navigateRequest, onNavigateConsumed,
    restoreFacetScroll: listing.restoreFacetScroll,
    onOpenArchive, onOpenMedia, displayModes, markFolderNavigation,
    searchOrigin: backToSearch ? { folderId: backToSearch.originFolderId, onClear: backToSearch.onClear } : undefined,
  });
  const selectedEntries = useMemo(() => getSelectedEntries(state.items, state.selectedIds), [state.items, state.selectedIds]);
  const onDownloadSelection = useCallback((entries: DriveEntry[]) => {
    const requestedIds = new Set(entries.map((entry) => entry.id));
    onDownload?.(entries, () => {
      updateFiles((prev) => {
        const selectedIds = prev.selectedIds.filter((id) => !requestedIds.has(id));
        return selectedIds.length === prev.selectedIds.length
          ? prev
          : { ...prev, selectedIds, selectionAnchorId: requestedIds.has(prev.selectionAnchorId ?? "") ? null : prev.selectionAnchorId };
      });
      // UX-01 rollback (FB-06 2026-12-19): a full enqueue rejection restores the cleared selection.
      return () => updateFiles((prev) => {
        const restored = [...requestedIds].filter((id) => !prev.selectedIds.includes(id) && prev.items.some((item) => item.id === id));
        return restored.length === 0 ? prev : { ...prev, selectedIds: [...prev.selectedIds, ...restored] };
      });
    });
  }, [onDownload, updateFiles]);
  const allSelectedStarred = selectedEntries.length > 0 && selectedEntries.every((item) => item.starred);
  // BRN-08: per-success in-place name patch; App coalesces the one refresh.
  const openBatchRename = useMemo(() => {
    if (!onBatchRename || !drivePort.renameEntry) return undefined;
    return () => onBatchRename({
      entries: selectedEntries.map((entry) => ({ id: entry.id, name: entry.name, kind: entry.kind })),
      onRenamed: (entryId, newName) => {
        updateFiles((prev) => patchFilesEntry(prev, entryId, { name: newName }));
        setHighlightedEntryIds((ids) => ids.includes(entryId) ? ids : [...ids, entryId]);
        if (batchHighlightTimer.current !== null) window.clearTimeout(batchHighlightTimer.current);
        batchHighlightTimer.current = window.setTimeout(() => setHighlightedEntryIds([]), 600);
      },
    });
  }, [onBatchRename, drivePort.renameEntry, selectedEntries, updateFiles]);

  const batchOps = useBatchOperations({
    sessionId, drivePort, stateRef, mountedRef, onSessionChangedRef, updateFiles,
    selectedEntries, allSelectedStarred, moveToTrash, reconcileTrashMutation, unpackTar, getTarStatus,
    onTrashSucceeded, onUndoTrash, announce, showToast, showError, navigateToFolder: nav.navigateToFolder,
  });
  const nameDlg = useNameDialog({
    sessionId, active, drivePort, stateRef, mountedRef, updateFiles, announce,
    finishBatch: batchOps.finishBatch, handleWriteError: batchOps.handleWriteError, namesTaken,
  });
  const tar = useTarPack({
    sessionId, stateRef, mountedRef, tarTasks, createTarPack, updateFiles,
    finishBatch: batchOps.finishBatch, handleWriteError: batchOps.handleWriteError,
    onPublishFeedback,
  });

  const lastHostToken = useRef(0);
  useEffect(() => {
    if (!hostActionRequest || hostActionRequest.token === lastHostToken.current) return;
    const { action, entry } = hostActionRequest;
    if (action === "details" && !page.current) return;
    lastHostToken.current = hostActionRequest.token;
    if (action === "details" && page.current) {
      nav.requestDetails(entry.id, page.current);
    } else if (action === "rename") {
      nameDlg.openNameDialog("rename", entry, null);
    } else if (action === "move" || action === "copy") {
      batchOps.openPickerForEntries(action, [entry], null);
    } else if (action === "trash") {
      batchOps.openTrashConfirmForEntries([entry], null);
    } else if (action === "star") {
      batchOps.runStarForEntries([entry]);
    } else if (action === "unpackTar") {
      batchOps.unpackEntries([entry]);
    }
    onHostActionConsumed?.();
  }, [hostActionRequest, onHostActionConsumed, nav, nameDlg, batchOps, page.current]);

  const entryCache = useRef<{ epoch: number; now: typeof now; time: Date; entries: WeakMap<DriveEntry, CollectionEntry> } | null>(null);
  const tarActions = useMemo(() => runningTarActions(state.pendingOverlay), [state.pendingOverlay]);
  const collectionItems = useMemo(() => {
    if (!entryCache.current || entryCache.current.epoch !== state.collectionEpoch || entryCache.current.now !== now) {
      entryCache.current = { epoch: state.collectionEpoch, now, time: now(), entries: new WeakMap() };
    }
    const cache = entryCache.current;
    return [...state.items].sort((a, b) => Number(localPins?.pinnedIds.has(b.id) ?? false) - Number(localPins?.pinnedIds.has(a.id) ?? false)).map((item) => {
      const tarAction = tarActions.get(item.id);
      const marks = {
        pinned: localPins?.pinnedIds.has(item.id), changeHighlighted: highlightedEntryIds.includes(item.id),
        // The time is the one value that a row and a card show at every width.
        ...(tarAction ? { pending: true, modifiedLabel: zhCN.files.tarRunning[tarAction] } : undefined),
      };
      const cached = cache.entries.get(item);
      if (cached && !folderPreviews.has(item.id)) return { ...cached, ...marks };
      const entry = toCollectionEntry(item, cache.time);
      const previews = folderPreviews.get(item.id);
      if (previews && !entry.previewChildren) return { ...entry, previewChildren: previews, ...marks };
      cache.entries.set(item, entry);
      return { ...entry, ...marks };
    });
  }, [state.items, state.collectionEpoch, now, folderPreviews, localPins?.pinnedIds, highlightedEntryIds, tarActions]);
  // SEL-R3: the header 全选 scope is every loaded selectable id in display order (pinned first).
  const selectionScopeIds = useMemo(() => collectionItems.map((item) => item.id), [collectionItems]);
  const allSelectedPinned = selectedEntries.length > 0 && selectedEntries.every((entry) => localPins?.pinnedIds.has(entry.id));
  const togglePin = () => { if (!localPins) return; if (allSelectedPinned) void localPins.unpinEntries(selectedEntries.map((entry) => entry.id)); else void localPins.pinEntries(selectedEntries.filter((entry) => !localPins.pinnedIds.has(entry.id)), state.parentId); };
  const filters = getAvailableFilters(state.parentId);

  const isRoot = state.parentId === null;
  // BRW-B16: the facet tab is only a facet LIST while at root; a folder opened inside
  // a facet gets the normal folder header (back button, folder title) under the facet tab.
  const facetList = Boolean(state.facet) && isRoot;
  // R59-C: the back control mirrors the breadcrumb parent and sits at the start of the title row.
  // Hidden at root and in the facet lists; the search results are a separate page.
  const parentCrumb = canList && !facetList && !isRoot ? state.breadcrumbs.at(-2) ?? null : null;
  // BRW-B17 (R16): offer "return to search" ONLY while the files view is at the exact origin folder.
  const atSearchOrigin = Boolean(backToSearch && !facetList && state.parentId === backToSearch.originFolderId);
  const title = getFilesPageTitle({
    facet: state.facet, facetTitleLabel: state.facet ? facetTitle(state.facet) : "",
    isRoot, defaultTitle: zhCN.files.title, lastBreadcrumbName: state.breadcrumbs.at(-1)?.name,
  });
  // TRF-DD01/DD04: the drop surface arms only on the drive root or a folder
  // inside it (facet lists and other pages never subscribe). Internal HTML5
  // row drags never reach the port, so they can never show the overlay.
  const dropEnabled = active && facet === null && Boolean(dropPort);
  const [dropHost, setDropHost] = useState<HTMLElement | null>(null);
  useEffect(() => {
    setDropHost(dropEnabled ? page.current?.closest<HTMLElement>(".mp-scroll-wrap") ?? null : null);
  }, [dropEnabled]);
  const handleNativeDrop = useCallback((event: UploadDroppedEvent) => {
    onUploadDrop?.(event, { id: state.parentId, name: title });
  }, [onUploadDrop, state.parentId, title]);
  const { dragOver } = useFileDrop({
    dropPort: dropEnabled ? dropPort : undefined,
    active: dropEnabled,
    onDropped: handleNativeDrop,
  });
  const hasWritePort = hasWriteCapabilities(drivePort, moveToTrash, onShare) || Boolean(onAddToCollections) || Boolean(localPins && drivePort.pinEntry && drivePort.unpinEntry);
  const duplicateScope = duplicateScopeOfSelection(selectedEntries);
  const tarBusy = selectedEntries.some((entry) => tarActions.has(entry.id));
  const canPackTar = Boolean(createTarPack) && !tarBusy && canPackSelectionAsTar(selectedEntries, state.selectedIds, state.parentId);
  const canUnpackTar = Boolean(unpackTar) && !tarBusy && canUnpackSelection(selectedEntries, state.selectedIds);
  const selectionBarOpen = isSelectionBarOpen({
    selectedCount: state.selectedIds.length, drivePort, onShare, onDownload, tarAction: canPackTar || canUnpackTar, moveToTrash,
  });
  const { openContext, detail } = nav;
  const contextSelectedIds = openContext && state.selectedIds.includes(openContext.entry.id)
    ? state.selectedIds : openContext ? [openContext.entry.id] : [];
  const contextSelectedEntries = getSelectedEntries(state.items, contextSelectedIds);
  const contextAllSelectedStarred = contextSelectedEntries.length > 0 && contextSelectedEntries.every((entry) => entry.starred);
  const contextAllSelectedPinned = contextSelectedEntries.length > 0
    && contextSelectedEntries.every((entry) => localPins?.pinnedIds.has(entry.id));
  const singleContextEntry = contextSelectedIds.length <= 1;
  const contextOpenAction = Boolean(openContext && singleContextEntry && !tarActions.has(openContext.entry.id)
    && (openContext.entry.kind === "folder" || canOpenMediaEntry(openContext.entry, onOpenMedia)));
  const contextDetailsAction = Boolean(drivePort.getEntry && contextSelectedIds.length === 1);
  const contextFirstGroupCount = Number(contextOpenAction) + Number(contextDetailsAction);
  const contextMiddleCount = Number(Boolean(drivePort.setStarred)) + Number(Boolean(localPins)) + Number(Boolean(onAddToCollections));
  const selectionBarProps = {
    open: selectionBarOpen || Boolean((localPins || onAddToCollections || (onFindDuplicates && duplicateScope)) && selectedEntries.length),
    onAddToCollections: onAddToCollections ? () => onAddToCollections(state.selectedIds) : undefined,
    onFindDuplicates: onFindDuplicates && duplicateScope ? () => onFindDuplicates(duplicateScope) : undefined,
    allSelectedPinned, onTogglePin: localPins ? togglePin : undefined, drivePort, selectedIds: state.selectedIds,
    selectedEntries, items: state.items, allSelectedStarred, hasMoveToTrash: Boolean(moveToTrash),
    hasCreateTarPack: canPackTar, onShare, onRunStar: batchOps.runStar,
    onRequestDetails: nav.requestDetails, onDownload: onDownload ? onDownloadSelection : undefined,
    onSetWallpaper, onOpenTarDialog: tar.openTarDialog,
    onUnpackTar: canUnpackTar ? () => batchOps.unpackEntries(selectedEntries) : undefined,
    onOpenPicker: batchOps.openPicker,
    onOpenRename: (entry: DriveEntry | undefined, origin: HTMLElement | null) => nameDlg.openNameDialog("rename", entry, origin),
    onBatchRename: openBatchRename, onOpenTrashConfirm: batchOps.openTrashConfirm,
  };
  const selectionActionGroups = createSelectionActionGroups(selectionBarProps);
  const selectionActionById = new Map(selectionActionGroups.flat().map((action) => [action.id, action]));
  const wallpaperMenuAction = selectionActionById.get("wallpaper");
  const contextFileActionCount = Number(Boolean(drivePort.renameEntry && contextSelectedIds.length === 1))
    + Number(Boolean(openBatchRename && contextSelectedIds.length >= 2))
    + Number(Boolean(drivePort.listFolders && drivePort.moveEntries))
    + Number(Boolean(drivePort.listFolders && drivePort.copyEntries)) + Number(Boolean(onDownload))
    + Number(Boolean(wallpaperMenuAction)) + Number(Boolean(onShare))
    + Number(canPackTar || canUnpackTar) + Number(Boolean(onFindDuplicates && duplicateScope))
    + Number(Boolean(openContext?.entry.kind === "folder" && onFindDuplicates));
  // A selection is all folders or all `.tar` files, so at most one of the two is there.
  const tarMenuAction = selectionActionById.get("archive") ?? selectionActionById.get("unpack");

  // CONS-R5: the keyboard contract lives on the list (FileList → listShortcuts). Ctrl/Cmd+A mirrors
  // the 全选 button's scope (CONS-R1); Delete = the page's primary removal, the same function as the
  // bottom bar (CONS-R6 → openTrashConfirm); F2 opens the rename dialog for a single selection.
  // The old page-level Delete handler is removed so the key fires exactly once.
  const selectIds = useCallback((ids: string[]) => {
    updateFiles((prev) => ({ ...prev, selectedIds: ids, selectionAnchorId: null }));
  }, [updateFiles]);
  const onSelectAllKey = useCallback(() => selectIds(selectionScopeIds), [selectIds, selectionScopeIds]);
  const onRenameKey = useMemo(() => {
    if (!drivePort.renameEntry) return undefined;
    return () => { if (selectedEntries.length === 1) nameDlg.openNameDialog("rename", selectedEntries[0], null); };
  }, [drivePort.renameEntry, nameDlg, selectedEntries]);
  const onDeleteKey = moveToTrash ? batchOps.openTrashConfirm : undefined;
  const createFolder = (origin: HTMLElement) => nameDlg.openNameDialog("create", undefined, origin);
  const goBack = atSearchOrigin && backToSearch ? backToSearch.onBack
    : parentCrumb ? () => nav.handleNavigateCrumb(parentCrumb) : undefined;
  const newFolderHint = useKeyHint()(zhCN.files.newFolder, PAGE_KEYS.newFolder);
  const pageMenu = usePagePanel({
    page, active, menuLabel: zhCN.files.contextBlankLabel,
    commands: [
      drivePort.createFolder && !facetList && newFolderCommand({ label: zhCN.files.newFolder, onSelect: createFolder }),
      viewCommand({ viewMode: state.viewMode, toGridLabel: zhCN.files.viewToGrid, toListLabel: zhCN.files.viewToList, onChange: nav.handleChangeViewMode }),
      canList && refreshCommand({ label: zhCN.files.refreshLabel, disabled: state.loadStatus === "loading", onSelect: refresh }),
      selectAllCommand({ ids: selectionScopeIds, selectedIds: state.selectedIds, onChange: selectIds, label: zhCN.transfers.toggleAllSelectionLabel }),
    ],
    selection: { count: state.selectedIds.length, onDelete: onDeleteKey, onRename: onRenameKey },
    onBack: goBack,
  });

  return (
    <div ref={page} className="mp-files-root">
      {/* UI-29: the toolbar never folds a single action; cloud and new folder stay as visible buttons. */}
      {toolbarActionsHost && drivePort.createFolder && !facetList ? createPortal(
        <Button variant="secondary" className="mp-toolbar-action" title={newFolderHint.title} aria-keyshortcuts={newFolderHint["aria-keyshortcuts"]}
          onClick={(event) => createFolder(event.currentTarget)}>
          <Icon name="plus" size={16} />
          <span>{zhCN.files.newFolder}</span>
        </Button>,
        toolbarActionsHost,
      ) : null}
      <PageHeader
        pinned
        leading={goBack ? <BackUpButton label={atSearchOrigin ? zhCN.files.backToSearch : undefined} onBack={goBack} /> : undefined}
        title={title}
        metaState={state.loadStatus === "loading" ? "loading" : state.loadStatus === "error" ? "failed" : "ready"}
        tools={<>
          <ContentHeaderTools
            sortControl={canList ? <DriveSort compact={isCompactViewport} query={state.query} onChange={listing.changeQuery} /> : undefined}
            viewMode={state.viewMode}
            labels={{ gridViewLabel: zhCN.files.gridViewLabel, listViewLabel: zhCN.files.listViewLabel }}
            onChangeViewMode={nav.handleChangeViewMode}
          />
          {canList ? (
            <IconButton
              size="sm"
              className="mp-glass mp-lit mp-press"
              label={zhCN.files.refreshLabel}
              pending={state.loadStatus === "loading"}
              shortcut={PAGE_KEYS.refresh}
              onClick={refresh}
            >
              <Icon name="refresh" size={15} />
            </IconButton>
          ) : null}
        </>}
        rightSlot={<>
          <SelectAllButton ids={selectionScopeIds} selectedIds={state.selectedIds}
            label={zhCN.transfers.toggleAllSelectionLabel} onChange={selectIds} />
          <SelectionSummary count={state.selectedIds.length} text={zhCN.files.selectionCountText(state.selectedIds.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => updateFiles((prev) => ({ ...prev, selectedIds: [], selectionAnchorId: null }))} />
        </>}
        filters={canList ? <FilterChips ariaLabel={zhCN.files.filterAriaLabel}>
          {filters.map((filter) => <FilterChip key={filter} className="mp-press"
            selected={state.query.filterCategory === filter} onClick={() => listing.changeQuery({ filterCategory: filter })}>
            {zhCN.files.filter[filter]}
          </FilterChip>)}
        </FilterChips> : undefined}
      >
        {isRoot ? null : (
          <FilesBreadcrumbs segments={state.breadcrumbs} label={zhCN.files.breadcrumbNavLabel}
            foldedLabel={zhCN.files.collapsedAncestorsLabel} menuLabel={zhCN.files.collapsedMenuLabel}
            onNavigate={nav.handleNavigateCrumb} />
        )}
      </PageHeader>
      <div className="mp-page-canvas">
        <div className="mp-file-region">
        <FilesBody
          active={active}
          restoreScrollTop={filesScroll.restoreScrollTop}
          canList={canList} state={state} collectionItems={collectionItems} tailRef={tail}
          onRetryInitial={listing.handleRetryInitial} onRetryAppend={listing.handleRetryAppend}
          onNavigateCrumb={nav.handleNavigateCrumb} onSelectEntry={(id, modifiers) => {
            if (!modifiers.range || !localPins) { nav.handleSelectEntry(id, modifiers); return; }
            updateFiles((prev) => {
              const ordered = [...prev.items].sort((a, b) => Number(localPins.pinnedIds.has(b.id)) - Number(localPins.pinnedIds.has(a.id)));
              const selected = selectFilesEntry({ ...prev, items: ordered }, id, modifiers);
              return { ...selected, items: prev.items };
            });
          }}
          onClearSelection={() => updateFiles((prev) => ({ ...prev, selectedIds: [], selectionAnchorId: null }))}
          onOpenEntry={nav.handleOpenEntry} onLoadMore={listing.handleLoadMore}
          thumbnailUrls={thumbnailUrls} collectionMemberships={collectionMemberships} onVisibleEntriesChange={onVisibleFileEntriesChange}
          onItemDragStart={onAddToCollections ? (event, entryId) => { event.dataTransfer.setData("application/x-mypikpak-collection", JSON.stringify({ kind: "entries", entryIds: state.selectedIds.includes(entryId) ? state.selectedIds : [entryId] })); event.dataTransfer.effectAllowed = "copy"; } : undefined}
          onThumbnailError={onThumbnailError}
          onThumbnailLoad={onThumbnailLoad}
          restoringIds={listing.restoringIds}
          suppressArrivalFade={listing.suppressArrivalFade}
          onSelectAllKey={onSelectAllKey}
          onDeleteKey={onDeleteKey}
          onRenameKey={onRenameKey}
          onContext={(entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => {
            if (!hasWritePort && (state.selectedIds.length > 1 || (!drivePort.getEntry && !onDownload && !onSetWallpaper && entry.kind !== "folder" && !canOpenMediaEntry(entry, onOpenMedia)))) return;
            if (hasWritePort && !state.selectedIds.includes(entry.id)) {
              updateFiles((prev) => selectFilesEntry(prev, entry.id, { additive: false, range: false }));
            }
            nav.setContext({ entry, sessionId, anchor, x, y, epoch: state.collectionEpoch });
          }}
        />
        </div>
      </div>
      <div className="mp-sr-only" aria-live="polite">
        {state.loadStatus === "ready" || state.loadStatus === "empty" ? zhCN.files.loadedCount(state.items.length) : ""}
      </div>
      <div className="mp-sr-only" aria-live="polite">
        {announcement ? <span key={announcement.key}>{announcement.text}</span> : null}
      </div>
      {dragOver && dropHost
        ? createPortal(<DropOverlay folderName={title} />, dropHost)
        : null}
      {/* M-03 selection bar: details (M2) + M4 write actions per capability */}
      <SelectionBar {...selectionBarProps} actionGroups={selectionActionGroups} />
      {openContext ? (
        <DriveMenu className="mp-context-menu" label={zhCN.files.contextEntryLabel} anchor={openContext.anchor} dismissOnAnchorClick
          point={{ x: openContext.x, y: openContext.y }}
          onClose={(restore) => { if (restore) openContext.anchor.focus({ preventScroll: true }); nav.setContext(null); }}>
          {contextOpenAction ? (
            <MenuItem onClick={() => {
              const { entry, anchor } = openContext; nav.setContext(null);
              if (entry.kind === "folder") nav.focusAfterNavigation.current = true; else anchor.focus({ preventScroll: true });
              nav.handleOpenEntry(entry);
            }}><Icon name="folder-open" size={16} />{zhCN.files.open}</MenuItem>
          ) : null}
          {drivePort.getEntry && contextSelectedIds.length === 1 ? (
            <MenuItem onClick={() => {
              openContext.anchor.focus({ preventScroll: true });
              nav.setContext(null); nav.requestDetails(openContext.entry.id, openContext.anchor);
            }}><Icon name="info" size={16} />{zhCN.files.details}</MenuItem>
          ) : null}
          {contextFirstGroupCount > 0 && contextMiddleCount > 0 ? <DriveMenuSeparator /> : null}
          {drivePort.setStarred ? (
            <MenuItem onClick={() => { nav.setContext(null); batchOps.runStarForEntries(contextSelectedEntries); }}>
              <Icon name="star" size={16} />{contextAllSelectedStarred ? zhCN.files.unstar : zhCN.files.star}
            </MenuItem>
          ) : null}
          {localPins ? <MenuItem onClick={() => {
            nav.setContext(null);
            const ids = contextSelectedEntries.map((entry) => entry.id);
            if (contextAllSelectedPinned) void localPins.unpinEntries(ids);
            else void localPins.pinEntries(contextSelectedEntries.filter((entry) => !localPins.pinnedIds.has(entry.id)), state.parentId);
          }}><Icon name="pin" size={16} />{contextAllSelectedPinned ? zhCN.files.unpin : zhCN.files.pin}</MenuItem> : null}
          {onAddToCollections ? <CollectionRecentSubmenu labels={zhCN.shell.components.recentSubmenu} recent={recentCollections} onChoose={(id) => { onQuickAddToCollection?.(state.selectedIds.includes(openContext.entry.id) ? state.selectedIds : [openContext.entry.id], id); nav.setContext(null); }} onChoosePicker={() => { onAddToCollections(state.selectedIds.includes(openContext.entry.id) ? state.selectedIds : [openContext.entry.id]); nav.setContext(null); }} /> : null}
          {onImportToLibrary && contextSelectedEntries.length > 0 && contextSelectedEntries.every((entry) => entry.kind === "folder") ? (
            <MenuItem onClick={() => {
              const folderIds = contextSelectedEntries.map((entry) => entry.id);
              nav.setContext(null);
              onImportToLibrary(folderIds);
            }}><Icon name="plus" size={16} />{zhCN.library.importToLibrary}</MenuItem>
          ) : null}
          {contextFileActionCount > 0 && contextFirstGroupCount + contextMiddleCount > 0 ? <DriveMenuSeparator /> : null}
          {drivePort.renameEntry && contextSelectedIds.length === 1 ? (
            <MenuItem onClick={() => {
              nav.setContext(null); nameDlg.openNameDialog("rename", contextSelectedEntries[0], openContext.anchor);
            }}><Icon name="pencil" size={16} />{zhCN.files.rename}</MenuItem>
          ) : null}
          {openBatchRename && contextSelectedIds.length >= 2 ? (
            <MenuItem onClick={() => { nav.setContext(null); openBatchRename(); }}>
              <Icon name="pencil" size={16} />{zhCN.files.batchRename}
            </MenuItem>
          ) : null}
          {drivePort.listFolders && drivePort.moveEntries ? (
            <MenuItem onClick={() => { nav.setContext(null); batchOps.openPickerForEntries("move", contextSelectedEntries, openContext.anchor); }}>
              <Icon name="move" size={16} />{zhCN.files.moveTo}
            </MenuItem>
          ) : null}
          {drivePort.listFolders && drivePort.copyEntries ? (
            <MenuItem onClick={() => { nav.setContext(null); batchOps.openPickerForEntries("copy", contextSelectedEntries, openContext.anchor); }}>
              <Icon name="copy" size={16} />{zhCN.files.copyTo}
            </MenuItem>
          ) : null}
          {onDownload ? (
            <MenuItem onClick={() => {
              openContext.anchor.focus({ preventScroll: true }); nav.setContext(null);
              onDownloadSelection(contextSelectedEntries);
            }}><Icon name="download" size={16} />{zhCN.files.download}</MenuItem>
          ) : null}
          {wallpaperMenuAction ? <SelectionActionMenuItems groups={[[wallpaperMenuAction]]}
            onSelect={(action) => { nav.setContext(null); action.onSelect(); }} /> : null}
          {tarMenuAction ? <SelectionActionMenuItems groups={[[tarMenuAction]]}
            onSelect={(action) => { openContext.anchor.focus({ preventScroll: true }); nav.setContext(null); action.onSelect(); }} /> : null}
          {onShare ? <MenuItem onClick={() => {
            nav.setContext(null);
            const target = state.items.find((entry) => entry.id === openContext.entry.id);
            if (target) onShare(selectedEntries.some((entry) => entry.id === target.id) ? selectedEntries : [target], openContext.anchor);
          }}><Icon name="share" size={16} />{zhCN.files.share}</MenuItem> : null}
          {selectionActionById.get("duplicates") ? <SelectionActionMenuItems groups={[[selectionActionById.get("duplicates")!]]}
            onSelect={(action) => { nav.setContext(null); action.onSelect(); }} /> : null}
          {openContext.entry.kind === "folder" && onFindDuplicates ? <MenuItem onClick={() => {
            const id = openContext.entry.id; nav.setContext(null); onFindDuplicates({ kind: "folder", id, recursive: true });
          }}><Icon name="search" size={16} />{zhCN.files.findDuplicatesInFolder}</MenuItem> : null}
          {moveToTrash && contextFirstGroupCount + contextMiddleCount + contextFileActionCount > 0 ? <DriveMenuSeparator /> : null}
          {moveToTrash ? (
            <MenuItem className="mp-menu-danger" onClick={() => { nav.setContext(null); batchOps.openTrashConfirmForEntries(contextSelectedEntries, openContext.anchor); }}>
              <Icon name="trash" size={16} />{zhCN.files.moveToTrash}
            </MenuItem>
          ) : null}
        </DriveMenu>
      ) : null}
      {pageMenu}
      {detail ? (
        <DriveDetails
          result={detail.result}
          initialEntry={detail.initialEntry}
          thumbnailUrl={detail.initialEntry?.kind === "file" ? thumbnailUrls.get(detail.entryId) ?? null : null}
          previewUrl={
            detail.initialEntry?.kind === "folder" && detail.initialEntry.previewChildren?.[0]
              ? thumbnailUrls.get(detail.initialEntry.previewChildren[0].id) ?? null
              : null
          }
          thumbnailCached={Boolean(detail.initialEntry && (detail.initialEntry.kind === "file"
            ? thumbnailUrlCache.hasUrl(sessionId, detail.entryId, detail.initialEntry.modifiedAt)
            : detail.initialEntry.previewChildren?.[0] && thumbnailUrlCache.hasUrl(
              sessionId,
              detail.initialEntry.previewChildren[0].id,
              detail.initialEntry.previewChildren[0].modifiedAt,
            )))}
          onNotify={showToast}
          close={() => nav.closeDetails(true)}
          retry={() => nav.requestDetails(detail.entryId, detail.anchor)}
          navigate={(path) => {
            nav.closeDetails(false); nav.focusAfterNavigation.current = true;
            updateFiles((prev) => beginDirectoryNavigation(prev, { parentId: path.at(-1)!.id, breadcrumbs: path }));
          }} />
      ) : null}
      {/* M4 dialogs */}
      <NameDialog
        open={nameDlg.nameDialog !== null} mode={nameDlg.nameDialog?.mode ?? "create"}
        initialValue={nameDlg.nameDialog?.initialValue ?? ""}
        draftValue={nameDlg.nameDialog?.draftValue}
        errorText={nameDlg.nameError}
        suggestion={nameDlg.nameSuggestion} blocked={nameDlg.nameBlocked} onDraftChange={nameDlg.reportNameDraft}
        originElement={nameDlg.nameDialog?.origin ?? null}
        onClose={() => nameDlg.setNameDialog(null)} onSubmit={nameDlg.submitName}
      />
      <TarPackDialog open={tar.tarDialog !== null} originElement={tar.tarDialog?.origin ?? null}
        nameEditable={!tarNameManagedByServer} initialName={tar.tarDialog?.initialName} error={tar.tarError} onEdit={tar.clearTarError}
        onClose={() => tar.setTarDialog(null)} onSubmit={tar.submitTar} />
      <BatchDialogs
        sessionId={sessionId} drivePort={drivePort} picker={batchOps.picker} confirm={batchOps.confirm} batch={batchOps.batch}
        canUndoTrash={canUndoTrash} hasUndoTrash={Boolean(onUndoTrash)} canReconcile={batchOps.canReconcile}
        onSessionChanged={onSessionChanged} onClosePicker={() => batchOps.setPicker(null)} onConfirmPicker={batchOps.confirmPicker}
        onCloseConfirm={() => batchOps.setConfirm(null)} onSubmitConfirm={batchOps.submitConfirm}
        onUndoTrash={batchOps.handleUndoBatchTrash} onRetryFailedBatch={batchOps.retryFailedBatch}
        reconciling={batchOps.reconciling} onCloseBatchStart={batchOps.cancelReconcile}
        onReconcileBatch={batchOps.reconcileBatch}
        onCloseBatch={batchOps.closeBatch}
        spaceRefusal={batchOps.spaceRefusal}
        onCloseSpaceRefusal={batchOps.clearSpaceRefusal}
      />
      {batchOps.finishedTar ? (
        <TarFinishedToast key={batchOps.finishedTar.key} batch={batchOps.finishedTar} onView={nav.navigateToFolder} onClose={() => batchOps.setFinishedTar(null)} />
      ) : null}
    </div>
  );
}
