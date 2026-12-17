import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Button, EmptyState, FileList, Icon, InlineNotice, SelectAllButton, SelectionActionBar, SelectionSummary, type SelectionAction } from "../../components";
import { areAllSelected } from "../../components/SelectAllButton";
import { handleListShortcut } from "../../components/listShortcuts";
import { DriveMenu } from "../../components/DriveMenu";
import { useBlankContextMenu } from "../../components/useBlankClickClear";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT, dispatchCollectionMembershipChanged } from "../../components/collectionMembershipEvents";
import {
  DURATION,
  EASE,
  runInterruptibleAnimation,
  VIEW_SWITCH_KEYFRAMES,
  VIEW_SWITCH_OPTIONS,
  VIEW_SWITCH_REDUCED_KEYFRAMES,
} from "../../components/motion";
import type { CollectionDeletePreview, CollectionsPort, DeletedCollectionSnapshot } from "../../domain/collections";
import type { DriveEntry } from "../../domain/drive";
import { newRequestId } from "../../domain/id";
import type { BatchRenameOpenRequest } from "../../domain/batchRename";
import { zhCN } from "../../locales/zh-CN";
import { useCollections } from "./hooks/useCollections";
import { useThumbnails } from "../../components/useThumbnails";
import { CollectionTree } from "./components/CollectionTree";
import { CollectionPickerDialog } from "./components/CollectionPickerDialog";
import { CollectionImportHost, type ImportSearchInput, type ImportSearchOutput } from "../../components/import";
import { CollectionDeleteDialog } from "./components/CollectionDeleteDialog";
import { CollectionEntryMenu, type CollectionContextMenu } from "./components/CollectionEntryMenu";
import { CollectionTrashDialog } from "./components/CollectionTrashDialog";
import { CollectionOverview } from "./components/CollectionOverview";
import { CollectionPageHeader } from "./components/CollectionPageHeader";
import { useTreeDrag } from "./hooks/useTreeDrag";
import { useCollectionPreferences } from "./hooks/useCollectionPreferences";
import { useCollectionSidebar } from "./hooks/useCollectionSidebar";
import { useChildCollectionPreviews } from "./hooks/useChildCollectionPreviews";
import { addedAtLabel, filterCollectionEntries, sortCollectionEntries, toCollectionEntry } from "./collectionItems";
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
import { useCinemaOverview } from "./hooks/useCinemaOverview";
import { useRecursiveFolderCovers } from "./hooks/useRecursiveFolderCovers";
import { useCollectionTrail, type TrailDetail } from "./hooks/useCollectionTrail";

const t = zhCN.collections;

interface CollectionDrivePort {
  listDirectory?: import("../files").DrivePort["listDirectory"];
  getEntry?: (input: { entryId: string; expectedSessionId: string; localOnly?: boolean }) => Promise<TrailDetail>;
  subscribeChanges?: (input: { expectedSessionId: string }, callback: (event: { parents: (string | null)[] }) => void) => () => void;
  folderPreviews?: (input: { expectedSessionId: string; folderIds: string[] }) => Promise<Record<string, import("../../domain/drive").DrivePreviewChild[]>>;
  requestThumbnailHandles?: (input: { expectedSessionId: string; entries: { entryId: string; modifiedAt?: string | null }[]; size?: "large" }) => Promise<{ entryId: string; url: string }[]>;
  cancelThumbnails?: (input: { expectedSessionId: string; entryIds: string[] }) => Promise<void>;
}

interface CollectionTrashPort {
  moveToTrash?: (input: { expectedSessionId: string; entryIds: string[]; requestId: string }) => Promise<{ outcome: string }[]>;
  list?: (...args: never[]) => unknown;
}

interface Props {
  port: CollectionsPort; sessionId: string; drivePort: CollectionDrivePort; trashPort?: CollectionTrashPort; hostedInLibrary?: boolean;
  accountLabel?: string;
  onOpenMedia?: (entry: DriveEntry, autoResume?: boolean) => void;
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
  searchDrive?: (input: ImportSearchInput) => Promise<ImportSearchOutput>;
  folderListing?: {
    entries: DriveEntry[]; pageRef: React.RefObject<HTMLDivElement | null>; tailRef: React.RefObject<HTMLDivElement | null>;
    onNavigate: (folderId: string | null, breadcrumbs: { id: string | null; name: string }[]) => void;
    loadStatus: string; paginationStatus: string;
    /** BRW-B18-R6: rows a trash restore just re-inserted; the folder view tints them. */
    restoringIds?: ReadonlySet<string>;
  };
}

