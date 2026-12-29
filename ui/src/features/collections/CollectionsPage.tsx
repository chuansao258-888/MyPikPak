import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ActionButton, Button, EmptyState, ErrorState, FileList, InlineNotice, LoadingState, OverlayScrim, SelectAllButton, SelectionActionBar, SelectionSummary, StickyPageHeader, useOptionalFeedback } from "../../components";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT, dispatchCollectionMembershipChanged } from "../../components/collectionMembershipEvents";
import type { CollectionsPort } from "../../domain/collections";
import type { DriveEntry } from "../../domain/drive";
import type { PlaybackOrder } from "../../domain/playback";
import { newRequestId } from "../../domain/id";
import type { BatchRenameOpenRequest } from "../../domain/batchRename";
import { fileListLabels, zhCN } from "../../locales/zh-CN";
import { collectionsCopy } from "../../locales/zh-CN/collections";
import { useCollections } from "./hooks/useCollections";
import { useThumbnails } from "../../components/useThumbnails";
import { CollectionTree } from "./components/CollectionTree";
import { CollectionDialogs } from "./components/CollectionDialogs";
import { CollectionOverview } from "./components/CollectionOverview";
import { ChildCollectionStrip } from "./components/ChildCollectionStrip";
import { CollectionPageHeader } from "./components/CollectionPageHeader";
import { useTreeDrag } from "./hooks/useTreeDrag";
import { useCollectionPreferences } from "./hooks/useCollectionPreferences";
import { useCollectionSidebar } from "./hooks/useCollectionSidebar";
import { useChildCollectionPreviews } from "./hooks/useChildCollectionPreviews";
import { addedAtLabel, toCollectionEntry } from "./collectionItems";
import { collectionPreferenceKey } from "./collectionPreferences";
import "./collections.css";
import type { CollectionWorksPort } from "../../domain/collectionWorks";
import { useWorkSummaries } from "./hooks/useWorkSummaries";
import { useWorkDetail } from "./hooks/useWorkDetail";
import { useWorkCover } from "../../components/works/useWorkCover";
import { PosterWall } from "../../components/works/PosterWall";
import { WorkPage } from "../../components/works/WorkPage";
import { FolderBrowse } from "../../components/works/FolderBrowse";
import { collectionPath } from "./collectionPath";
import { NO_SHELVES, useCinemaOverview } from "./hooks/useCinemaOverview";
import { useCollectionPageMenu } from "./hooks/useCollectionPageMenu";
import { useRecursiveFolderCovers } from "./hooks/useRecursiveFolderCovers";
import { useCollectionTrail, type TrailDetail } from "./hooks/useCollectionTrail";
import { useCollectionSelection } from "./hooks/useCollectionSelection";
import { useCollectionHighlight } from "./hooks/useCollectionHighlight";
import { useCollectionDeletion } from "./hooks/useCollectionDeletion";
import { useCollectionMotion } from "./hooks/useCollectionMotion";
import { useResolvedEntries } from "./hooks/useResolvedEntries";
import { buildCollectionActions } from "./domain/collectionActions";

interface CollectionDrivePort {
  listDirectory?: import("../files").DrivePort["listDirectory"];
  getEntry?: (input: { entryId: string; expectedSessionId: string; localOnly?: boolean }) => Promise<TrailDetail>;
  subscribeChanges?: (input: { expectedSessionId: string }, callback: (event: { parents: (string | null)[] }) => void) => () => void;
  folderPreviews?: (input: { expectedSessionId: string; folderIds: string[] }) => Promise<Record<string, import("../../domain/drive").DrivePreviewChild[]>>;
  requestThumbnailHandles?: (input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[]; size?: "large" }) => Promise<{ entryId: string; url: string }[]>;
  cancelThumbnails?: (input: { expectedSessionId: string; entryIds: string[] }) => Promise<void>;
}

interface CollectionTrashPort {
  moveToTrash?: (input: { expectedSessionId: string; entryIds: string[]; requestId: string }) => Promise<{ outcome: string; entryId?: string }[]>;
  list?: (...args: never[]) => unknown;
}

interface Props {
  port: CollectionsPort; sessionId: string; drivePort: CollectionDrivePort; trashPort?: CollectionTrashPort; hostedInLibrary?: boolean;
  accountLabel?: string;
  onOpenMedia?: (entry: DriveEntry, autoResume?: boolean, order?: PlaybackOrder) => void;
  onOpenEntry?: (entry: DriveEntry) => void;
  onRevealEntry?: (entry: DriveEntry) => void;
  onDownload?: (entries: DriveEntry[]) => void;
  onShare?: (entries: DriveEntry[], origin: HTMLElement | null) => void;
  onPublishFeedback: (message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }, onDone?: () => void) => void;
  onNavigateFiles?: () => void;
  /** BRN-01/BRN-08: App-owned batch rename entry; the collection refreshes once after the batch. */
  onBatchRename?: (request: BatchRenameOpenRequest) => void;
  /** R2: hosted 片单 path root — returns to the 影库 works wall. */
  onLibraryRoot?: () => void;
  active?: boolean;
  worksPort?: CollectionWorksPort;
  searchDrive?: (input: import("../../components/import").ImportSearchInput) => Promise<import("../../components/import").ImportSearchOutput>;
  folderListing?: {
    entries: DriveEntry[]; pageRef: React.RefObject<HTMLDivElement | null>; tailRef: React.RefObject<HTMLDivElement | null>;
    onNavigate: (folderId: string | null, breadcrumbs: { id: string | null; name: string }[]) => void;
    loadStatus: string; paginationStatus: string;
    /** BRW-B18-R6: rows a trash restore just re-inserted; the folder view tints them. */
    restoringIds?: ReadonlySet<string>;
  };
}

