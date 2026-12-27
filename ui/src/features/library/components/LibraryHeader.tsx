import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Button, Icon, IconButton, PageHeader, SelectionSummary, useCompactViewport } from "../../../components";
import { LibrarySegments } from "./LibrarySegments";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
import { zhCN } from "../../../locales/zh-CN";

type HeaderMode = "wide" | "compact-tools" | "compact-all";

interface Props {
  selection?: React.ReactNode;
  selectionCount?: number;
  selectionLabel?: string;
  onClearSelection?: () => void;
  onScrapeAll?: () => void;
  /** LIB2-3: the header progress entry (scrape running / failed writes). */
  progress?: ReactNode | ((compact: boolean) => ReactNode);
  /** H0-L11/CONS-R15: the current segment's own count; an &nbsp; keeps the row. */
  meta?: string | null;
  segment: LibrarySegment;
  onSegment: (segment: LibrarySegment) => void;
  onManage: (anchor: HTMLButtonElement) => void;
  manageExpanded: boolean;
}

const NBSP = "\u00a0";

/** LIB-B28/LUR2-10/UI-8: shared PageHeader row — title, count, segments, tools and selection summary.
 *  Only the segment bar stays fixed; tools and selection summary align to the right edge so an empty
 *  selection takes zero width and a selection pushes the tools left. Compact step 1 hides tool text while
 *  keeping「已选 N 部 ⊖」; compact step 2 shortens the summary to「N ⊖」, always keeping the ⊖ button. */
export function LibraryHeader({
  selection,
  selectionCount = 0,
  selectionLabel,
  onClearSelection,
  onScrapeAll,
  progress,
  meta,
  segment,
  onSegment,
  onManage,
  manageExpanded,
}: Props) {
  const viewportCompact = useCompactViewport();
  const [measuredMode, setMeasuredMode] = useState<HeaderMode | null>(null);
  const toolsRef = useRef<HTMLDivElement>(null);
  const wideToolsWidthRef = useRef<Map<string, number>>(new Map());
  const fullSelectionWidthRef = useRef<Map<number, number>>(new Map());
  const mode: HeaderMode = measuredMode ?? (viewportCompact ? "compact-tools" : "wide");
  const compactTools = mode !== "wide";
  const compactSummary = mode === "compact-all";
  const hasSelection = selectionCount > 0;

  const progressNode = typeof progress === "function" ? progress(compactTools) : progress;
  const hasProgress = progress !== undefined && progress !== null && progress !== false;
  const toolsSig = `${hasProgress ? 1 : 0}:${Boolean(onScrapeAll) ? 1 : 0}`;
  const selDigits = hasSelection ? String(selectionCount).length : 0;

  useLayoutEffect(() => {
    const tools = toolsRef.current;
    const row = tools?.closest<HTMLElement>(".mp-content-title-row");
    const title = row?.querySelector<HTMLElement>(".mp-page-title");
    const group = title?.parentElement;
    const trailing = tools?.parentElement;
    const segments = tools?.previousElementSibling;
    if (!tools || !row || !title || !group || !trailing || !segments) return;

    const measure = () => {
      const rowWidth = row.getBoundingClientRect().width;
      if (!rowWidth) return;
      const titleWidth = title.scrollWidth;
      const segWidth = segments.getBoundingClientRect().width;
      const toolsWidth = tools.getBoundingClientRect().width;
      const selEl = row.querySelector<HTMLElement>(".mp-selection-header");
      const selWidth = selEl ? selEl.getBoundingClientRect().width : 0;
      const rowGap = selEl ? parseFloat(getComputedStyle(row).columnGap) || 0 : 0;
      const groupGap = parseFloat(getComputedStyle(group).columnGap) || 0;
      const trailingGap = parseFloat(getComputedStyle(trailing).columnGap) || 0;
      const used = titleWidth + segWidth + toolsWidth + selWidth + rowGap + groupGap + trailingGap;

      if (mode === "wide") {
        wideToolsWidthRef.current.set(toolsSig, toolsWidth);
      }
      if (mode !== "compact-all" && hasSelection && selEl) {
        fullSelectionWidthRef.current.set(selDigits, selWidth);
      }

      if (used > rowWidth + 0.5) {
        if (mode === "wide") {
          setMeasuredMode("compact-tools");
          return;
        }
        if (mode === "compact-tools" && hasSelection) {
          setMeasuredMode("compact-all");
          return;
        }
        return;
      }

      if (mode === "compact-all") {
        const cachedFullSel = fullSelectionWidthRef.current.get(selDigits);
        if (cachedFullSel === undefined || used - selWidth + cachedFullSel <= rowWidth + 0.5) {
          setMeasuredMode("compact-tools");
          return;
        }
      }

      if (mode === "compact-tools") {
        const cachedWideTools = wideToolsWidthRef.current.get(toolsSig);
        if (cachedWideTools === undefined || used - toolsWidth + cachedWideTools <= rowWidth + 0.5) {
          setMeasuredMode("wide");
        }
      }
    };

    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    observer.observe(segments);
    observer.observe(tools);
    return () => observer.disconnect();
  }, [mode, toolsSig, hasSelection, selDigits]);

  const fullText = selectionLabel ?? zhCN.library.scrape.selected(selectionCount);
  const summaryNode = hasSelection && onClearSelection
    ? (
      <SelectionSummary
        count={selectionCount}
        text={compactSummary ? String(selectionCount) : fullText}
        ariaLabel={fullText}
        clearLabel={zhCN.bubble.clearSelection}
        onClear={onClearSelection}
      />
    )
    : hasSelection
      ? selection
      : (selection ?? null);

  const headerClass = mode === "wide"
    ? "mp-lib-header"
    : mode === "compact-tools"
      ? "mp-lib-header mp-lib-header--compact mp-lib-header--compact-tools"
      : "mp-lib-header mp-lib-header--compact mp-lib-header--compact-all";

  return (
    <PageHeader
      className={headerClass}
      title={zhCN.library.title}
      meta={meta === null ? null : meta ?? NBSP}
      rightSlot={summaryNode}
      controls={<LibrarySegments value={segment} onChange={onSegment} />}
      controlsPlacement="start"
      tools={<div ref={toolsRef} className="mp-lib-header-tools">
        {hasProgress && <span className="mp-lib-header-slot">{progressNode}</span>}
        {onScrapeAll && (
          <span className="mp-lib-header-slot">
            {compactTools
              ? <IconButton size="sm" label={zhCN.library.scrape.all} onClick={onScrapeAll}>
                  <Icon name="sparkle" size={16} />
                </IconButton>
              : <Button variant="secondary" size="sm" onClick={onScrapeAll}>{zhCN.library.scrape.all}</Button>}
          </span>
        )}
        <span className="mp-lib-header-slot">
          <IconButton
            size="sm"
            label={zhCN.library.manageRoots}
            aria-haspopup="menu"
            aria-expanded={manageExpanded}
            onClick={(event) => onManage(event.currentTarget)}
          >
            <Icon name="ellipsis" />
          </IconButton>
        </span>
      </div>}
    />
  );
}