export function CollectionsPage({ port, sessionId, drivePort, trashPort, hostedInLibrary = false, accountLabel, onOpenMedia, onOpenEntry, onRevealEntry, onDownload, onShare, onPublishFeedback, onNavigateFiles = () => {}, onBatchRename, onLibraryRoot, worksPort, searchDrive, folderListing, active = true }: Props) {
  const collections = useCollections(port, sessionId, accountLabel);
  const childNodes = useMemo(
    () => collections.tree.filter((node) => node.parentId === collections.activeId),
    [collections.tree, collections.activeId],
  );
  const childPreviews = useChildCollectionPreviews(port, drivePort, sessionId, childNodes);
  const [selected, setSelected] = useState<string[]>([]);
  const [selectionAnchorId, setSelectionAnchorId] = useState<string | null>(null);
  // CONS-R14/LUB-CR-10: 合集总览 and 子合集 cards share one select-then-open model.
  const [selectedCollections, setSelectedCollections] = useState<string[]>([]);
  const [collectionContext, setCollectionContext] = useState<{ id: string; name: string; anchor: HTMLElement; x: number; y: number } | null>(null);
  const [stageScrolled, setStageScrolled] = useState(false);
  const contentRef = useRef<HTMLElement>(null);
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
  const shelves = useCinemaOverview(port, worksPort, sessionId, roots, !collections.activeId, drivePort.listDirectory);
  const folderRows = folderListing?.entries ?? [];
  const workDetail = useWorkDetail(worksPort, sessionId, workFolder?.id ?? null);
  const preferenceKey = collectionPreferenceKey(accountLabel, sessionId, collections.activeId);
  const sidebar = useCollectionSidebar(accountLabel ?? sessionId);
  useEffect(() => { if (!active) sidebar.close(); }, [active, sidebar.close]);
  const { preferences, updatePreferences } = useCollectionPreferences(preferenceKey);
  const view = preferences.view;
  const viewAnimRef = useRef<Animation | null>(null);
  const navAnimRef = useRef<Animation | null>(null);
  const prevViewRef = useRef(view);
  const prevCollectionIdRef = useRef(collections.activeId);
  const navDepth = (collections.activeId ? collectionPath(collections.tree, collections.activeId).length : 0)
    + trail.length
    + (workFolder ? 1 : 0);
  const prevRouteKeyRef = useRef(routeKey);
  const prevNavDepthRef = useRef(navDepth);
  useLayoutEffect(() => {
    const previousRouteKey = prevRouteKeyRef.current;
    const previousDepth = prevNavDepthRef.current;
    prevRouteKeyRef.current = routeKey;
    prevNavDepthRef.current = navDepth;
    if (previousRouteKey === routeKey) return;
    const direction = navDepth < previousDepth ? "back" : "forward";
    runInterruptibleAnimation(
      contentRef.current,
      navAnimRef,
      [{ opacity: 0, transform: `translateX(${direction === "back" ? -8 : 8}px)` }, { opacity: 1, transform: "translateX(0)" }],
      [{ opacity: 0 }, { opacity: 1 }],
      { duration: DURATION.fast, easing: EASE.standard },
    );
  }, [routeKey, navDepth]);
  useLayoutEffect(() => {
    const previousView = prevViewRef.current;
    const previousCollectionId = prevCollectionIdRef.current;
    prevViewRef.current = view;
    prevCollectionIdRef.current = collections.activeId;
    if (previousView === view) return;
    // UI-R68c: switching collections is horizontal navigation; a remembered
    // view difference must not stack the vertical view-switch motion on it.
    if (previousCollectionId !== collections.activeId) return;
    // UI-R68b: only an active collection's poster/list swap animates; work,
    // folder routes, overview and the empty state have no grid↔list pair.
    if (workFolder || routeFolder || !collections.activeId) return;
    const target = contentRef.current?.querySelector<HTMLElement>(".mp-work-poster-scroll, .mp-list-panel") ?? null;
    runInterruptibleAnimation(
      target,
      viewAnimRef,
      VIEW_SWITCH_KEYFRAMES,
      VIEW_SWITCH_REDUCED_KEYFRAMES,
      VIEW_SWITCH_OPTIONS,
    );
  }, [view, workFolder, routeFolder, collections.activeId]);
  useEffect(() => () => {
    viewAnimRef.current?.cancel();
    navAnimRef.current?.cancel();
  }, []);
  const [filter, setFilter] = useState("");
  const [includeDescendants, setIncludeDescendants] = useState(false);
  const treeDrag = useTreeDrag();
  const [importOpen, setImportOpen] = useState(false);
  const activeCollection = collections.tree.find((node) => node.collectionId === collections.activeId);
  const [picker, setPicker] = useState<string[] | null>(null);
  const [confirm, setConfirm] = useState(false);
  const [error, setError] = useState("");
  const [cleaningMissing, setCleaningMissing] = useState(false);
  const [context, setContext] = useState<CollectionContextMenu | null>(null);
  const [blankContext, setBlankContext] = useState<{ anchor: HTMLElement; x: number; y: number } | null>(null);
  useBlankContextMenu(contentRef, !workFolder, (anchor, x, y) => {
    setContext(null);
    setBlankContext({ anchor, x, y });
  });
  const [batchNames, setBatchNames] = useState<Record<string, string>>({});
  const [createRootRequest, setCreateRootRequest] = useState(0);
  const [highlightedEntryIds, setHighlightedEntryIds] = useState<string[]>([]);
  const highlightTimer = useRef<number | null>(null);
  useEffect(() => () => { if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current); }, []);
  const flashEntries = (entryIds: string[]) => {
    if (entryIds.length === 0) return;
    setHighlightedEntryIds(entryIds);
    if (highlightTimer.current !== null) window.clearTimeout(highlightTimer.current);
    highlightTimer.current = window.setTimeout(() => setHighlightedEntryIds([]), 600);
  };
  const [countPulseId, setCountPulseId] = useState<string | null>(null);
  const countPulseTimer = useRef<number | null>(null);
  const [deletePrompt, setDeletePrompt] = useState<{
    node: { collectionId: string; name: string };
    preview: CollectionDeletePreview;
    resolve: () => void;
    reject: (error: Error) => void;
  } | null>(null);
  const undoSnapshot = useRef<DeletedCollectionSnapshot | null>(null);
  useEffect(() => { undoSnapshot.current = null; }, [sessionId, accountLabel]);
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
    setDeletePrompt(null);
    setBatchNames({});
  }, [collections.activeId, sessionId, accountLabel]);
  useEffect(() => {
    setSelected([]);
    setSelectionAnchorId(null);
    setContext(null);
    const frame = requestAnimationFrame(() => {
      const content = contentRef.current;
      if (!content) return;
      content.scrollTop = 0;
      setStageScrolled(false);
      // LIB-B28: hosted in 影库 the collection title is an h2 (one h1 per page).
      content.querySelector<HTMLElement>("h1, .mp-cinema-title h2")?.focus({ preventScroll: true });
    });
    return () => cancelAnimationFrame(frame);
  }, [routeKey]);
  const publishDeleteUndo = (snapshot: DeletedCollectionSnapshot) => {
    undoSnapshot.current = snapshot;
    onPublishFeedback(t.deleteUndone, "check", { label: t.undo, onClick: () => {
      const current = undoSnapshot.current; undoSnapshot.current = null; if (!current) return;
      void port.restore({ expectedSessionId: sessionId, snapshot: current }).then(() => collections.refreshTree()).catch((error: unknown) => {
        const code = (error as { code?: string })?.code;
        onPublishFeedback(code?.includes("invalid_input") ? t.undoParentDeleted : t.undoFailed, "alert");
      });
    } }, () => { if (undoSnapshot.current === snapshot) undoSnapshot.current = null; });
  };
  const deleteCollection = (collectionId: string) => new Promise<void>((resolve, reject) => {
    const node = collections.tree.find((item) => item.collectionId === collectionId);
    if (!node) { reject(new Error("missing collection")); return; }
    void port.deletePreview({ expectedSessionId: sessionId, collectionId }).then(async (preview) => {
      if (preview.descendants === 0 && preview.distinctItems === 0) {
        const snapshot = await port.delete({ expectedSessionId: sessionId, collectionId });
        const activeDeleted = collections.activeId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === collections.activeId);
        if (activeDeleted) { collections.setActiveId(null); setSelected([]); }
        await collections.refreshTree(); publishDeleteUndo(snapshot); resolve(); return;
      }
      setDeletePrompt({ node, preview, resolve, reject });
    }).catch((error: unknown) => { setError(t.deleteFailed); reject(error instanceof Error ? error : new Error("delete failed")); });
  });
  const confirmCollectionDelete = async () => {
    const pending = deletePrompt; if (!pending) return;
    try {
      const snapshot = await port.delete({ expectedSessionId: sessionId, collectionId: pending.node.collectionId });
      const activeDeleted = collections.activeId && [snapshot.root, ...snapshot.descendants].some((item) => item.id === collections.activeId);
      if (activeDeleted) { collections.setActiveId(null); setSelected([]); }
      await collections.refreshTree(); publishDeleteUndo(snapshot); setDeletePrompt(null); pending.resolve();
    } catch { setError(t.deleteFailed); setDeletePrompt(null); pending.reject(new Error("delete failed")); }
  };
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
  const [resolved, setResolved] = useState<Record<string, DriveEntry | "missing">>({});
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let cancelled = false;
    setResolved({});
    const ids = collections.items.filter((item) => !item.entry).map((item) => item.entryId);
    const lookup = async () => {
      if (!drivePort.getEntry) return;
      for (let i = 0; i < ids.length && !cancelled; i += 8) {
        const batch = await Promise.all(ids.slice(i, i + 8).map(async (id) => {
          try {
            const entry = await drivePort.getEntry!({ expectedSessionId: sessionId, entryId: id });
            return [id, entry] as const;
          } catch (error) {
            const code = (error as { code?: string })?.code;
            return code === "drive_not_found" || code === "not_found"
              ? [id, "missing"] as const
              : null;
          }
        }));
        if (cancelled) return;
        const resolvedBatch = batch.filter((item) => item !== null);
        if (resolvedBatch.length > 0) {
          setResolved((old) => {
            const next = { ...old };
            for (const [id, entry] of resolvedBatch) next[id] = entry;
            return next;
          });
        }
      }
    };
    void lookup();
    return () => { cancelled = true; };
  }, [collections.items, collections.activeId, sessionId, drivePort, retry]);
  const addedAt = useMemo(
    () => new Map(collections.items.map((item) => [item.entryId, item.addedAtMs])),
    [collections.items],
  );
  const entries = useMemo(() => collections.items.flatMap((item) => {
    const entry = item.entry ?? resolved[item.entryId];
    if (!entry || entry === "missing") return [];
    return [batchNames[entry.id] ? { ...entry, name: batchNames[entry.id]! } : entry];
  }), [collections.items, resolved, batchNames]);
  const visibleEntries = useMemo(
    () => sortCollectionEntries(
      filterCollectionEntries(entries, filter),
      preferences.sortField,
      preferences.sortDirection,
      addedAt,
    ),
    [entries, filter, preferences.sortField, preferences.sortDirection, addedAt],
  );
  const posterEntries = routeFolder ? folderRows : visibleEntries;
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
  const collectionLabels = useMemo(() => new Map(collections.tree.map((node) => [node.collectionId, collectionPath(collections.tree, node.collectionId).map((part) => part.name).join(" / ")])), [collections.tree]);
  const selectedSet = useMemo(() => new Set(selected), [selected]);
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
      if (workFolder && event.parents.includes(workFolder.id)) workDetail.refresh();
      void route.refresh(event.parents);
      workSummaries.refreshAffected(event.parents.filter((id): id is string => Boolean(id)));
    });
  }, [drivePort, sessionId, workFolder?.id, route.refresh, workSummaries.refreshAffected, workDetail.refresh]);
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
      if (first) onOpenMedia?.(first, summary.resume?.entryId === first.id); else void route.open(entry, async () => true);
    } catch { openRoutedEntry(entry); }
  };
  const missing = useMemo(
    () => collections.items.filter((item) => !item.entry && resolved[item.entryId] === "missing"),
    [collections.items, resolved],
  );
  const unknown = useMemo(
    () => collections.items.filter((item) => !item.entry && !resolved[item.entryId]),
    [collections.items, resolved],
  );
  const remove = async () => {
    if (!collections.activeId || !selected.length) return;
    try {
      const undo = await collections.removeItems(collections.activeId, selected);
      setSelected([]);
      onPublishFeedback(t.removedFromCollection, "check", { label: t.undo, onClick: () => { void undo().catch(() => setError(t.undoFailedShort)); } });
    } catch { setError(t.removeFailed); }
  };
  const trash = async () => {
    if (!trashPort?.moveToTrash) return;
    try {
      const result = await trashPort.moveToTrash({
        expectedSessionId: sessionId,
        entryIds: selected,
        requestId: newRequestId(),
      });
      if (result.some((item) => item.outcome !== "succeeded")) setError(t.trashPartialFailed);
      setConfirm(false);
      setSelected([]);
      setSelectionAnchorId(null);
      await Promise.all([collections.refreshItems(), collections.refreshTree()]);
    } catch { setError(t.trashFailed); }
  };
  const cleanupMissing = () => {
    if (!collections.activeId || cleaningMissing) return;
    setCleaningMissing(true);
    void collections.removeItems(collections.activeId, missing.map((item) => item.entryId))
      .catch(() => setError(t.cleanupFailed))
      .finally(() => setCleaningMissing(false));
  };
  const actions: SelectionAction[] = routeFolder ? [] : [
    { id: "remove", icon: <Icon name="minus-circle" />, label: t.removeAction, onSelect: () => void remove() },
  ];
  actions.push({ id: "collections", icon: <Icon name="collection" />, label: t.addAction, onSelect: () => setPicker(selected) });
  if (onDownload) actions.push({ id: "download", icon: <Icon name="download" />, label: zhCN.files.download, onSelect: () => onDownload(chosen) });
  if (onShare) actions.push({ id: "share", icon: <Icon name="share" />, label: t.shareAction, onSelect: () => onShare(chosen, document.activeElement as HTMLElement) });
  if (trashPort?.moveToTrash) actions.push({ id: "trash", icon: <Icon name="trash" />, label: t.moveToTrashAction, tone: "danger", onSelect: () => setConfirm(true) });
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
  if (openBatchRename) actions.push({ id: "batch-rename", icon: <Icon name="pencil" />, label: zhCN.files.batchRename, onSelect: openBatchRename });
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
  const headerWorkCount = collections.activeId
    // Item count is exact and local; counting works would need summaries for every (off-screen) folder.
    ? visibleEntries.length
    : [...shelves.values()].reduce((total, shelf) => total + shelf.count, 0);
  const selectableEntries = routeFolder ? folderRows : visibleEntries;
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
  // CONS-R5/R1: Ctrl+A replaces with the exact 全选 button scope (never a union with hidden leftovers).
  const selectAllFromKeyboard = useCallback(() => {
    setSelected(areAllSelected(selectableIds, selected) ? [] : [...selectableIds]);
    setSelectionAnchorId(null);
  }, [selectableIds, selected]);
  const clearCollectionSelection = useCallback(() => {
    setSelectedCollections([]);
    setCollectionContext(null);
  }, []);
  const openCollectionCard = useCallback((id: string) => {
    setSelectedCollections([]);
    setCollectionContext(null);
    setSelected([]);
    collections.setActiveId(id);
  }, [collections.setActiveId]);
  const selectCollectionCard = (id: string, modifiers: { additive: boolean; range: boolean }) => {
    setSelectedCollections((old) => modifiers.additive
      ? (old.includes(id) ? old.filter((value) => value !== id) : [...old, id])
      : [id]);
  };
  const openCollectionContext = (id: string, name: string, anchor: HTMLElement, x: number, y: number) => {
    setSelectedCollections((old) => old.includes(id) ? old : [id]);
    setCollectionContext({ id, name, anchor, x, y });
  };
  const collectionSummary = selectedCollections.length > 0
    ? <span className="mp-lib-collection-selection">
      <SelectionSummary count={selectedCollections.length} text={t.selectedCollections(selectedCollections.length)}
        clearLabel={zhCN.bubble.clearSelection} onClear={clearCollectionSelection} />
      {selectedCollections.length === 1 && <button type="button" className="mp-lib-entity-selection-action" onClick={() => openCollectionCard(selectedCollections[0]!)}>{t.open}</button>}
    </span>
    : undefined;
  return <div className="mp-collections mp-page" onKeyDown={(event) => {
    // CONS-R14: Esc clears a collection-card selection (the 打开 model never
    // opens on a single click, so Esc owns the selection here).
    if (event.key === "Escape" && selectedCollections.length > 0) {
      clearCollectionSelection();
    }
    if (event.altKey && event.key === "ArrowLeft" && (trail.length > 0 || workFolder || collections.activeId)) {
      event.preventDefault();
      navigateBack();
    }
    if (event.ctrlKey && event.shiftKey && event.key.toLowerCase() === "b") {
      event.preventDefault();
      sidebar.toggle();
    }
    if (event.key === "Escape" && sidebar.isNarrow && sidebar.drawerOpen) {
      event.preventDefault();
      sidebar.close(true);
    }
    // CONS-R5: keyboard contract; the list-level FileList props consume first
    // (defaultPrevented), so this fallback covers grid views exactly once.
    if (routeFolder === null && selected.length) {
      if (handleListShortcut(event, { onSelectAll: selectAllFromKeyboard, onDelete: () => { void remove(); } })) return;
    } else {
      if (handleListShortcut(event, { onSelectAll: selectAllFromKeyboard })) return;
    }
  }}>
    {sidebar.isNarrow && sidebar.drawerOpen && <button type="button" aria-label={t.closeTreeAriaLabel} className="mp-collection-drawer-scrim" onClick={() => sidebar.close(true)} />}
    {!sidebar.collapsed && <CollectionTree hostedInLibrary={hostedInLibrary} tree={collections.tree} activeId={collections.activeId} expanded={collections.expanded} createRootRequest={createRootRequest} width={sidebar.width} onCollapse={sidebar.toggle} countPulseId={countPulseId}
      onSelect={(id) => { collections.setActiveId(id); setSelected([]); if (sidebar.isNarrow) sidebar.close(true); }} onExpanded={collections.setExpanded}
      onCreate={collections.create} onRename={collections.rename} onDelete={deleteCollection} onMove={async (id, parentId, beforeId) => { await collections.move(id, parentId, beforeId); collections.setActiveId(id); }}
      onMembershipDrop={async (entryIds, targetId, move) => {
        await port.setMemberships({
          expectedSessionId: sessionId,
          entryIds,
          addCollectionIds: [targetId],
          removeCollectionIds: move && collections.activeId ? [collections.activeId] : [],
        });
        dispatchCollectionMembershipChanged();
        setCountPulseId(targetId);
        if (countPulseTimer.current !== null) window.clearTimeout(countPulseTimer.current);
        countPulseTimer.current = window.setTimeout(() => setCountPulseId(null), 600);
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
      style={{ left: sidebar.width + 12 }}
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
      ref={contentRef}
      data-work-glow={workGlowUrl ? "true" : undefined}
      data-scrolled={stageScrolled ? "true" : "false"}
      onScroll={(event) => setStageScrolled(event.currentTarget.scrollTop > 2)}
    >
      {workGlowUrl && <div className="mp-work-glow" aria-hidden="true" style={{ "--work-glow": `url("${workGlowUrl}")` } as React.CSSProperties}><span /></div>}
      <CollectionPageHeader hostedInLibrary={hostedInLibrary} tree={collections.tree} activeId={collections.activeId} view={view}
        filter={filter} sortField={preferences.sortField} sortDirection={preferences.sortDirection} includeDescendants={includeDescendants}
        onView={(next) => updatePreferences((old) => ({ ...old, view: next }))} onFilter={setFilter}
        onSort={(sortField, sortDirection) => updatePreferences((old) => ({ ...old, sortField, sortDirection }))}
        onIncludeDescendants={(value) => { setIncludeDescendants(value); const key = `mypikpak.collections.include-descendants:${encodeURIComponent(accountLabel ?? sessionId)}:${collections.activeId}`; try { localStorage.setItem(key, String(value)); } catch { /* Remembering is best-effort. */ } }}
        onSelect={(id) => { collections.setActiveId(id); setSelected([]); }} treeCollapsed={sidebar.collapsed} onShowTree={sidebar.open} childPreviews={childPreviews}
        onRefresh={() => { void Promise.all([collections.refreshTree(), collections.activeId ? collections.refreshItems(includeDescendants) : Promise.resolve()]); }} refreshLabel={zhCN.files.refreshLabel}
        onOverview={onOverview} onBack={navigateBack} trail={trail.map((entry) => ({ id: entry.id, name: entry.name }))} onTrail={(index) => route.truncate(index + 1)}
        work={workFolder ? { id: workFolder.id, name: workFolder.name } : null} workCount={headerWorkCount} folderCount={folderRows.length} onImport={drivePort.listDirectory ? () => setImportOpen(true) : undefined}
        onNewCollection={() => { sidebar.open(); setCreateRootRequest((value) => value + 1); }}
        selectionSummary={selected.length > 0
          ? <SelectionSummary count={selected.length} text={zhCN.files.selectionCountText(selected.length)}
            clearLabel={zhCN.bubble.clearSelection} onClear={() => setSelected([])} />
          : collectionSummary}
        childSelectedIds={selectedCollections}
        onChildOpen={openCollectionCard}
        onChildSelect={selectCollectionCard}
        onChildContext={openCollectionContext}
        onChildClearSelection={clearCollectionSelection}
        selectAll={collections.activeId !== null && !workFolder ? <SelectAllButton ids={selectableIds} selectedIds={selected}
          label={zhCN.shell.components.selectAllLabel}
          disabled={selectableIds.length === 0}
          onChange={(ids) => { setSelected(ids); setSelectionAnchorId(null); }} /> : undefined}
        onLibraryRoot={onLibraryRoot} />
      {routeNotice ? <InlineNotice tone="warning" message={routeNotice} /> : null}
      <SelectionActionBar open={selected.length > 0 && !workFolder} groups={[actions]} />
      {error || collections.error ? <InlineNotice tone="error" message={error || t.loadFailed} /> : null}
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
          if (entry) onOpenMedia?.(entry, autoResume);
        }}
        onReveal={() => onRevealEntry?.(workFolder)}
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
        : routeFolder ? <div className="mp-work-folder-browse" ref={folderListing?.pageRef}>{view === "grid" && worksPort ? <PosterWall labels={zhCN.shell.works.posterWall} entries={folderRows} summaries={effectiveSummaries} thumbnailUrls={thumbnailUrls} selectedIds={selected} onVisible={(start, end) => { workSummaries.onVisible(start, end); const handles = folderRows.slice(start, end + 1).flatMap((entry) => { const cover = effectiveSummaries[entry.id]?.cover; if (cover) return [{ ...toCollectionEntry({ ...entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt }), id: cover.entryId }]; return entry.kind === "file" ? [toCollectionEntry(entry)] : []; }); onVisibleEntriesChange(handles); }} onOpen={openRoutedEntry} onPlay={(entry) => { void quickPlay(entry); }} onSelect={(id, modifiers) => openSelection(id, modifiers)} onClearSelection={() => setSelected([])} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} /> : <FolderBrowse labels={{ ...zhCN.shell.works.workPage.listLabels, unknown: zhCN.shell.works.workPage.unknown }} scopeKey={routeKey} entries={folderRows} view={view} selected={selected} thumbnails={thumbnailUrls} restoringIds={folderListing?.restoringIds} onOpen={openRoutedEntry} onSelect={openSelection} onSelectAllKey={selectAllFromKeyboard} onClearSelection={() => setSelected([])} onVisible={(items) => onVisibleEntriesChange(items)} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} />}<div ref={folderListing?.tailRef} aria-hidden="true" /></div>
        : collections.tree.length === 0 ? <EmptyState icon="collection" title={t.emptyTitle} description={t.emptyDescription} action={<div className="mp-collection-landing-actions"><Button variant="primary" onClick={() => setCreateRootRequest((value) => value + 1)}>{t.create}</Button><Button variant="secondary" onClick={onNavigateFiles}>{t.goToFiles}</Button></div>} />
        : !collections.activeId ? <CollectionOverview roots={roots} allNodes={collections.tree} shelves={shelves} thumbnails={thumbnailUrls}
          selectedIds={selectedCollections} onSelect={selectCollectionCard} onOpen={openCollectionCard}
          onContext={openCollectionContext} onClearSelection={clearCollectionSelection} />
        : visibleEntries.length === 0 && missing.length === 0 && unknown.length === 0
          ? (filter
            ? <EmptyState icon="folder-open" title={t.noMatch} description={t.tryOtherName} />
            : childNodes.length > 0
              ? null
              : <EmptyState icon="folder-open" title={t.emptyCollection} description={t.emptyHint} action={drivePort.listDirectory ? <Button variant="primary" onClick={() => setImportOpen(true)}>{t.importFromDrive}</Button> : undefined} />)
        : view === "grid" ? <PosterWall labels={zhCN.shell.works.posterWall} entries={visibleEntries} summaries={effectiveSummaries} thumbnailUrls={thumbnailUrls} selectedIds={selected} onVisible={(start, end) => { workSummaries.onVisible(start, end); const handles = visibleEntries.slice(start, end + 1).flatMap((entry) => { const cover = effectiveSummaries[entry.id]?.cover; return cover ? [{ ...toCollectionEntry({ ...entry, id: cover.entryId, kind: "file", category: cover.source === "videoFrame" ? "video" : "image", modifiedAt: cover.modifiedAt }), id: cover.entryId }] : entry.kind === "file" ? [toCollectionEntry(entry)] : []; }); onVisibleEntriesChange(handles); }} onOpen={openRoutedEntry} onPlay={(entry) => { void quickPlay(entry); }} onSelect={(id, modifiers) => openSelection(id, modifiers)} onClearSelection={() => setSelected([])} onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ anchor, x, y }); }} /> : <FileList scopeKey={collections.activeId ?? "root"} items={visibleEntries.map((entry) => ({ ...toCollectionEntry(entry), addedAtLabel: addedAtLabel(addedAt.get(entry.id)), changeHighlighted: highlightedEntryIds.includes(entry.id) }))} selectedIds={selected} viewMode={view} scrollSelector=".mp-cinema-stage"
        labels={{ collectionAriaLabel: zhCN.files.collectionAriaLabel, colName: zhCN.files.colName, colSize: zhCN.files.colSize, colModified: zhCN.files.colModified, colAddedAt: t.addedAtLabel, folderKindLabel: zhCN.folderKindLabel, starredLabel: zhCN.files.starredLabel, selectItemLabel: zhCN.shell.components.selectItem, pinnedLabel: zhCN.shell.components.pinned, pinnedStarredLabel: zhCN.shell.components.pinnedStarred }}
        onSelect={openSelection}
        onSelectAllKey={selectAllFromKeyboard}
        onDeleteKey={() => { void remove(); }}
        onClearSelection={() => setSelected([])} onOpen={(entry) => { const found = entries.find((item) => item.id === entry.id); if (found) openRoutedEntry(found); }}
        thumbnailUrls={thumbnailUrls} onVisibleEntriesChange={onVisibleEntriesChange}
        onItemDragStart={(event, entryId) => treeDrag.start(event, { kind: "entries", entryIds: selectedSet.has(entryId) ? selected : [entryId] })}
        onThumbnailError={onThumbnailError}
        onThumbnailLoad={onThumbnailLoad}
        onContext={(entry, anchor, x, y) => { if (!selectedSet.has(entry.id)) setSelected([entry.id]); setContext({ x, y, anchor }); }} />}
    </section>
    {context && <CollectionEntryMenu menu={context} chosen={chosen} onOpen={openRoutedEntry} onReveal={onRevealEntry} selectionActions={[actions]}
      onClose={(restore) => { if (restore) context.anchor.focus({ preventScroll: true }); setContext(null); }} />}
    {collectionContext && <DriveMenu className="mp-context-menu" label={t.collectionContextLabel(collectionContext.name)} anchor={collectionContext.anchor}
      point={{ x: collectionContext.x, y: collectionContext.y }}
      onClose={(restore) => { if (restore) collectionContext.anchor.focus({ preventScroll: true }); setCollectionContext(null); }}>
      <button type="button" role="menuitem" onClick={() => {
        const id = collectionContext.id;
        setCollectionContext(null);
        openCollectionCard(id);
      }}>{t.open}</button>
    </DriveMenu>}
    {blankContext ? (
      <DriveMenu className="mp-context-menu" label={t.blankContextLabel} anchor={blankContext.anchor} dismissOnAnchorClick
        point={{ x: blankContext.x, y: blankContext.y }}
        onClose={(restore) => { if (restore) blankContext.anchor.focus({ preventScroll: true }); setBlankContext(null); }}>
        {!collections.activeId ? (
          <button type="button" role="menuitem" onClick={() => { setBlankContext(null); setCreateRootRequest((value) => value + 1); }}>
            <Icon name="plus" size={16} />{t.create}
          </button>
        ) : (
          <>
            {drivePort.listDirectory ? (
              <button type="button" role="menuitem" onClick={() => { setBlankContext(null); setImportOpen(true); }}>
                <Icon name="plus" size={16} />{t.importFromDrive}
              </button>
            ) : null}
            <button type="button" role="menuitem" onClick={() => { setBlankContext(null); updatePreferences((old) => ({ ...old, view: old.view === "grid" ? "list" : "grid" })); }}>
              <Icon name={view === "grid" ? "list" : "grid"} size={16} />{view === "grid" ? t.switchToList : t.switchToPoster}
            </button>
          </>
        )}
        <button type="button" role="menuitem" onClick={() => { setBlankContext(null); void Promise.all([collections.refreshTree(), collections.activeId ? collections.refreshItems(includeDescendants) : Promise.resolve()]); }}>
          <Icon name="refresh" size={16} />{t.refresh}
        </button>
      </DriveMenu>
    ) : null}
    {picker && <CollectionPickerDialog port={port} sessionId={sessionId} accountKey={accountLabel ?? sessionId} entryIds={picker} onClose={() => setPicker(null)} onSaved={(changedIds) => {
      flashEntries(changedIds);
    }} />}
    {activeCollection && drivePort.listDirectory ? <CollectionImportHost open={importOpen} port={port} listDirectory={drivePort.listDirectory} searchDrive={searchDrive} sessionId={sessionId} accountKey={accountLabel ?? sessionId} collection={{ id: activeCollection.collectionId, name: activeCollection.name }} originElement={document.activeElement as HTMLElement} onClose={() => setImportOpen(false)} onImported={(ids) => flashEntries(ids)} publishFeedback={onPublishFeedback} labels={zhCN.shell.import} /> : null}
    {deletePrompt && <CollectionDeleteDialog name={deletePrompt.node.name} preview={deletePrompt.preview} onCancel={() => { deletePrompt.reject(new Error("cancelled")); setDeletePrompt(null); }} onConfirm={() => void confirmCollectionDelete()} />}
    <CollectionTrashDialog open={confirm} count={selected.length} onClose={() => setConfirm(false)} onConfirm={() => void trash()} />
  </div>;
}