export function CollectionsPage({ port, sessionId, drivePort, trashPort, hostedInLibrary = false, accountLabel, onOpenMedia, onOpenEntry, onRevealEntry, onDownload, onShare, onPublishFeedback, onNavigateFiles = () => {}, onBatchRename, onLibraryRoot, worksPort, searchDrive, folderListing, active = true }: Props) {
  const t = collectionsCopy(hostedInLibrary);
  const collections = useCollections(port, sessionId, accountLabel);
  const childNodes = useMemo(
    () => collections.tree.filter((node) => node.parentId === collections.activeId),
    [collections.tree, collections.activeId],
  );
  const childPreviews = useChildCollectionPreviews(port, drivePort, sessionId, childNodes);
  const [stageScrolled, setStageScrolled] = useState(false);
  const contentRef = useRef<HTMLDivElement>(null);
  const onOverview = useCallback(() => collections.setActiveId(null), [collections.setActiveId]);
  const restoreCollection = useCallback((id: string | null) => {
    collections.setActiveId(collections.tree.some((node) => node.collectionId === id) ? id : null);
  }, [collections.tree, collections.setActiveId]);
  const readTrailEntry = drivePort.getEntry
    ? (entryId: string) => drivePort.getEntry!({ entryId, expectedSessionId: sessionId, localOnly: true })
    : undefined;
  const scopeKey = JSON.stringify([sessionId, collections.activeId]);
  const route = useCollectionTrail(scopeKey, collections.activeId, readTrailEntry, restoreCollection);
  const trail = route.items.filter((item) => !item.work).map((item) => item.entry);
  const tail = route.items.at(-1);
  const workFolder = tail?.work ? tail.entry : null;
  const routeFolder = trail.at(-1) ?? null;
  const routeNotice = route.notice;
  const routeKey = JSON.stringify([collections.activeId, ...route.items.map((item) => item.entry.id)]);
  const roots = useMemo(() => collections.tree.filter((node) => node.parentId === null), [collections.tree]);
  const overview = useCinemaOverview(port, worksPort, sessionId, roots, !collections.activeId, drivePort.listDirectory);
  const shelves = overview ?? NO_SHELVES;
  const folderRows = folderListing?.entries ?? [];
  const workDetail = useWorkDetail(worksPort, sessionId, workFolder?.id ?? null, drivePort.subscribeChanges);
  const preferenceKey = collectionPreferenceKey(accountLabel, sessionId, collections.activeId);
  const sidebar = useCollectionSidebar(accountLabel ?? sessionId);
  useEffect(() => { if (!active) sidebar.close(); }, [active, sidebar.close]);
  const { preferences, updatePreferences } = useCollectionPreferences(preferenceKey);
  const view = preferences.view;
  const navDepth = (collections.activeId ? collectionPath(collections.tree, collections.activeId).length : 0)
    + trail.length
    + (workFolder ? 1 : 0);
  useCollectionMotion({ contentRef, routeKey, navDepth, view, activeId: collections.activeId, workFolder, routeFolder });
  const [filter, setFilter] = useState("");
  const [includeDescendants, setIncludeDescendants] = useState(false);
  const treeDrag = useTreeDrag();
  const [importOpen, setImportOpen] = useState(false);
  const activeCollection = collections.tree.find((node) => node.collectionId === collections.activeId);
  const [picker, setPicker] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState(false);
  const confirmIdRef = useRef(0);
  const submittedConfirmIdRef = useRef<number | null>(null);
  const openTrashConfirm = useCallback(() => {
    confirmIdRef.current += 1;
    setConfirm(true);
  }, []);
  const feedback = useOptionalFeedback();
  const [error, setError] = useState("");
  const [cleaningMissing, setCleaningMissing] = useState(false);
  const [pendingTrashIds, setPendingTrashIds] = useState<ReadonlySet<string>>(() => new Set());
  const pendingTrashBatchesRef = useRef(new Map<number, string[]>());
  const trashBatchSeqRef = useRef(0);
  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => { mountedRef.current = false; };
  }, []);
  const activeRef = useRef(active);
  activeRef.current = active;
  const activeIdRef = useRef(collections.activeId);
  activeIdRef.current = collections.activeId;
  const selection = useCollectionSelection({ setActiveId: collections.setActiveId });
  const {
    selected, setSelected, selectionAnchorId, setSelectionAnchorId,
    selectedCollections, setSelectedCollections,
    collectionContext, setCollectionContext, context, setContext,
    selectedSet, clearCollectionSelection, openCollectionCard, selectCollectionCard, openCollectionContext,
  } = selection;
  const [createRootRequest, setCreateRootRequest] = useState(0);
  const { highlightedEntryIds, flashEntries, countPulseId, pulseCount } = useCollectionHighlight();
  const { deletePrompt, setDeletePrompt, deleteCollection, confirmCollectionDelete } = useCollectionDeletion({
    hostedInLibrary,
    port,
    sessionId,
    accountLabel,
    tree: collections.tree,
    activeId: collections.activeId,
    setActiveId: collections.setActiveId,
    refreshTree: collections.refreshTree,
    setSelected,
    setError,
    onPublishFeedback,
  });
  useEffect(() => {
    setFilter("");
    const key = `mypikpak.collections.include-descendants:${encodeURIComponent(accountLabel ?? sessionId)}:${collections.activeId ?? ""}`;
    try { setIncludeDescendants(localStorage.getItem(key) === "true"); } catch { setIncludeDescendants(false); }
  }, [accountLabel, sessionId, collections.activeId]);
  useEffect(() => { if (collections.activeId) void collections.refreshItems(includeDescendants); }, [includeDescendants, collections.activeId, collections.refreshItems]);
  const membershipRefreshFrame = useRef<number | null>(null);
  useEffect(() => {
    const refresh = (event: Event) => {
      if ((event as CustomEvent<{ source?: string }>).detail?.source === "collections-page") return;
      if (membershipRefreshFrame.current !== null) return;
      membershipRefreshFrame.current = window.requestAnimationFrame(() => {
        membershipRefreshFrame.current = null;
        void Promise.all([collections.refreshTree(), collections.refreshItems(includeDescendants)]);
      });
    };
    window.addEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
    return () => {
      window.removeEventListener(COLLECTION_MEMBERSHIP_CHANGED_EVENT, refresh);
      if (membershipRefreshFrame.current !== null) window.cancelAnimationFrame(membershipRefreshFrame.current);
    };
  }, [collections.refreshItems, collections.refreshTree, includeDescendants]);
  useEffect(() => {
    setSelected([]);
    setSelectionAnchorId(null);
    setSelectedCollections([]);
    setCollectionContext(null);
    setContext(null);
    setPicker(null);
    setConfirm(false);
    setError("");
  }, [collections.activeId, sessionId, accountLabel]);
  useEffect(() => {
    setSelected([]);
    setSelectionAnchorId(null);
    setContext(null);
    const focusAtRoute = document.activeElement;
    const frame = requestAnimationFrame(() => {
      const content = contentRef.current;
      if (!content) return;
      content.scrollTop = 0;
      setStageScrolled(false);
      // Focus moved before this frame (e.g. a menu opened by keyboard): leave it there.
      const now = document.activeElement;
      if (now !== focusAtRoute && now && now !== document.body) return;
      // LC-82: the title stands in the fixed header, so the scroller takes the focus: the page keys move the content.
      (content.querySelector<HTMLElement>("h1") ?? content).focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [routeKey]);
  useLayoutEffect(() => {
    const content = contentRef.current;
    if (!content) return;
    content.scrollTop = 0;
    setStageScrolled(false);
  }, [filter, includeDescendants, preferences.sortField, preferences.sortDirection]);
  // THC-B11: collections share the session thumbnail cache with Files/search.
  // THC-S16 (PR-2): upgrade only where FileList/FileRow wire img onLoad (the
  // collection list view); the PosterWall grid renders through useWorkCover,
  // which is out of scope.
  const { thumbnailUrls, onVisibleEntriesChange, onThumbnailError, onThumbnailLoad } = useThumbnails({ sessionId, drivePort, upgrade: true });
  const workCover = useWorkCover(sessionId, workFolder ? workDetail.detail?.cover ?? null : null, { drivePort, worksPort });
  const workGlowUrl = workFolder && workDetail.detail?.cover ? (workCover.url ?? thumbnailUrls.get(workDetail.detail.cover.entryId)) : undefined;
  useEffect(() => {
    if (!collections.activeId) onVisibleEntriesChange([...shelves.values()].flatMap((shelf) => shelf.posters));
  }, [collections.activeId, shelves, onVisibleEntriesChange]);
  const { setRetry, setBatchNames, addedAt, entries, visibleEntries, missing, unknown } = useResolvedEntries({
    items: collections.items,
    activeId: collections.activeId,
    sessionId,
    accountLabel,
    drivePort,
    filter,
    sortField: preferences.sortField,
    sortDirection: preferences.sortDirection,
  });
  const posterEntries = useMemo(
    () => (routeFolder ? folderRows : visibleEntries).filter((entry) => !pendingTrashIds.has(entry.id)),
    [routeFolder, folderRows, visibleEntries, pendingTrashIds],
  );
  const workSummaries = useWorkSummaries(worksPort, sessionId, posterEntries);
  const recursiveCovers = useRecursiveFolderCovers(
    drivePort.listDirectory,
    sessionId,
    posterEntries,
    workSummaries.summaries,
    (cover) => onVisibleEntriesChange([toCollectionEntry(cover)]),
  );
  const effectiveSummaries = useMemo(() => {
    if (recursiveCovers.size === 0) return workSummaries.summaries;
    const merged = { ...workSummaries.summaries };
    for (const [folderId, cover] of recursiveCovers) {
      const existing = merged[folderId];
      if (existing && !existing.cover) {
        merged[folderId] = {
          ...existing,
          cover: {
            entryId: cover.id,
            modifiedAt: cover.modifiedAt,
            source: cover.category === "video" ? "videoFrame" : "auto",
          },
        };
      }
    }
    return merged;
  }, [workSummaries.summaries, recursiveCovers]);
  const regionName = trail.at(-1)?.name ?? collections.tree.find((node) => node.collectionId === collections.activeId)?.name ?? zhCN.common.collectionsHeader.title(hostedInLibrary);
  const collectionLabels = useMemo(() => new Map(collections.tree.map((node) => [node.collectionId, collectionPath(collections.tree, node.collectionId).map((part) => part.name).join(" / ")])), [collections.tree]);
  const chosen = useMemo(
    () => (routeFolder ? folderRows : visibleEntries).filter((entry) => selectedSet.has(entry.id)),
    [routeFolder, folderRows, visibleEntries, selectedSet],
  );
  useEffect(() => {
    const target = workFolder ?? routeFolder;
    if (!folderListing?.onNavigate) return;
    if (!target) { folderListing.onNavigate(null, []); return; }
    const children = collectionPath(collections.tree, collections.activeId).map((node) => ({ id: node.collectionId, name: node.name }));
    folderListing.onNavigate(target.id, [...children, ...trail.map((folder) => ({ id: folder.id, name: folder.name })), ...(workFolder ? [{ id: workFolder.id, name: workFolder.name }] : [])]);
  }, [routeKey, folderListing?.onNavigate, workFolder?.id, routeFolder?.id]);
  useEffect(() => {
    if (workFolder && folderListing?.loadStatus === "ready" && folderListing.paginationStatus === "exhausted") workDetail.refresh();
  }, [workFolder?.id, folderListing?.loadStatus, folderListing?.paginationStatus, workDetail.refresh]);
  useEffect(() => {
    if (!drivePort.subscribeChanges) return;
    return drivePort.subscribeChanges({ expectedSessionId: sessionId }, (event) => {
      void route.refresh(event.parents);
      workSummaries.refreshAffected(event.parents.filter((id): id is string => Boolean(id)));
    });
  }, [drivePort, sessionId, route.refresh, workSummaries.refreshAffected]);
  const navigateBack = () => {
    if (workFolder) { route.truncate(trail.length); return; }
    if (trail.length) { route.truncate(trail.length - 1); return; }
    onOverview();
  };
  const openRoutedEntry = (entry: DriveEntry) => {
    // LUB-CR-2/CONS-R14: opening leaves no selection behind, or the floating
    // bar would float above the opened work page.
    setSelected([]);
    setSelectionAnchorId(null);
    setContext(null);
    if (entry.kind === "folder") {
      const known = workSummaries.summaries[entry.id];
      void route.open(entry, async () => {
        if (known) return known.isWork;
        const rows = await worksPort?.workSummaries({ expectedSessionId: sessionId, folderIds: [entry.id] }).catch(() => []);
        return Boolean(rows?.[0]?.isWork);
      });
      return;
    }
    if (entry.category === "video") { onOpenMedia?.(entry); return; }
    if (onOpenEntry) onOpenEntry(entry); else onOpenMedia?.(entry);
  };
  const quickPlay = async (entry: DriveEntry) => {
    setSelected([]);
    setSelectionAnchorId(null);
    setContext(null);
    if (entry.category === "video") { onOpenMedia?.(entry); return; }
    try {
      if (!worksPort) { openRoutedEntry(entry); return; }
      const summary = workSummaries.summaries[entry.id] ?? (await worksPort.workSummaries({ expectedSessionId: sessionId, folderIds: [entry.id] }))[0];
      if (!summary?.isWork) { openRoutedEntry(entry); return; }
      const detail = await worksPort.workDetail({ expectedSessionId: sessionId, folderId: entry.id });
      const first = detail.videos.find((video) => video.entry.id === (summary.resume?.entryId ?? summary.firstVideoId))?.entry ?? detail.videos[0]?.entry;
      if (first) onOpenMedia?.(first, summary.resume?.entryId === first.id, "parts"); else void route.open(entry, async () => true);
    } catch { openRoutedEntry(entry); }
  };
  const remove = async () => {
    if (!collections.activeId || !selected.length) return;
    try {
      const undo = await collections.removeItems(collections.activeId, selected);
      setSelected([]);
      onPublishFeedback(t.removedFromCollection, "check", { label: t.undo, onClick: () => { void undo().catch(() => setError(t.undoFailedShort)); } });
    } catch { setError(t.removeFailed); }
  };
  const syncPendingTrashIds = useCallback(() => {
    const next = new Set<string>();
    for (const ids of pendingTrashBatchesRef.current.values()) {
      for (const id of ids) next.add(id);
    }
    setPendingTrashIds(next);
  }, []);
  const reportTrashFailure = useCallback((originCollectionId: string | null, batchId: number, count: number, message: string) => {
    if (mountedRef.current && activeRef.current && activeIdRef.current === originCollectionId) {
      setError(message);
      return;
    }
    feedback?.publish({
      kind: "error",
      tone: "error",
      region: "app",
      replaceKey: `collection-trash:${batchId}`,
      message: t.trashFailedCount(count, message),
    });
  }, [feedback, t]);
  const trash = async () => {
    const currentConfirmId = confirmIdRef.current;
    if (!trashPort?.moveToTrash || selected.length === 0 || submittedConfirmIdRef.current === currentConfirmId) return;
    submittedConfirmIdRef.current = currentConfirmId;
    const entryIds = [...selected];
    const originCollectionId = collections.activeId;
    const batchId = ++trashBatchSeqRef.current;
    // LC-128 R5: close the dialog, clear selection and hide chosen entries in the same frame.
    setConfirm(false);
    setSelected([]);
    setSelectionAnchorId(null);
    pendingTrashBatchesRef.current.set(batchId, entryIds);
    syncPendingTrashIds();
    let movedOk = false;
    try {
      const result = await trashPort.moveToTrash({
        expectedSessionId: sessionId,
        entryIds,
        requestId: newRequestId(),
      });
      const failedIds = new Set(
        result.flatMap((item, index) => (item.outcome !== "succeeded" ? [item.entryId ?? entryIds[index]] : []))
          .filter((id): id is string => Boolean(id)),
      );
      movedOk = failedIds.size < entryIds.length;
      const remaining = entryIds.filter((id) => !failedIds.has(id));
      if (failedIds.size > 0) {
        if (remaining.length > 0) {
          pendingTrashBatchesRef.current.set(batchId, remaining);
        } else {
          pendingTrashBatchesRef.current.delete(batchId);
        }
        if (mountedRef.current) syncPendingTrashIds();
        reportTrashFailure(originCollectionId, batchId, failedIds.size, t.trashPartialFailed);
      }
    } catch {
      pendingTrashBatchesRef.current.delete(batchId);
      if (mountedRef.current) syncPendingTrashIds();
      reportTrashFailure(originCollectionId, batchId, entryIds.length, t.trashFailed);
    }
    if (movedOk) {
      // Refresh failure after a successful move must not be reported as a failed move.
      try {
        await Promise.all([collections.refreshItems(), collections.refreshTree()]);
      } catch {
        // Leave refresh errors to their own loaders.
      } finally {
        pendingTrashBatchesRef.current.delete(batchId);
        if (mountedRef.current) syncPendingTrashIds();
      }
    }
  };
  const cleanupMissing = () => {
    if (!collections.activeId || cleaningMissing) return;
    setCleaningMissing(true);
    void collections.removeItems(collections.activeId, missing.map((item) => item.entryId))
      .catch(() => setError(t.cleanupFailed))
      .finally(() => setCleaningMissing(false));
  };
  const openBatchRename = onBatchRename && drivePort.getEntry && chosen.length >= 2
    ? () => onBatchRename({
        entries: chosen.map((entry) => ({ id: entry.id, name: entry.name, kind: entry.kind })),
        onRenamed: (entryId, newName) => {
          setBatchNames((prev) => ({ ...prev, [entryId]: newName }));
          flashEntries([entryId]);
        },
        onFinished: () => { void collections.refreshItems().finally(() => setBatchNames({})); },
      })
    : undefined;
  const actionGroups = buildCollectionActions({
    hostedInLibrary,
    routeFolder: Boolean(routeFolder),
    chosen,
    onRemove: () => { void remove(); },
    onAddToCollection: () => setPicker(selected),
    onDownload,
    onShare,
    canTrash: Boolean(trashPort?.moveToTrash),
    onTrash: openTrashConfirm,
    batchRename: openBatchRename,
  });
  const startResize = (event: React.PointerEvent<HTMLDivElement>) => {
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    let previousX = event.clientX;
    const move = (moveEvent: PointerEvent) => {
      sidebar.resize(moveEvent.clientX - previousX);
      previousX = moveEvent.clientX;
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end, { once: true });
  };
  // U5/U11: what is on screen is from an earlier answer; the content area shows a first read that failed.
  const oldTree = collections.treeLoaded && Boolean(collections.treeError);
  const oldItems = collections.itemsLoaded && Boolean(collections.error);
  const shownEntries = useMemo(
    () => (pendingTrashIds.size === 0 ? visibleEntries : visibleEntries.filter((entry) => !pendingTrashIds.has(entry.id))),
    [visibleEntries, pendingTrashIds],
  );
  const shownFolderRows = useMemo(
    () => (pendingTrashIds.size === 0 ? folderRows : folderRows.filter((entry) => !pendingTrashIds.has(entry.id))),
    [folderRows, pendingTrashIds],
  );
  const hiddenInActiveCount = useMemo(
    () => (collections.activeId && pendingTrashIds.size > 0
      ? collections.items.reduce((total, item) => total + (pendingTrashIds.has(item.entryId) ? 1 : 0), 0)
      : 0),
    [collections.activeId, collections.items, pendingTrashIds],
  );
  const displayTree = useMemo(() => {
    if (!collections.activeId || hiddenInActiveCount === 0) return collections.tree;
    return collections.tree.map((node) => (node.collectionId === collections.activeId
      ? {
          ...node,
          itemCount: Math.max(0, node.itemCount - hiddenInActiveCount),
          directItemCount: Math.max(0, node.directItemCount - hiddenInActiveCount),
        }
      : node));
  }, [collections.tree, collections.activeId, hiddenInActiveCount]);
  const headerWorkCount = collections.activeId
    // Item count is exact and local; counting works would need summaries for every (off-screen) folder.
    ? shownEntries.length
    : worksPort && roots.length > 0 && !overview ? null
      : [...shelves.values()].reduce((total, shelf) => total + shelf.count, 0);
  // LC-49/V7: a number only after what the header names has been read: the folder, the open list or the lists.
  const countsKnown = routeFolder ? folderListing?.loadStatus === "ready" || folderListing?.loadStatus === "empty"
    : collections.activeId ? collections.itemsLoaded : collections.treeLoaded;
  const selectableEntries = routeFolder ? shownFolderRows : shownEntries;
  // SEL-R3: select-all scope is the loaded, filtered rows in display order (O(n) over loaded ids).
  const selectableIds = useMemo(() => selectableEntries.map((entry) => entry.id), [selectableEntries]);
  // SEL-R3: filter or route changes must never leave hidden selections behind.
  useEffect(() => {
    const visible = new Set(selectableIds);
    setSelected((old) => {
      if (old.length === 0) return old;
      const next = old.filter((id) => visible.has(id));
      return next.length === old.length ? old : next;
    });
    setSelectionAnchorId((old) => (old !== null && !visible.has(old) ? null : old));
  }, [selectableIds]);
  const openSelection = useCallback((id: string, modifiers: { additive: boolean; range: boolean }) => {
    const target = selectableEntries.findIndex((entry) => entry.id === id);
    if (target < 0) return;
    setSelected((old) => {
      if (modifiers.range) {
        const anchor = selectionAnchorId === null
          ? -1
          : selectableEntries.findIndex((entry) => entry.id === selectionAnchorId);
        if (anchor >= 0) {
          const ids = selectableEntries
            .slice(Math.min(anchor, target), Math.max(anchor, target) + 1)
            .map((entry) => entry.id);
          return modifiers.additive ? [...new Set([...old, ...ids])] : ids;
        }
      }
      if (!modifiers.additive) return [id];
      return old.includes(id)
        ? old.filter((value) => value !== id)
        : [...old, id];
    });
    if (!modifiers.range) setSelectionAnchorId(id);
  }, [selectableEntries, selectionAnchorId]);
  const selectIds = useCallback((ids: string[]) => { setSelected(ids); setSelectionAnchorId(null); }, [setSelected, setSelectionAnchorId]);
  // CONS-R5/R1: Ctrl+A replaces with the exact 全选 button scope (never a union with hidden leftovers).
  const selectAllFromKeyboard = useCallback(() => selectIds(selectableIds), [selectIds, selectableIds]);
  const rootRef = useRef<HTMLDivElement>(null);
  const refresh = () => { void Promise.all([collections.refreshTree(), collections.activeId ? collections.refreshItems(includeDescendants) : Promise.resolve()]); };
  const onView = (next: typeof view) => updatePreferences((old) => ({ ...old, view: next }));
  const onNewCollection = () => { sidebar.open(); setCreateRootRequest((value) => value + 1); };
  const pageMenu = useCollectionPageMenu({
    page: rootRef, hostedInLibrary, view, onView, onNewCollection,
    surface: workFolder ? "work" : collections.activeId ? "collection" : "overview",
    onRefresh: workFolder ? workDetail.refresh : refresh,
    onImport: drivePort.listDirectory && !routeFolder ? () => setImportOpen(true) : undefined,
    selectableIds, selectedIds: selected, onSelectIds: selectIds,
    onDelete: routeFolder === null ? () => { void remove(); } : undefined,
    onBack: navigateBack,
  });
  // UI-37: the narrow drawer starts at the library page's left edge, below its
  // header (segments stay sharp and usable); the scrim covers the page behind that line.
  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return undefined;
    const clear = () => {
      for (const name of ["--collections-drawer-left", "--collections-drawer-top", "--collections-drawer-bottom", "--collections-drawer-height", "--collections-drawer-width"]) {
        root.style.removeProperty(name);
      }
    };
    const page = root.closest<HTMLElement>(".mp-library-page");
    if (!sidebar.isNarrow || !sidebar.drawerOpen || !page) {
      clear();
      return undefined;
    }
    const place = () => {
      // The library page carries a backdrop filter, so it is the containing block of the
      // fixed drawer/scrim: offsets are measured from its own box, not the window.
      const pageRect = page.getBoundingClientRect();
      const head = page.querySelector<HTMLElement>(".mp-library-sticky");
      const headBottom = head ? head.getBoundingClientRect().bottom : pageRect.top;
      const top = Math.max(pageRect.top, headBottom);
      root.style.setProperty("--collections-drawer-left", "0px");
      root.style.setProperty("--collections-drawer-top", `${Math.round(top - pageRect.top)}px`);
      root.style.setProperty("--collections-drawer-bottom", "auto");
      root.style.setProperty("--collections-drawer-height", `${Math.max(0, Math.round(pageRect.bottom - top))}px`);
      root.style.setProperty("--collections-drawer-width", `${Math.round(pageRect.width)}px`);
    };
    place();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    observer?.observe(page);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
      clear();
    };
  }, [sidebar.isNarrow, sidebar.drawerOpen]);

  const collectionSummary = selectedCollections.length > 0
    ? <span className="mp-lib-collection-selection">
      <SelectionSummary count={selectedCollections.length} text={t.selectedCollections(selectedCollections.length)}
        clearLabel={zhCN.bubble.clearSelection} onClear={clearCollectionSelection} />
      {selectedCollections.length === 1 && <ActionButton intent="link" className="mp-lib-entity-selection-action" onClick={() => openCollectionCard(selectedCollections[0]!)}>{t.open}</ActionButton>}
    </span>
    : undefined;
  return <div className="mp-collections mp-page" ref={rootRef} onKeyDown={(event) => {
    // CONS-R14: Esc clears a collection-card selection (the 打开 model never
    // opens on a single click, so Esc owns the selection here).
    if (event.key === "Escape" && selectedCollections.length > 0) {
      clearCollectionSelection();
    }
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "b") {
      event.preventDefault();
      sidebar.toggle();
    }
    if (event.key === "Escape" && sidebar.isNarrow && sidebar.drawerOpen) {
      event.preventDefault();
      sidebar.close(true);
    }
  }}>
    {sidebar.isNarrow && sidebar.drawerOpen && <OverlayScrim mode="column" className="mp-collection-drawer-scrim" onDismiss={() => sidebar.close(true)} />}
    {!sidebar.collapsed && <CollectionTree hostedInLibrary={hostedInLibrary} tree={displayTree} activeId={collections.activeId} expanded={collections.expanded} createRootRequest={createRootRequest} width={sidebar.width} onCollapse={sidebar.toggle} countPulseId={countPulseId}
      onSelect={(id) => { collections.setActiveId(id); setSelected([]); if (sidebar.isNarrow) sidebar.close(true); }} onExpanded={collections.setExpanded}
      onCreate={collections.create} onRename={collections.rename} onDelete={deleteCollection}
      onMove={async (id, parentId, beforeId) => {
        const activeAtStart = activeIdRef.current;
        await collections.move(id, parentId, beforeId);
        // LC-128 R4: only follow the moved collection when the user has not switched meanwhile.
        if (activeIdRef.current === activeAtStart) collections.setActiveId(id);
      }}
      onError={setError}
      onMembershipDrop={async (entryIds, targetId, move) => {
        await port.setMemberships({
          expectedSessionId: sessionId,
          entryIds,
          addCollectionIds: [targetId],
          removeCollectionIds: move && collections.activeId ? [collections.activeId] : [],
        });
        dispatchCollectionMembershipChanged();
        pulseCount(targetId);
        onPublishFeedback(t.addedToCollection(collections.tree.find((node) => node.collectionId === targetId)?.name ?? t.fallbackCollectionName, entryIds.length));
      }} />
    }
    {!sidebar.collapsed && !sidebar.isNarrow && <div
      role="separator"
      tabIndex={0}
      aria-label={t.resizeTreeAriaLabel}
      aria-orientation="vertical"
      aria-valuemin={200}
      aria-valuemax={400}
      aria-valuenow={sidebar.width}
      className="mp-collection-resize-hit"
      style={{ "--collection-sidebar-width": `${sidebar.width}px` } as React.CSSProperties}
      onPointerDown={startResize}
      onDoubleClick={sidebar.resetWidth}
      onKeyDown={(event) => {
        if (event.key === "ArrowLeft") {
          event.preventDefault();
          sidebar.resize(-16);
        } else if (event.key === "ArrowRight") {
          event.preventDefault();
          sidebar.resize(16);
        } else if (event.key === "Home") {
          event.preventDefault();
          sidebar.resize(200 - sidebar.width);
        } else if (event.key === "End") {
          event.preventDefault();
          sidebar.resize(400 - sidebar.width);
        }
      }}
    />}
    <section
      className="mp-collections-content mp-cinema-stage mp-content-panel"
      aria-label={zhCN.common.collectionsHeader.title(hostedInLibrary)}
      data-work-glow={workGlowUrl ? "true" : undefined}
    >
      {workGlowUrl && <div className="mp-work-glow" aria-hidden="true" style={{ "--work-glow": `url("${workGlowUrl}")` } as React.CSSProperties}><span /></div>}
      <StickyPageHeader><CollectionPageHeader hostedInLibrary={hostedInLibrary} tree={collections.tree} activeId={collections.activeId} view={view}
        filter={filter} sortField={preferences.sortField} sortDirection={preferences.sortDirection} includeDescendants={includeDescendants}
        onView={onView} onFilter={setFilter}
        onSort={(sortField, sortDirection) => updatePreferences((old) => ({ ...old, sortField, sortDirection }))}
        onIncludeDescendants={(value) => { setIncludeDescendants(value); const key = `mypikpak.collections.include-descendants:${encodeURIComponent(accountLabel ?? sessionId)}:${collections.activeId}`; try { localStorage.setItem(key, String(value)); } catch { /* Remembering is best-effort. */ } }}
        onSelect={(id) => { collections.setActiveId(id); setSelected([]); }} treeCollapsed={sidebar.collapsed} onShowTree={sidebar.open}
        onRefresh={refresh} refreshLabel={zhCN.files.refreshLabel}
        onOverview={onOverview} onBack={navigateBack} trail={trail.map((entry) => ({ id: entry.id, name: entry.name }))} onTrail={(index) => route.truncate(index + 1)}
        work={workFolder ? { id: workFolder.id, name: workFolder.name } : null} workCount={headerWorkCount} countsKnown={countsKnown} folderCount={shownFolderRows.length} onImport={drivePort.listDirectory ? () => setImportOpen(true) : undefined}
        onNewCollection={onNewCollection}
        selectionSummary={selected.length > 0
          ? <SelectionSummary count={selected.length} text={zhCN.files.selectionCountText(selected.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => setSelected([])} />
          : collectionSummary}
        selectAll={collections.activeId !== null && !workFolder ? <SelectAllButton ids={selectableIds} selectedIds={selected}
          label={zhCN.shell.components.selectAllLabel}
          disabled={selectableIds.length === 0}
          onChange={selectIds} /> : undefined}
        onLibraryRoot={onLibraryRoot} /></StickyPageHeader>
      <div className="mp-collections-scroll" ref={contentRef} role="region" aria-label={regionName} tabIndex={-1} data-focus-sink data-scrolled={stageScrolled ? "true" : "false"} onScroll={(event) => setStageScrolled(event.currentTarget.scrollTop > 2)}>
      {collections.activeId && !trail.length && !workFolder && <ChildCollectionStrip hostedInLibrary={hostedInLibrary} children={childNodes} allNodes={collections.tree} previews={childPreviews} onOpen={openCollectionCard} selectedIds={selectedCollections} onSelect={selectCollectionCard} onContext={openCollectionContext} onClearSelection={clearCollectionSelection} />}
      {routeNotice ? <InlineNotice tone="warning" message={routeNotice} /> : null}
      <SelectionActionBar menuLabel={zhCN.shell.components.selectionMenuLabel} open={selected.length > 0 && !workFolder} groups={actionGroups} />
      {error ? <InlineNotice tone="error" message={error} /> : null}
      {oldTree || oldItems
        ? <ErrorState variant="inline" title={t.refreshFailed} description={t.refreshFailed} retryLabel={t.retry}
          retrying={(oldTree && collections.treeLoading) || (oldItems && collections.itemsLoading)}
          onRetry={() => {
            if (oldTree) void collections.refreshTree();
            if (oldItems) void collections.refreshItems(includeDescendants);
          }} />
        : null}
      {missing.length > 0 && <InlineNotice tone="warning" message={t.missingItems(missing.length)}
        action={<Button variant="secondary" size="sm" pending={cleaningMissing} onClick={cleanupMissing}>{t.cleanupMissing}</Button>} />}
      {unknown.map((item) => <div className="mp-collection-unknown" key={item.entryId}>{t.unknownItem} <Button size="sm" onClick={() => setRetry((n) => n + 1)}>{t.retry}</Button></div>)}
      {workFolder ? <WorkPage
        labels={zhCN.shell.works.workPage}
        folder={workFolder}
        detail={workDetail.detail}
        summary={workSummaries.summaries[workFolder.id]}
        thumbnails={thumbnailUrls}
        coverUrl={workCover.url}
        onCoverError={workCover.onError}
        onVisibleThumbnails={(entries) => onVisibleEntriesChange(entries.map(toCollectionEntry))}
        collectionNames={collectionLabels}
        currentCollectionId={collections.activeId}
        onPlay={(id, autoResume) => {
          const entry = workDetail.detail?.videos.find((video) => video.entry.id === id)?.entry;
          if (entry) onOpenMedia?.(entry, autoResume, "parts");
        }}
        onReveal={() => onOpenEntry?.(workFolder)}
        onRevealEntry={(entry) => onRevealEntry?.(entry)}
        onOpenOther={(entry) => {
          if (entry.category === "video") onOpenMedia?.(entry);
          else onOpenEntry?.(entry);
        }}
        onDownload={() => onDownload?.([workFolder])}
        onAdd={() => setPicker([workFolder.id])}
        onOpenStill={(entry) => onOpenEntry?.(entry)}
        onSetCover={(id) => {
          if (!worksPort) return;
          void worksPort.setWorkCover({ expectedSessionId: sessionId, folderId: workFolder.id, imageEntryId: id })
            .then(() => {
              workDetail.refresh();
              workSummaries.refreshAffected([workFolder.id]);
            })
            .catch(() => setError(t.setCoverFailed));
        }}
        onRemove={() => void collections.removeItems(collections.activeId!, [workFolder.id])
          .then(() => {
            route.truncate(trail.length);
            void collections.refreshItems();
          })
          .catch(() => setError(t.removeFromCollectionFailed))}
        onAlsoIn={(id) => {
          collections.setActiveId(id);
          setSelected([]);
        }}
      />
        : routeFolder ? <div className="mp-work-folder-browse" ref={folderListing?.pageRef}>{view === "grid" && worksPort ? <PosterWall labels={zhCN.shell.works.posterWall} entries={shownFolderRows} summaries={effectiveSummaries} thumbnailUrls={thumbnailUrls} selectedIds={selected} onVisible={(start, end) => { workSummaries.onVisible(start, end); const handles = shownFolderRows.slice(start, end + 1).flatMap((entry) => { const cover = effectiveSummaries[entry.id]?.cover; if (cover) return [{ ...toCollectionEntry({ ...entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt }), id: cover.entryId }]; return entry.kind === "file" ? [toCollectionEntry(entry)] : []; }); onVisibleEntriesChange(handles); }} onOpen={openRoutedEntry} onPlay={(entry) => { void quickPlay(entry); }} onSelect={(id, modifiers) => openSelection(id, modifiers)} onClearSelection={() => setSelected([])} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} /> : <FolderBrowse labels={{ ...zhCN.shell.works.workPage.listLabels, unknown: zhCN.shell.works.workPage.unknown }} scopeKey={routeKey} entries={shownFolderRows} view={view} selected={selected} thumbnails={thumbnailUrls} restoringIds={folderListing?.restoringIds} onOpen={openRoutedEntry} onSelect={openSelection} onSelectAllKey={selectAllFromKeyboard} onClearSelection={() => setSelected([])} onVisible={(items) => onVisibleEntriesChange(items)} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} />}<div ref={folderListing?.tailRef} aria-hidden="true" /></div>
        : !collections.treeLoaded && collections.treeError
          ? <ErrorState title={t.loadFailed} description={t.loadFailedDesc} retryLabel={t.retry}
            retrying={collections.treeLoading} onRetry={() => { void collections.refreshTree(); }} />
        : !collections.treeLoaded
          ? <LoadingState />
        : collections.tree.length === 0 ? <EmptyState icon="collection" title={t.emptyTitle} description={t.emptyDescription} action={<div className="mp-collection-landing-actions"><Button variant="primary" onClick={() => setCreateRootRequest((value) => value + 1)}>{t.create}</Button><Button variant="secondary" onClick={onNavigateFiles}>{t.goToFiles}</Button></div>} />
        : !collections.activeId ? <CollectionOverview hostedInLibrary={hostedInLibrary} roots={roots} allNodes={collections.tree} shelves={shelves} thumbnails={thumbnailUrls}
          selectedIds={selectedCollections} onSelect={selectCollectionCard} onOpen={openCollectionCard}
          onContext={openCollectionContext} onClearSelection={clearCollectionSelection} />
        : !collections.itemsLoaded
          ? (collections.error
            ? <ErrorState title={t.loadFailed} description={t.loadFailedDesc} retryLabel={t.retry}
              retrying={collections.itemsLoading} onRetry={() => { void collections.refreshItems(includeDescendants); }} />
            : <LoadingState />)
        : shownEntries.length === 0 && missing.length === 0 && unknown.length === 0
          ? (filter
            ? <EmptyState icon="folder-open" title={t.noMatch} description={t.tryOtherName} />
            : childNodes.length > 0
              ? null
              : <EmptyState icon="folder-open" title={t.emptyCollection} description={t.emptyHint} action={drivePort.listDirectory ? <Button variant="primary" onClick={() => setImportOpen(true)}>{t.importFromDrive}</Button> : undefined} />)
        : view === "grid" ? <PosterWall labels={zhCN.shell.works.posterWall} entries={shownEntries} summaries={effectiveSummaries} thumbnailUrls={thumbnailUrls} selectedIds={selected} onVisible={(start, end) => { workSummaries.onVisible(start, end); const handles = shownEntries.slice(start, end + 1).flatMap((entry) => { const cover = effectiveSummaries[entry.id]?.cover; return cover ? [{ ...toCollectionEntry({ ...entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt }), id: cover.entryId }] : entry.kind === "file" ? [toCollectionEntry(entry)] : []; }); onVisibleEntriesChange(handles); }} onOpen={openRoutedEntry} onPlay={(entry) => { void quickPlay(entry); }} onSelect={(id, modifiers) => openSelection(id, modifiers)} onClearSelection={() => setSelected([])} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} /> : <FileList scopeKey={collections.activeId ?? "root"} items={shownEntries.map((entry) => ({ ...toCollectionEntry(entry), addedAtLabel: addedAtLabel(addedAt.get(entry.id)), changeHighlighted: highlightedEntryIds.includes(entry.id) }))} selectedIds={selected} viewMode={view} scrollSelector=".mp-collections-scroll"
        labels={{ ...fileListLabels, colAddedAt: t.addedAtLabel }}
        onSelect={openSelection}
        onSelectAllKey={selectAllFromKeyboard}
        onDeleteKey={() => { void remove(); }}
        onClearSelection={() => setSelected([])} onOpen={(entry) => { const found = entries.find((item) => item.id === entry.id); if (found) openRoutedEntry(found); }}
        thumbnailUrls={thumbnailUrls} onVisibleEntriesChange={onVisibleEntriesChange}
        onItemDragStart={(event, entryId) => treeDrag.start(event, { kind: "entries", entryIds: selectedSet.has(entryId) ? selected : [entryId] })}
        onThumbnailError={onThumbnailError}
        onThumbnailLoad={onThumbnailLoad}
        onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ x, y, anchor }); }} />}
      </div>
    </section>
    <CollectionDialogs
      hostedInLibrary={hostedInLibrary}
      port={port}
      sessionId={sessionId}
      accountKey={accountLabel ?? sessionId}
      listDirectory={drivePort.listDirectory}
      searchDrive={searchDrive}
      onPublishFeedback={onPublishFeedback}
      activeCollection={activeCollection}
      flashEntries={flashEntries}
      context={context}
      setContext={setContext}
      chosen={chosen}
      onOpen={openRoutedEntry}
      onReveal={onRevealEntry}
      actionGroups={actionGroups}
      collectionContext={collectionContext}
      setCollectionContext={setCollectionContext}
      openCollectionCard={openCollectionCard}
      picker={picker}
      setPicker={setPicker}
      importOpen={importOpen}
      setImportOpen={setImportOpen}
      deletePrompt={deletePrompt}
      setDeletePrompt={setDeletePrompt}
      confirmDelete={confirmCollectionDelete}
      confirm={confirm}
      selectedCount={selected.length}
      setConfirm={setConfirm}
      trash={trash}
    />
    {pageMenu}
  </div>;
}
