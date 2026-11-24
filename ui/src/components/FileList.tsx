import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { FileCard, type CollectionEntry } from "./FileCard";
import { FileRow } from "./FileRow";
import type { CollectionViewMode } from "./ContentHeader";
import { runInterruptibleAnimation, SPRING_BOUNCY_EASING } from "./motion";

const GRID_CARD_HEIGHT = 192;
const GRID_GAP = 20;
const LIST_ROW_HEIGHT_DESKTOP = 56;
const LIST_ROW_HEIGHT_COMPACT = 40;
const GRID_OVERSCAN_ROWS = 3;
const LIST_OVERSCAN_ROWS = 5;
const DEFAULT_VIEWPORT_HEIGHT = 800;

interface LayoutMetrics {
  columns: number;
  rowHeight: number;
  rowGap: number;
}

interface VirtualWindow {
  startRow: number;
  endRow: number;
  columns: number;
  rowHeight: number;
  rowGap: number;
}

function getFallbackGridColumns(): number {
  if (typeof window === "undefined") return 4;
  if (window.innerWidth <= 720) return 2;
  if (window.innerWidth <= 1120) return 3;
  return 4;
}

function getFallbackListRowHeight(): number {
  if (typeof window === "undefined") return LIST_ROW_HEIGHT_DESKTOP;
  return window.innerWidth < 900 ? LIST_ROW_HEIGHT_COMPACT : LIST_ROW_HEIGHT_DESKTOP;
}

function readLayoutMetrics(
  viewMode: CollectionViewMode,
  containerEl: HTMLElement | null,
  listEl: HTMLElement | null,
): LayoutMetrics {
  if (viewMode === "grid") {
    let columns = getFallbackGridColumns();
    let rowGap = GRID_GAP;
    if (listEl && typeof window !== "undefined") {
      const style = window.getComputedStyle(listEl);
      const templateCols = style.gridTemplateColumns;
      if (templateCols && templateCols !== "none") {
        const count = templateCols.trim().split(/\s+/).length;
        if (count > 0) columns = count;
      }
      const parsedGap = Number.parseFloat(style.rowGap);
      if (Number.isFinite(parsedGap) && parsedGap >= 0) {
        rowGap = parsedGap;
      }
    }
    return { columns, rowHeight: GRID_CARD_HEIGHT, rowGap };
  }

  let rowHeight = getFallbackListRowHeight();
  if (containerEl && typeof window !== "undefined") {
    const parsed = Number.parseFloat(
      window.getComputedStyle(containerEl).getPropertyValue("--list-row-height"),
    );
    if (Number.isFinite(parsed) && parsed > 0) {
      rowHeight = parsed;
    }
  }
  return { columns: 1, rowHeight, rowGap: 0 };
}

function computeViewportBounds(
  scrollContainer: HTMLElement | null,
  listEl: HTMLElement | null,
): { top: number; bottom: number; height: number } {
  if (scrollContainer && scrollContainer.clientHeight > 0 && listEl) {
    const scrollRect = scrollContainer.getBoundingClientRect();
    const listRect = listEl.getBoundingClientRect();
    if (scrollRect.height > 0) {
      const offsetTop = scrollRect.top - listRect.top;
      return {
        top: Math.max(0, offsetTop),
        bottom: Math.max(0, offsetTop + scrollContainer.clientHeight),
        height: scrollContainer.clientHeight,
      };
    }
    const top = Math.max(0, scrollContainer.scrollTop);
    return {
      top,
      bottom: top + scrollContainer.clientHeight,
      height: scrollContainer.clientHeight,
    };
  }
  const top = Math.max(0, scrollContainer?.scrollTop ?? 0);
  return {
    top,
    bottom: top + DEFAULT_VIEWPORT_HEIGHT,
    height: DEFAULT_VIEWPORT_HEIGHT,
  };
}

