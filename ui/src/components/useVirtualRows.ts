import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type RefObject,
} from "react";
import type { CollectionViewMode } from "./ContentHeader";

export const GRID_CARD_HEIGHT = 192;
export const GRID_GAP = 20;
export const LIST_ROW_HEIGHT_DESKTOP = 56;
export const LIST_ROW_HEIGHT_COMPACT = 40;
export const GRID_OVERSCAN_ROWS = 2;
export const LIST_OVERSCAN_ROWS = 2;
const DEFAULT_VIEWPORT_HEIGHT = 800;

export interface LayoutMetrics {
  columns: number;
  rowHeight: number;
  rowGap: number;
}

export interface VirtualWindow {
  startRow: number;
  endRow: number;
  columns: number;
  rowHeight: number;
  rowGap: number;
  visibleStartRow?: number;
  visibleEndRow?: number;
}

interface MeasuredWindow extends VirtualWindow {
  visibleStartRow: number;
  visibleEndRow: number;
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

export function readLayoutMetrics(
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

export function computeViewportBounds(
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

export function computeVirtualWindow(
  itemCount: number,
  viewMode: CollectionViewMode,
  containerEl: HTMLElement | null,
  listEl: HTMLElement | null,
  scrollContainer: HTMLElement | null,
  options?: { rowHeight?: number; overscanViewport?: boolean; metrics?: LayoutMetrics },
): MeasuredWindow {
  // FE-PERF-03: callers that already measured the layout pass the cached metrics
  // so a scroll frame never pays for window.getComputedStyle.
  const metrics = options?.metrics
    ? { ...options.metrics }
    : readLayoutMetrics(viewMode, containerEl, listEl);
  if (options?.rowHeight) metrics.rowHeight = options.rowHeight;
  const totalRows = Math.ceil(itemCount / metrics.columns);
  if (totalRows === 0) {
    return { startRow: 0, endRow: -1, visibleStartRow: 0, visibleEndRow: -1, ...metrics };
  }
  const stride = metrics.rowHeight + metrics.rowGap;
  const bounds = computeViewportBounds(scrollContainer, listEl);
  const totalHeight = Math.max(0, totalRows * stride - metrics.rowGap);
  const maxTop = Math.max(0, totalHeight - bounds.height);
  const effectiveTop = Math.min(bounds.top, maxTop);
  const effectiveBottom = Math.min(totalHeight, effectiveTop + bounds.height);
  const overscan = options?.overscanViewport ? Math.ceil(bounds.height / stride) : viewMode === "grid" ? GRID_OVERSCAN_ROWS : LIST_OVERSCAN_ROWS;
  const visibleStart = Math.max(0, Math.floor(effectiveTop / stride));
  const lastRow = Math.min(totalRows - 1, Math.floor(Math.max(0, effectiveBottom - 1) / stride));
  // UI-81 / UI-84: what stands above the list hides rows, but they stay rendered: nothing measures again when it goes.
  const shownBottom = bounds.top > maxTop ? effectiveBottom : Math.min(totalHeight, bounds.bottom);
  const visibleEnd = shownBottom <= 0 ? -1 : Math.min(lastRow, Math.floor(Math.max(0, shownBottom - 1) / stride));
  return {
    startRow: Math.max(0, visibleStart - overscan),
    endRow: Math.min(totalRows - 1, lastRow + overscan),
    visibleStartRow: visibleStart,
    visibleEndRow: visibleEnd,
    ...metrics,
  };
}

export interface UseVirtualRowsOptions {
  itemCount: number;
  active?: boolean;
  restoreScrollTop?: number | null;
  viewMode: CollectionViewMode;
  containerRef: RefObject<HTMLDivElement | null>;
  listBodyRef: RefObject<HTMLDivElement | null>;
  rowHeight?: number;
  overscanViewport?: boolean;
  scrollSelector?: string;
}

export function useVirtualRows({
  itemCount,
  active = true,
  restoreScrollTop,
  viewMode,
  containerRef,
  listBodyRef,
  rowHeight,
  overscanViewport,
  scrollSelector = ".mp-content-scroll",
}: UseVirtualRowsOptions) {
  const wasActiveRef = useRef(active);
  const itemCountRef = useRef(itemCount);
  itemCountRef.current = itemCount;

  const [windowState, setWindowState] = useState<VirtualWindow>(() =>
    computeVirtualWindow(itemCount, viewMode, null, null, null, { rowHeight, overscanViewport }),
  );

  const getListElement = useCallback(
    () => (viewMode === "grid" && !overscanViewport ? containerRef.current : listBodyRef.current),
    [containerRef, listBodyRef, viewMode, overscanViewport],
  );

  const getScrollContainer = useCallback(() => {
    return containerRef.current?.closest<HTMLElement>(scrollSelector) ?? null;
  }, [containerRef, scrollSelector]);

  // FE-PERF-03: layout geometry is measured on mount/resize/view-mode/active
  // changes, never on a scroll frame.
  const metricsRef = useRef<LayoutMetrics | null>(null);
  const measureMetrics = useCallback(() => {
    const measured = readLayoutMetrics(viewMode, containerRef.current, getListElement());
    metricsRef.current = measured;
    return measured;
  }, [containerRef, getListElement, viewMode]);

  const syncWindow = useCallback(() => {
    const listEl = getListElement();
    const scrollContainer = getScrollContainer();
    const next = computeVirtualWindow(
      itemCountRef.current,
      viewMode,
      containerRef.current,
      listEl,
      scrollContainer,
      { rowHeight, overscanViewport, metrics: metricsRef.current ?? undefined },
    );
    setWindowState((prev) =>
      prev.startRow === next.startRow
      && prev.endRow === next.endRow
      && prev.columns === next.columns
      && prev.rowHeight === next.rowHeight
      && prev.rowGap === next.rowGap
      && (!overscanViewport || prev.visibleStartRow === next.visibleStartRow && prev.visibleEndRow === next.visibleEndRow)
        ? prev
        : next,
    );
  }, [containerRef, getListElement, getScrollContainer, viewMode, rowHeight, overscanViewport]);

  useLayoutEffect(() => {
    const reactivating = !wasActiveRef.current && active;
    wasActiveRef.current = active;
    if (!active) return;
    const scrollContainer = reactivating && restoreScrollTop != null ? getScrollContainer() : null;
    if (scrollContainer && restoreScrollTop != null) scrollContainer.scrollTop = restoreScrollTop;
    measureMetrics();
    syncWindow();
    const raf = requestAnimationFrame(() => {
      if (scrollContainer && restoreScrollTop != null && restoreScrollTop > 0 && scrollContainer.scrollTop !== restoreScrollTop) {
        scrollContainer.scrollTop = restoreScrollTop;
      }
      measureMetrics();
      syncWindow();
    });
    return () => cancelAnimationFrame(raf);
  }, [active, itemCount, viewMode, restoreScrollTop, getScrollContainer, measureMetrics, syncWindow]);

  useEffect(() => {
    if (!active) return;
    const scrollContainer = getScrollContainer();
    const listEl = getListElement();
    let frame: number | null = null;
    // FE-PERF-03: leading edge answers a scroll jump immediately; the rest of
    // the burst is coalesced into the trailing frame.
    const schedule = () => {
      if (frame !== null) return;
      syncWindow();
      frame = requestAnimationFrame(() => {
        frame = null;
        syncWindow();
      });
    };
    const onResize = () => {
      measureMetrics();
      schedule();
    };
    scrollContainer?.addEventListener("scroll", schedule, { passive: true });
    window.addEventListener("resize", onResize);
    const resizeObserver =
      typeof ResizeObserver === "undefined" ? null : new ResizeObserver(onResize);
    if (scrollContainer) resizeObserver?.observe(scrollContainer);
    if (listEl) resizeObserver?.observe(listEl);
    // UI-81: a box around the list and what stands above it changes when that comes or goes.
    const box = listEl?.parentElement;
    if (box && box !== scrollContainer) resizeObserver?.observe(box);
    return () => {
      if (frame !== null) cancelAnimationFrame(frame);
      scrollContainer?.removeEventListener("scroll", schedule);
      window.removeEventListener("resize", onResize);
      resizeObserver?.disconnect();
    };
  }, [active, getListElement, getScrollContainer, measureMetrics, syncWindow]);

  const totalRows = Math.ceil(itemCount / windowState.columns);
  const stride = windowState.rowHeight + windowState.rowGap;
  const clampedStartRow = Math.min(windowState.startRow, Math.max(0, totalRows - 1));
  const clampedEndRow = totalRows === 0 ? -1 : Math.min(windowState.endRow, totalRows - 1);
  const startIndex = totalRows === 0 ? 0 : clampedStartRow * windowState.columns;
  const endIndex =
    totalRows === 0 ? -1 : Math.min(itemCount - 1, (clampedEndRow + 1) * windowState.columns - 1);
  const paddingTop = totalRows === 0 ? 0 : clampedStartRow * stride;
  const paddingBottom =
    totalRows === 0 ? 0 : Math.max(0, (totalRows - 1 - clampedEndRow) * stride);
  const spacerStyle: CSSProperties | undefined =
    paddingTop > 0 || paddingBottom > 0 ? { paddingTop, paddingBottom } : undefined;

  return {
    startIndex,
    endIndex,
    visibleStartIndex: (windowState.visibleStartRow ?? windowState.startRow) * windowState.columns,
    visibleEndIndex: Math.min(itemCount - 1, ((windowState.visibleEndRow ?? windowState.endRow) + 1) * windowState.columns - 1),
    spacerStyle,
    setWindowState,
    getListElement,
    getScrollContainer,
  };
}
