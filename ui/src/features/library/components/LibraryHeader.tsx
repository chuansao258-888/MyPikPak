import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { Button, Icon, IconButton, PageHeader, useCompactViewport } from "../../../components";
import { LibrarySegments } from "./LibrarySegments";
import type { LibrarySegment } from "../hooks/useLibraryPrefs";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  selection?: React.ReactNode;
  /** R11: the compact slot shows the count badge only. */
  selectionCount?: number;
  selectionLabel?: string;
  onScrapeAll?: () => void;
  /** LIB2-3: the header progress entry (scrape running / failed writes). */
  progress?: ReactNode | ((compact: boolean) => ReactNode);
  /** H0-L11/CONS-R15: the current segment's own count; an &nbsp; keeps the row. */
  meta?: string;
  segment: LibrarySegment;
  onSegment: (segment: LibrarySegment) => void;
  onManage: (anchor: HTMLButtonElement) => void;
  manageExpanded: boolean;
}

const NBSP = "\u00a0";

/** LIB-B28/LUR2-10/R11: shared PageHeader row — title, count, selection summary,
 *  segments (controls) and the scrape/progress/manage tools. The tools and the
 *  selection summary live in fixed slots so switching segments, entering a
 *  sub-page or selecting a card never shifts the segment bar (CONS-R15). */
export function LibraryHeader({ selection, selectionCount = 0, selectionLabel, onScrapeAll, progress, meta, segment, onSegment, onManage, manageExpanded }: Props) {
  const viewportCompact = useCompactViewport();
  const [contentCompact, setContentCompact] = useState<boolean | null>(null);
  const toolsRef = useRef<HTMLDivElement>(null);
  const compact = contentCompact ?? viewportCompact;

  useLayoutEffect(() => {
    const tools = toolsRef.current;
    const row = tools?.closest(".mp-content-title-row");
    const title = row?.querySelector<HTMLElement>(".mp-page-title");
    const group = title?.parentElement;
    const trailing = tools?.parentElement;
    const segments = tools?.previousElementSibling;
    if (!tools || !row || !title || !group || !trailing || !segments) return;

    const measure = () => {
      const width = row.getBoundingClientRect().width;
      if (!width) return;
      const style = getComputedStyle(tools);
      // Measure against the full rail even while compact: the threshold cannot move with the mode.
      const slots = ["--mp-lib-wide-progress", "--mp-lib-wide-scrape", "--mp-lib-menu", "--mp-lib-wide-selection"]
        .reduce((total, name) => total + parseFloat(style.getPropertyValue(name)), 0);
      const gaps = 2 * parseFloat(style.columnGap) + [row, group, trailing]
        .reduce((total, node) => total + parseFloat(getComputedStyle(node).columnGap), 0);
      const required = title.scrollWidth + segments.getBoundingClientRect().width + slots + gaps;
      setContentCompact(width < required);
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    observer.observe(segments);
    return () => observer.disconnect();
  }, []);

  return (
    <PageHeader
      className={compact ? "mp-lib-header--compact" : "mp-lib-header"}
      title={zhCN.library.title}
      meta={meta ?? NBSP}
      rightSlot={<div className="mp-lib-header-selection-slot">
        {compact
          ? selectionCount > 0 && <span className="mp-lib-selection-badge" aria-label={selectionLabel ?? zhCN.library.scrape.selected(selectionCount)}>{selectionCount}</span>
          : selection}
      </div>}
      controls={<LibrarySegments value={segment} onChange={onSegment} />}
      tools={<div ref={toolsRef} className="mp-lib-header-tools">
        <span className="mp-lib-header-slot mp-lib-header-slot--progress">{typeof progress === "function" ? progress(compact) : progress}</span>
        <span className="mp-lib-header-slot mp-lib-header-slot--scrape">
          {onScrapeAll && (compact
            ? <IconButton size="sm" label={zhCN.library.scrape.all} onClick={onScrapeAll}>
              <Icon name="sparkle" size={16} />
            </IconButton>
            : <Button variant="secondary" size="sm" onClick={onScrapeAll}>{zhCN.library.scrape.all}</Button>)}
        </span>
        <span className="mp-lib-header-slot mp-lib-header-slot--menu">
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