function computeVirtualWindow(
  itemCount: number,
  viewMode: CollectionViewMode,
  containerEl: HTMLElement | null,
  listEl: HTMLElement | null,
  scrollContainer: HTMLElement | null,
): VirtualWindow {
  const metrics = readLayoutMetrics(viewMode, containerEl, listEl);
  const totalRows = Math.ceil(itemCount / metrics.columns);
  if (totalRows === 0) {
    return { startRow: 0, endRow: -1, ...metrics };
  }
  const stride = metrics.rowHeight + metrics.rowGap;
  const overscan = viewMode === "grid" ? GRID_OVERSCAN_ROWS : LIST_OVERSCAN_ROWS;
  const bounds = computeViewportBounds(scrollContainer, listEl);
  const visibleStart = Math.max(0, Math.floor(bounds.top / stride));
  const visibleEnd = Math.min(totalRows - 1, Math.floor(Math.max(0, bounds.bottom - 1) / stride));
  return {
    startRow: Math.max(0, visibleStart - overscan),
    endRow: Math.min(totalRows - 1, visibleEnd + overscan),
    ...metrics,
  };
}

export interface FileListLabels {
  collectionAriaLabel: string;
  colName: string;
  colSize: string;
  colModified: string;
  folderKindLabel: string;
  starredLabel: string;
}

export interface FileListProps {
  items: readonly CollectionEntry[];
  selectedIds: readonly string[];
  viewMode: CollectionViewMode;
  labels: FileListLabels;
  onSelect: (entryId: string, additive: boolean) => void;
  onOpen: (entry: CollectionEntry) => void;
  onTailFocus?: () => void;
  onContext?: (entry: CollectionEntry, anchor: HTMLElement, x: number, y: number) => void;
  onBlankContext?: (anchor: HTMLElement, x: number, y: number) => void;
  /** Trailing per-row actions for list view (e.g. trash restore/permanent delete). */
  rowActions?: (entry: CollectionEntry) => ReactNode;
}

