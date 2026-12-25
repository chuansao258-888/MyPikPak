import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { FileCard, type CollectionEntry, type CollectionPreviewChild } from "./FileCard";
import { FileRow } from "./FileRow";
import type { CollectionViewMode } from "./ContentHeader";
import {
  DURATION,
  EASE,
  isReducedMotionActive,
  runInterruptibleAnimation,
  VIEW_SWITCH_KEYFRAMES,
  VIEW_SWITCH_OPTIONS,
  VIEW_SWITCH_REDUCED_KEYFRAMES,
} from "./motion";
import {
  computeViewportBounds,
  GRID_OVERSCAN_ROWS,
  LIST_OVERSCAN_ROWS,
  readLayoutMetrics,
  useVirtualRows,
} from "./useVirtualRows";
import { buildEntryLookup, createCollectionEvents } from "./fileListNavigation";
import { useBlankClickClear } from "./useBlankClickClear";
import { handleListShortcut } from "./listShortcuts";

export interface FileListLabels {
  collectionAriaLabel: string;
  colName: string;
  colSize: string;
  colModified: string;
  colAddedAt?: string;
  folderKindLabel: string;
  starredLabel: string;
  selectItemLabel?: (name: string) => string;
  pinnedLabel?: string;
  pinnedStarredLabel?: string;
}

export interface FileListProps {
  items: readonly CollectionEntry[];
  scrollSelector?: string;
  active?: boolean;
  restoreScrollTop?: number | null;
  selectedIds: readonly string[];
  viewMode: CollectionViewMode;
  /** UI-R68c: identifies the page/folder; a change skips exit ghosts and cross-scope view motion. */
  scopeKey?: string;
  labels: FileListLabels;
  onSelect: (entryId: string, modifiers: { additive: boolean; range: boolean }) => void;
  onClearSelection?: () => void;
  onOpen: (entry: CollectionEntry) => void;
  onTailFocus?: () => void;
  onContext?: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  /** Trailing per-row actions for list view (e.g. trash restore/permanent delete). */
  rowActions?: (entry: CollectionEntry) => ReactNode;
  thumbnailUrls?: ReadonlyMap<string, string>;
  /** THC-B11: a thumbnail <img> failed; the owner drops and re-requests it. */
  onThumbnailError?: (entryId: string, url: string) => void;
  /** THC-S16: a thumbnail <img> loaded; the upgrade watch stops for it. */
  onThumbnailLoad?: (entryId: string) => void;
  /** BRW-B18c: ids re-inserted by a trash undo; their row/card shows the restore tint. */
  restoringIds?: ReadonlySet<string>;
  onVisibleEntriesChange?: (items: readonly CollectionEntry[]) => void;
  collectionMemberships?: ReadonlyMap<string, { count: number; tooltip: string }>;
  onItemDragStart?: (event: React.DragEvent, entryId: string) => void;
  /**
   * R59-F C6: the content arrived from the local answer within 200 ms, so the
   * mount/append fade-in is skipped (the DRV-R1.5 fade stays for later content).
   */
  suppressArrivalFade?: boolean;
  /** CONS-R5: Ctrl/Cmd+A, Delete and F2 inside the list (see listShortcuts.ts). */
  onSelectAllKey?: () => void;
  onDeleteKey?: () => void;
  onRenameKey?: () => void;
}

