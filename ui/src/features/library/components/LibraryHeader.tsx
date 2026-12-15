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
  progress?: React.ReactNode;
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
  const compact = useCompactViewport();
  return (
    <PageHeader
      title={zhCN.library.title}
      meta={meta ?? NBSP}
      rightSlot={<div className="mp-lib-header-selection-slot">
        {compact
          ? selectionCount > 0 && <span className="mp-lib-selection-badge" aria-label={selectionLabel ?? zhCN.library.scrape.selected(selectionCount)}>{selectionCount}</span>
          : selection}
      </div>}
      controls={<LibrarySegments value={segment} onChange={onSegment} />}
      tools={<div className="mp-lib-header-tools">
        <span className="mp-lib-header-slot mp-lib-header-slot--progress">{progress}</span>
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