export function FileList({
  items,
  selectedIds,
  viewMode,
  labels,
  onSelect,
  onOpen,
  onTailFocus,
  onContext,
  onBlankContext,
  rowActions,
}: FileListProps) {
  const containerRef = useRef<HTMLDivElement>(null);
  const listBodyRef = useRef<HTMLDivElement>(null);
  const animRef = useRef<Animation | null>(null);
  const prevViewModeRef = useRef<CollectionViewMode>(viewMode);
  const itemRefs = useRef<Map<string, HTMLElement>>(new Map());
  const refCallbacksRef = useRef<Map<string, (el: HTMLElement | null) => void>>(new Map());
  const focusedIdRef = useRef<string | null>(null);
  const pendingFocusIdRef = useRef<string | null>(null);

  const onSelectRef = useRef(onSelect);
  onSelectRef.current = onSelect;
  const onOpenRef = useRef(onOpen);
  onOpenRef.current = onOpen;
  const itemsRef = useRef(items);
  itemsRef.current = items;

  const selectedSet = useMemo(() => new Set(selectedIds), [selectedIds]);
  const entryLookup = useMemo(() => {
    const map = new Map<string, { entry: CollectionEntry; index: number }>();
    for (let i = 0; i < items.length; i += 1) {
      map.set(items[i]!.id, { entry: items[i]!, index: i });
    }
    return map;
  }, [items]);
  const entryLookupRef = useRef(entryLookup);
  entryLookupRef.current = entryLookup;

  const [windowState, setWindowState] = useState<VirtualWindow>(() =>
    computeVirtualWindow(items.length, viewMode, null, null, null),
  );
  const windowStateRef = useRef(windowState);
  windowStateRef.current = windowState;

  const getListElement = useCallback(
    () => (viewMode === "grid" ? containerRef.current : listBodyRef.current),
    [viewMode],
  );

  const getScrollContainer = useCallback(() => {
    return containerRef.current?.closest<HTMLElement>(".mp-content-scroll") ?? null;
  }, []);

  const syncWindow = useCallback(() => {
    const listEl = getListElement();
    const scrollContainer = getScrollContainer();
    const next = computeVirtualWindow(
      itemsRef.current.length,
      viewMode,
      containerRef.current,
      listEl,
      scrollContainer,
    );
    setWindowState((prev) =>
      prev.startRow === next.startRow
      && prev.endRow === next.endRow
      && prev.columns === next.columns
      && prev.rowHeight === next.rowHeight
      && prev.rowGap === next.rowGap
        ? prev
        : next,
    );
  }, [getListElement, getScrollContainer, viewMode]);

  useLayoutEffect(() => {
    syncWindow();
  }, [items.length, viewMode, syncWindow]);

  useEffect(() => {
    const scrollContainer = getScrollContainer();
    const listEl = getListElement();
    const onScrollOrResize = () => syncWindow();
    scrollContainer?.addEventListener("scroll", onScrollOrResize, { passive: true });
    window.addEventListener("resize", onScrollOrResize);
    const resizeObserver =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(onScrollOrResize);
    if (scrollContainer) resizeObserver?.observe(scrollContainer);
    if (listEl) resizeObserver?.observe(listEl);
    return () => {
      scrollContainer?.removeEventListener("scroll", onScrollOrResize);
      window.removeEventListener("resize", onScrollOrResize);
      resizeObserver?.disconnect();
    };
  }, [getListElement, getScrollContainer, syncWindow]);

  useEffect(() => {
    if (prevViewModeRef.current === viewMode) {
      return;
    }
    prevViewModeRef.current = viewMode;
    runInterruptibleAnimation(
      containerRef.current,
      animRef,
      [
        { opacity: 0.72, transform: "translateY(8px) scale(0.99)" },
        { opacity: 1, transform: "translateY(0) scale(1)" },
      ],
      [{ opacity: 0.78 }, { opacity: 1 }],
      { duration: 320, easing: SPRING_BOUNCY_EASING },
    );
  }, [viewMode]);

  useEffect(() => {
    return () => {
      animRef.current?.cancel();
    };
  }, []);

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
    if (
      focusedId
      && !itemRefs.current.has(focusedId)
      && entryLookupRef.current.has(focusedId)
      && document.activeElement === document.body
    ) {
      getListElement()?.focus({ preventScroll: true });
    }
  });

  const focusEntryByIndex = useCallback(
    (targetIndex: number) => {
      const currentItems = itemsRef.current;
      const target = currentItems[targetIndex];
      if (!target) return;

      focusedIdRef.current = target.id;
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
    [getListElement, getScrollContainer, viewMode],
  );

  const stableOnSelect = useCallback((entryId: string, additive: boolean) => {
    onSelectRef.current(entryId, additive);
  }, []);

  const stableOnOpen = useCallback((entry: CollectionEntry) => {
    onOpenRef.current(entry);
  }, []);

  const handleArrowNav = useCallback(
    (currentId: string, direction: "next" | "prev") => {
      const found = entryLookupRef.current.get(currentId);
      const currentItems = itemsRef.current;
      if (!found || currentItems.length === 0) {
        return;
      }
      const targetIndex =
        direction === "next"
          ? Math.min(currentItems.length - 1, found.index + 1)
          : Math.max(0, found.index - 1);
      focusEntryByIndex(targetIndex);
    },
    [focusEntryByIndex],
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

  const collectionEvents = {
    onFocus: (event: React.FocusEvent<HTMLDivElement>) => {
      const id = (event.target as HTMLElement).dataset.entryId;
      if (!id) return;
      focusedIdRef.current = id;
      const found = entryLookupRef.current.get(id);
      if (found && found.index >= Math.max(0, itemsRef.current.length - 4)) {
        onTailFocus?.();
      }
    },
    onBlur: (event: React.FocusEvent<HTMLDivElement>) => {
      const nextTarget = event.relatedTarget;
      if (nextTarget instanceof Node && !event.currentTarget.contains(nextTarget)) {
        focusedIdRef.current = null;
      }
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLDivElement>) => {
      const currentItems = itemsRef.current;
      if (event.key === "End" || event.key === "Home") {
        event.preventDefault();
        if (currentItems.length > 0) {
          focusEntryByIndex(event.key === "End" ? currentItems.length - 1 : 0);
        }
        if (event.key === "End") onTailFocus?.();
      } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
        const anchor = event.target as HTMLElement;
        const entry = entryLookupRef.current.get(anchor.dataset.entryId ?? "")?.entry;
        if (!entry || !onContext) return;
        event.preventDefault();
        const bounds = anchor.getBoundingClientRect();
        onContext(entry, anchor, bounds.left + 8, bounds.top + 8);
      } else if (event.target === event.currentTarget && focusedIdRef.current) {
        const focusedId = focusedIdRef.current;
        const found = entryLookupRef.current.get(focusedId);
        if (!found) return;
        if (event.key === "ArrowDown" || (viewMode === "grid" && event.key === "ArrowRight")) {
          event.preventDefault();
          handleArrowNav(focusedId, "next");
        } else if (event.key === "ArrowUp" || (viewMode === "grid" && event.key === "ArrowLeft")) {
          event.preventDefault();
          handleArrowNav(focusedId, "prev");
        } else if (event.key === "Enter") {
          event.preventDefault();
          stableOnOpen(found.entry);
        } else if (event.key === " ") {
          event.preventDefault();
          stableOnSelect(focusedId, true);
        }
      }
    },
    onContextMenu: (event: React.MouseEvent<HTMLDivElement>) => {
      const anchor = (event.target as HTMLElement).closest<HTMLElement>("[data-entry-id]");
      const entry = anchor?.dataset.entryId
        ? entryLookupRef.current.get(anchor.dataset.entryId)?.entry
        : undefined;
      event.preventDefault();
      if (entry && anchor) {
        onContext?.(entry, anchor, event.clientX, event.clientY);
      } else {
        onBlankContext?.(event.currentTarget as HTMLElement, event.clientX, event.clientY);
      }
    },
  };

  const totalRows = Math.ceil(items.length / windowState.columns);
  const stride = windowState.rowHeight + windowState.rowGap;
  const clampedStartRow = Math.min(windowState.startRow, Math.max(0, totalRows - 1));
  const clampedEndRow = totalRows === 0 ? -1 : Math.min(windowState.endRow, totalRows - 1);
  const startIndex = totalRows === 0 ? 0 : clampedStartRow * windowState.columns;
  const endIndex =
    totalRows === 0 ? -1 : Math.min(items.length - 1, (clampedEndRow + 1) * windowState.columns - 1);
  const paddingTop = totalRows === 0 ? 0 : clampedStartRow * stride;
  const paddingBottom =
    totalRows === 0 ? 0 : Math.max(0, (totalRows - 1 - clampedEndRow) * stride);
  const visibleItems = endIndex >= startIndex ? items.slice(startIndex, endIndex + 1) : [];
  const spacerStyle =
    paddingTop > 0 || paddingBottom > 0 ? { paddingTop, paddingBottom } : undefined;

  if (viewMode === "grid") {
    return (
      <div
        ref={containerRef}
        className="mp-file-grid"
        style={spacerStyle}
        tabIndex={-1}
        {...collectionEvents}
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
              selected={selectedSet.has(entry.id)}
              metaText={[primaryMeta, entry.modifiedLabel, entry.secondaryLabel]
                .filter(Boolean)
                .join("  ·  ")}
              starredLabel={labels.starredLabel}
              ariaPosInSet={startIndex + offset + 1}
              ariaSetSize={items.length}
              onSelect={stableOnSelect}
              onOpen={stableOnOpen}
              onArrowNav={handleArrowNav}
              itemRef={getItemRef(entry.id)}
            />
          );
        })}
      </div>
    );
  }

  return (
    <div ref={containerRef} className="mp-list-panel mp-glass-panel">
      <div
        className={rowActions ? "mp-list-header mp-list-header--with-actions" : "mp-list-header"}
        aria-hidden="true"
      >
        <span>{labels.colName}</span>
        <span className="mp-list-size">{labels.colSize}</span>
        <span>{labels.colModified}</span>
        {rowActions ? <span className="mp-list-header-actions" /> : null}
      </div>
      <div
        ref={listBodyRef}
        style={spacerStyle}
        tabIndex={-1}
        {...collectionEvents}
        role="listbox"
        aria-multiselectable="true"
        aria-label={labels.collectionAriaLabel}
      >
        {visibleItems.map((entry, offset) => (
          <FileRow
            key={entry.id}
            entry={entry}
            selected={selectedSet.has(entry.id)}
            starredLabel={labels.starredLabel}
            ariaPosInSet={startIndex + offset + 1}
            ariaSetSize={items.length}
            onSelect={stableOnSelect}
            onOpen={stableOnOpen}
            onArrowNav={handleArrowNav}
            itemRef={getItemRef(entry.id)}
            actions={rowActions?.(entry)}
          />
        ))}
      </div>
    </div>
  );
}