export function FileList({
  items,
  scrollSelector,
  active = true,
  restoreScrollTop,
  selectedIds,
  viewMode,
  scopeKey,
  labels,
  onSelect,
  onClearSelection,
  onOpen,
  onTailFocus,
  onContext,
  rowActions,
  thumbnailUrls,
  onThumbnailError,
  onThumbnailLoad,
  restoringIds,
  onVisibleEntriesChange,
  collectionMemberships,
  onItemDragStart,
  suppressArrivalFade = false,
  onSelectAllKey,
  onDeleteKey,
  onRenameKey,
}: FileListProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const handleClearKey = useBlankClickClear(containerRef, onClearSelection, active && selectedIds.length > 0);
  const listBodyRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<Animation | null>(null);
  const prevViewModeRef = useRef<CollectionViewMode>(viewMode);
  const prevMotionScopeKeyRef = useRef<string | undefined>(scopeKey);
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());
  const refCallbacksRef = useRef<Map<string, (el: HTMLElement | null) => void>>(new Map());
  const focusedIdRef = useRef<string | null>(null);
  // UI-36(c): one roving Tab stop per list; arrows move the active row.
  const [activeId, setActiveId] = useState<string | null>(null);
  const pendingFocusIdRef = useRef<string | null>(null);
  const paintedIdsRef = useRef<Set<string>>(new Set());
  const prevItemsMetaRef = useRef<{ len: number; firstId: string | null; lastId: string | null }>({
    len: 0,
    firstId: null,
    lastId: null,
  });
  const mountedSnapshotsRef = useRef<Map<string, { node: HTMLElement; rect: DOMRect }>>(new Map());
  const prevScopeKeyRef = useRef<string | undefined>(scopeKey);
  const prevSnapshotViewModeRef = useRef<CollectionViewMode>(viewMode);
  const exitTimersRef = useRef<Set<number>>(new Set());
  const exitGhostsRef = useRef<Set<HTMLElement>>(new Set());
  const firstContentPaintedRef = useRef(false);

  const clearExitGhosts = useCallback(() => {
    for (const ghost of exitGhostsRef.current) {
      ghost.remove();
    }
    exitGhostsRef.current.clear();
    for (const timer of exitTimersRef.current) {
      window.clearTimeout(timer);
    }
    exitTimersRef.current.clear();
  }, []);
  // FE-PERF-01: folder preview thumbs are resolved per folder and reused while
  // the preview children + URLs are unchanged, so FileCard's memo survives
  // unrelated FileList renders and URL batches for other entries.
  const previewThumbCacheRef = useRef(
    new Map<string, {
      source: readonly CollectionPreviewChild[];
      urls: (string | undefined)[];
      thumbs: { id: string; url: string }[];
    }>(),
  );

  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;
  const onOpenRef = useRef(onOpen);
  onOpenRef.current = onOpen;
  const itemsRef = useRef(items);
  itemsRef.current = items;

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  // BRW-B22a: once anything is selected, every row's check control shows (selection mode).
  const selectionMode = selectedIds.length > 0;
  const entryLookup = useMemo(() => buildEntryLookup(items), [items]);
  const entryLookupRef = useRef(entryLookup);
  entryLookupRef.current = entryLookup;

  const {
    startIndex,
    endIndex,
    spacerStyle,
    setWindowState,
    getListElement,
    getScrollContainer,
  } = useVirtualRows({
    itemCount: items.length,
    scrollSelector,
    active,
    restoreScrollTop,
    viewMode,
    containerRef,
    listBodyRef,
  });

  // Start view-switch entrance before first paint to avoid a 1-frame full-opacity flash.
  useLayoutEffect(() => {
    const scopeChanged = prevMotionScopeKeyRef.current !== scopeKey;
    const viewChanged = prevViewModeRef.current !== viewMode;
    prevMotionScopeKeyRef.current = scopeKey;
    if (!viewChanged) {
      return;
    }
    prevViewModeRef.current = viewMode;
    // UI-R68c: a view-mode change that arrives with a page/folder change is part
    // of the horizontal navigation, so the vertical view-switch motion must not stack on it.
    if (scopeChanged) {
      return;
    }
    runInterruptibleAnimation(
      containerRef.current,
      animRef,
      VIEW_SWITCH_KEYFRAMES,
      VIEW_SWITCH_REDUCED_KEYFRAMES,
      VIEW_SWITCH_OPTIONS,
    );
  }, [scopeKey, viewMode]);

  useEffect(() => {
    clearExitGhosts();
  }, [active, clearExitGhosts, scopeKey, viewMode]);

  useEffect(() => {
    return () => {
      animRef.current?.cancel();
      clearExitGhosts();
    };
  }, [clearExitGhosts]);

  useLayoutEffect(() => {
    if (pendingFocusIdRef.current) {
      const targetEl = itemRefs.current.get(pendingFocusIdRef.current);
      if (targetEl) {
        pendingFocusIdRef.current = null;
        targetEl.focus({ preventScroll: true });
      }
      return;
    }
    const focusedId = focusedIdRef.current;
    if (!focusedId || !entryLookupRef.current.has(focusedId)) return;
    const active = document.activeElement;
    // CON-R-3 (CONS-R5): a focused row scrolled out of the virtual window drops DOM focus to
    // <body>/the list container while the anchor id is kept. When that row is recycled back in,
    // return focus to it so arrow keys continue from the same row; while it is still out of the
    // window keep focus on the container (preserving the anchor). Never steal focus from a real
    // control the user moved to (menus, dialogs, inputs).
    if (active === document.body || active === containerRef.current || active === getListElement()) {
      const rowEl = itemRefs.current.get(focusedId);
      if (rowEl) rowEl.focus({ preventScroll: true });
      else getListElement()?.focus({ preventScroll: true });
    }
  }, [endIndex, getListElement, items, selectedIds, startIndex]);

  useLayoutEffect(() => {
    const scopeChanged = prevScopeKeyRef.current !== scopeKey;
    const snapshotViewChanged = prevSnapshotViewModeRef.current !== viewMode;
    const scopeOrViewChanged = scopeChanged || snapshotViewChanged;
    if (scopeOrViewChanged) {
      prevScopeKeyRef.current = scopeKey;
      prevSnapshotViewModeRef.current = viewMode;
      // UI-R68c: a page/folder or view change must not clone the previous view's
      // cards as fixed exit ghosts; only in-place deletions keep that motion.
      clearExitGhosts();
      mountedSnapshotsRef.current = new Map();
      paintedIdsRef.current.clear();
    }
    if (!isReducedMotionActive()) {
      if (!scopeOrViewChanged) {
        // FX-BUG-1: a kept-alive list hidden by a page switch must not paint exit ghosts over the new page.
        let listVisible = Boolean(containerRef.current?.isConnected);
        for (let node = containerRef.current as HTMLElement | null; node && listVisible; node = node.parentElement) {
          if (getComputedStyle(node).display === "none") listVisible = false;
        }
        for (const [id, snapshot] of listVisible ? mountedSnapshotsRef.current : new Map<string, never>()) {
          if (entryLookup.has(id)) continue;
          // A hidden/zero-width virtual window can leave a stale 0x0 measurement.
          // Cloning that card with fixed left/top 0 still adds its CSS padding and
          // border, which paints the selection check at the viewport origin.
          if (snapshot.rect.width <= 0 || snapshot.rect.height <= 0) continue;
          const ghost = snapshot.node.cloneNode(true) as HTMLElement;
          ghost.setAttribute("aria-hidden", "true");
          ghost.classList.add("mp-row-exit");
          Object.assign(ghost.style, {
            position: "fixed", pointerEvents: "none", margin: "0", zIndex: "1",
            left: `${snapshot.rect.left}px`, top: `${snapshot.rect.top}px`,
            width: `${snapshot.rect.width}px`, height: `${snapshot.rect.height}px`,
          });
          document.body.append(ghost);
          exitGhostsRef.current.add(ghost);
          const timer = window.setTimeout(() => {
            ghost.remove();
            exitGhostsRef.current.delete(ghost);
            exitTimersRef.current.delete(timer);
          }, 180);
          exitTimersRef.current.add(timer);
        }
      }
      if (!firstContentPaintedRef.current && items.length > 0) {
        if (!suppressArrivalFade) {
          containerRef.current?.animate?.([{ opacity: 0 }, { opacity: 1 }], {
            duration: DURATION.fast, easing: EASE.reduced,
          });
        }
        firstContentPaintedRef.current = true;
      } else if (!suppressArrivalFade) {
        for (const [id, node] of itemRefs.current) {
          if (!paintedIdsRef.current.has(id)) {
            node.animate?.([{ opacity: 0 }, { opacity: 1 }], {
              duration: DURATION.reduced, easing: EASE.reduced,
            });
          }
        }
      }
    }
    const previous = prevItemsMetaRef.current;
    if (items.length === 0) {
      paintedIdsRef.current.clear();
      prevItemsMetaRef.current = { len: 0, firstId: null, lastId: null };
    } else if (
      previous.len > 0
      && items.length > previous.len
      && items[0]?.id === previous.firstId
      && items[previous.len - 1]?.id === previous.lastId
    ) {
      for (let i = previous.len; i < items.length; i++) paintedIdsRef.current.add(items[i]!.id);
      prevItemsMetaRef.current = {
        len: items.length,
        firstId: items[0]!.id,
        lastId: items[items.length - 1]!.id,
      };
    } else {
      paintedIdsRef.current.clear();
      for (const item of items) paintedIdsRef.current.add(item.id);
      prevItemsMetaRef.current = {
        len: items.length,
        firstId: items[0]?.id ?? null,
        lastId: items[items.length - 1]?.id ?? null,
      };
    }
    mountedSnapshotsRef.current = new Map(
      [...itemRefs.current].map(([id, node]) => [id, { node, rect: node.getBoundingClientRect() }]),
    );
  }, [items, entryLookup, suppressArrivalFade, scopeKey, viewMode, clearExitGhosts]);

  const focusEntryByIndex = useCallback(
    (targetIndex: number) => {
      const currentItems = itemsRef.current;
      const target = currentItems[targetIndex];
      if (!target) return;

      focusedIdRef.current = target.id;
      setActiveId(target.id);
      const listEl = getListElement();
      const scrollContainer = getScrollContainer();
      const metrics = readLayoutMetrics(viewMode, containerRef.current, listEl);
      const stride = metrics.rowHeight + metrics.rowGap;
      const targetRow = Math.floor(targetIndex / metrics.columns);
      const rowTop = targetRow * stride;
      const rowBottom = rowTop + metrics.rowHeight;

      if (scrollContainer && scrollContainer.clientHeight > 0) {
        const bounds = computeViewportBounds(scrollContainer, listEl);
        if (rowTop < bounds.top) {
          scrollContainer.scrollTop = Math.max(0, scrollContainer.scrollTop + (rowTop - bounds.top));
        } else if (rowBottom > bounds.bottom) {
          scrollContainer.scrollTop = Math.max(
            0,
            scrollContainer.scrollTop + (rowBottom - bounds.bottom),
          );
        }
      }

      const mountedEl = itemRefs.current.get(target.id);
      if (mountedEl) {
        mountedEl.focus({ preventScroll: true });
        return;
      }

      pendingFocusIdRef.current = target.id;
      const totalRows = Math.ceil(currentItems.length / metrics.columns);
      const overscan = viewMode === "grid" ? GRID_OVERSCAN_ROWS : LIST_OVERSCAN_ROWS;
      const bounds = computeViewportBounds(scrollContainer, listEl);
      const visibleRows = Math.max(1, Math.ceil(bounds.height / stride));
      const nextStart = Math.max(0, targetRow - overscan);
      const nextEnd = Math.min(totalRows - 1, targetRow + visibleRows + overscan);
      setWindowState({
        startRow: nextStart,
        endRow: nextEnd,
        ...metrics,
      });
    },
    [getListElement, getScrollContainer, setWindowState, viewMode],
  );

  const stableOnSelect = useCallback((entryId: string, modifiers: { additive: boolean; range: boolean }) => {
    onSelectRef.current(entryId, modifiers);
  }, []);

  const stableOnOpen = useCallback((entry: CollectionEntry) => {
    onOpenRef.current(entry);
  }, []);

  // FE-PERF-01: one ref-stable wrapper (not a closure per row) so a page that
  // recreates its drag handler on every render still leaves row memos intact.
  const onItemDragStartRef = useRef(onItemDragStart);
  onItemDragStartRef.current = onItemDragStart;
  const stableOnItemDragStart = useCallback((event: React.DragEvent, entryId: string) => {
    onItemDragStartRef.current?.(event, entryId);
  }, []);

  const handleArrowNav = useCallback(
    (currentId: string, direction: "next" | "prev", extendRange = false) => {
      const found = entryLookupRef.current.get(currentId);
      const currentItems = itemsRef.current;
      if (!found || currentItems.length === 0) {
        return;
      }
      const targetIndex =
        direction === "next"
          ? Math.min(currentItems.length - 1, found.index + 1)
          : Math.max(0, found.index - 1);
      const targetItem = currentItems[targetIndex];
      focusEntryByIndex(targetIndex);
      if (extendRange && targetItem) {
        stableOnSelect(targetItem.id, { additive: false, range: true });
      }
    },
    [focusEntryByIndex, stableOnSelect],
  );

  const getItemRef = useCallback((id: string) => {
    let cb = refCallbacksRef.current.get(id);
    if (!cb) {
      let currentEl: HTMLElement | null = null;
      cb = (el: HTMLElement | null) => {
        if (el) {
          currentEl = el;
          itemRefs.current.set(id, el);
        } else if (currentEl && itemRefs.current.get(id) === currentEl) {
          currentEl = null;
          itemRefs.current.delete(id);
        }
      };
      refCallbacksRef.current.set(id, cb);
    }
    return cb;
  }, []);

  useEffect(() => {
    for (const id of refCallbacksRef.current.keys()) {
      if (!entryLookup.has(id)) {
        refCallbacksRef.current.delete(id);
      }
    }
  }, [entryLookup]);

  const collectionEvents = createCollectionEvents({
    viewMode,
    itemsRef,
    entryLookupRef,
    focusedIdRef,
    focusEntryByIndex,
    handleArrowNav,
    stableOnOpen,
    stableOnSelect,
    onTailFocus,
    onContext,
  });

  const visibleItems = useMemo(
    () => (endIndex >= startIndex ? items.slice(startIndex, endIndex + 1) : []),
    [endIndex, items, startIndex],
  );
  // The Tab stop is always a rendered entry: scrolled away, the active one would leave the list without any.
  const rovingId = (visibleItems.find((entry) => entry.id === activeId) ?? visibleItems[0])?.id ?? null;

  const getPreviewThumbs = (entry: CollectionEntry): { id: string; url: string }[] | undefined => {
    if (entry.kind !== "folder" || !entry.previewChildren) return undefined;
    const children = entry.previewChildren.slice(0, 3);
    const urls = children.map((child) => thumbnailUrls?.get(child.id));
    const cached = previewThumbCacheRef.current.get(entry.id);
    if (
      cached
      && cached.source === entry.previewChildren
      && cached.urls.length === urls.length
      && cached.urls.every((url, index) => url === urls[index])
    ) {
      return cached.thumbs;
    }
    const thumbs: { id: string; url: string }[] = [];
    for (let index = 0; index < children.length; index += 1) {
      const url = urls[index];
      if (url) thumbs.push({ id: children[index]!.id, url });
    }
    previewThumbCacheRef.current.set(entry.id, { source: entry.previewChildren, urls, thumbs });
    return thumbs;
  };

  useEffect(() => {
    const liveIds = new Set(items.map((item) => item.id));
    for (const id of previewThumbCacheRef.current.keys()) {
      if (!liveIds.has(id)) previewThumbCacheRef.current.delete(id);
    }
  }, [items]);

  useEffect(() => {
    if (!active) return;
    onVisibleEntriesChange?.(visibleItems);
  }, [active, onVisibleEntriesChange, visibleItems]);

  if (viewMode === "grid") {
    return (
      <div
        key="grid"
        ref={containerRef}
        className={`mp-file-grid mp-file-content-motion${selectionMode ? " mp-selecting" : ""}`}
        style={spacerStyle}
        tabIndex={-1}
        {...collectionEvents}
        onFocus={(event) => {
          collectionEvents.onFocus(event);
          const id = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]")?.dataset.entryId;
          if (id) setActiveId(id);
        }}
        onKeyDown={(event) => {
          if (handleListShortcut(event, { onSelectAll: onSelectAllKey, onDelete: onDeleteKey, onRename: onRenameKey })) return;
          collectionEvents.onKeyDown(event); handleClearKey(event);
        }}
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {visibleItems.map((entry, offset) => {
          const primaryMeta = entry.kind === "folder" ? labels.folderKindLabel : entry.sizeLabel;
          return (
            <FileCard
              key={entry.id}
              entry={entry}
              collectionMembership={collectionMemberships?.get(entry.id)}
              selected={selectedSet.has(entry.id)}
              metaText={[primaryMeta, entry.modifiedLabel, entry.secondaryLabel]
                .filter(Boolean)
                .join("  ·  ")}
              starredLabel={labels.starredLabel} selectItemLabel={labels.selectItemLabel} pinnedLabel={labels.pinnedLabel} pinnedStarredLabel={labels.pinnedStarredLabel}
              thumbnailUrl={thumbnailUrls?.get(entry.id)}
              previewThumbs={getPreviewThumbs(entry)}
              onThumbnailError={onThumbnailError}
              onThumbnailLoad={onThumbnailLoad}
              ariaPosInSet={startIndex + offset + 1}
              ariaSetSize={items.length}
              onSelect={stableOnSelect}
              onOpen={stableOnOpen}
              onArrowNav={handleArrowNav}
              itemRef={getItemRef(entry.id)}
              tabStop={rovingId === entry.id}
              restoring={restoringIds?.has(entry.id)}
              onItemDragStart={onItemDragStart ? stableOnItemDragStart : undefined}
            />
          );
        })}
      </div>
    );
  }

  return (
    <div key="list" ref={containerRef} className={`mp-list-panel mp-glass-panel mp-file-content-motion${labels.colAddedAt ? " mp-list-panel--with-added-at" : ""}${selectionMode ? " mp-selecting" : ""}`}>
      <div
        className={rowActions ? "mp-list-header mp-list-header--with-actions" : "mp-list-header"}
        aria-hidden="true"
      >
        <span>{labels.colName}</span>
        <span className="mp-list-size">{labels.colSize}</span>
        <span>{labels.colModified}</span>
        {labels.colAddedAt ? <span>{labels.colAddedAt}</span> : null}
        {rowActions ? <span className="mp-list-header-actions" /> : null}
      </div>
      <div
        ref={listBodyRef}
        style={spacerStyle}
        tabIndex={-1}
        {...collectionEvents}
        onFocus={(event) => {
          collectionEvents.onFocus(event);
          const id = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]")?.dataset.entryId;
          if (id) setActiveId(id);
        }}
        onKeyDown={(event) => {
          if (handleListShortcut(event, { onSelectAll: onSelectAllKey, onDelete: onDeleteKey, onRename: onRenameKey })) return;
          collectionEvents.onKeyDown(event); handleClearKey(event);
        }}
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {visibleItems.map((entry, offset) => {
          return (
          <FileRow
            key={entry.id}
            entry={entry}
            collectionMembership={collectionMemberships?.get(entry.id)}
            selected={selectedSet.has(entry.id)}
            starredLabel={labels.starredLabel} selectItemLabel={labels.selectItemLabel} pinnedLabel={labels.pinnedLabel}
            thumbnailUrl={thumbnailUrls?.get(entry.id)}
            onThumbnailError={onThumbnailError}
            onThumbnailLoad={onThumbnailLoad}
            ariaPosInSet={startIndex + offset + 1}
            ariaSetSize={items.length}
            onSelect={stableOnSelect}
            onOpen={stableOnOpen}
            onArrowNav={handleArrowNav}
            itemRef={getItemRef(entry.id)}
            tabStop={rovingId === entry.id}
            actions={rowActions?.(entry)}
            restoring={restoringIds?.has(entry.id)}
            onItemDragStart={onItemDragStart ? stableOnItemDragStart : undefined}
          />
          );
        })}
      </div>
    </div>
  );
}
