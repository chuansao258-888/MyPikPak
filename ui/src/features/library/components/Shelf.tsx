import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkSummary } from "../../../domain/collectionWorks";
import { PosterCard } from "../../../components/works/PosterCard";
import type { LibraryWork } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

/** Shelf rows use the poster wall's min column width and gap (LIB-B04):
 *  `.mp-work-poster-wall` is `minmax(240px, 1fr)` with a 22px column gap. */
export const SHELF_MIN_COLUMN = 240;
export const SHELF_GAP = 22;
const SHELF_MAX_CARDS = 12;

/** Number of cards that fit in one row of a `width`-wide grid row. */
export function shelfCardCount(width: number): number {
  if (!Number.isFinite(width) || width <= 0) return 1;
  const tracks = Math.floor((width + SHELF_GAP) / (SHELF_MIN_COLUMN + SHELF_GAP));
  return Math.min(SHELF_MAX_CARDS, Math.max(1, tracks));
}

/** H0-L05: 继续观看 lists only works with a resume point. LUR2-17: the shelf is
 *  ordered by the resume's last-watched time, newest first; works without a
 *  timestamp (`updatedAtMs` not yet carried by every backend) keep their list
 *  order behind the timed ones, and equal times stay stable. */
export function continueShelfWorks(
  works: LibraryWork[],
  summaries: Record<string, WorkSummary>,
): LibraryWork[] {
  const resumed = works
    .map((work, index) => ({ work, index, updatedAtMs: summaries[work.folderId]?.resume?.updatedAtMs ?? 0 }))
    .filter((item) => Boolean(summaries[item.work.folderId]?.resume));
  resumed.sort((left, right) => right.updatedAtMs - left.updatedAtMs || left.index - right.index);
  return resumed.map((item) => item.work);
}

export interface LibraryShelfSection {
  key: "continue";
  title: string;
  works: LibraryWork[];
}

/** LUR2-12: 最近加入 left the page — it repeated the wall's own newest-first
 *  order. Only 继续观看 remains, and only while a resume point exists. */
export function shelfSections(
  works: LibraryWork[],
  summaries: Record<string, WorkSummary>,
  limit = SHELF_MAX_CARDS,
): LibraryShelfSection[] {
  const continueWorks = continueShelfWorks(works, summaries).slice(0, limit);
  return continueWorks.length === 0
    ? []
    : [{ key: "continue", title: zhCN.library.continueWatching, works: continueWorks }];
}

interface Props {
  title: string;
  works: LibraryWork[];
  summaries: Record<string, WorkSummary>;
  cardDetails?: Record<string, { displayCode?: string | null; displayTitle?: string; displayMeta?: string; subtitleBadge?: ReactNode }>;
  thumbnailUrls?: ReadonlyMap<string, string>;
  /** R18: the shelf shares the wall's selection set and context menu. */
  selectedIds?: readonly string[];
  onOpen: (id: string) => void;
  onSelect?: (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onContext?: (entry: DriveEntry, anchor: HTMLElement, x: number, y: number) => void;
}

export function Shelf({ title, works, summaries, cardDetails, thumbnailUrls, selectedIds, onOpen, onSelect, onContext }: Props) {
  const rowRef = useRef<HTMLDivElement>(null);
  const [fit, setFit] = useState(1);
  useLayoutEffect(() => {
    const node = rowRef.current;
    if (!node) return;
    const measure = () => setFit(shelfCardCount(node.clientWidth || node.getBoundingClientRect().width));
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
    // The row only mounts once works arrive (the shelf renders nothing while empty).
  }, [works.length > 0]);
  const visible = works.slice(0, Math.min(SHELF_MAX_CARDS, fit));
  if (!visible.length) return null;
  return <section className="mp-library-shelf" aria-label={title}>
    <header><h2>{title}</h2></header>
    <div className="mp-library-shelf-row" ref={rowRef} data-fit={fit}>
      {visible.map((work) => {
        const entry: DriveEntry = {
          id: work.folderId,
          name: work.manualCode ?? work.code ?? work.title ?? work.folderId,
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: null,
          starred: false,
        };
        const summary = summaries[entry.id];
        const details = cardDetails?.[entry.id];
        return <PosterCard
          key={entry.id}
          labels={zhCN.shell.works.poster}
          entry={entry}
          summary={summary}
          thumbnailUrl={thumbnailUrls?.get(summary?.cover?.entryId ?? entry.id)}
          displayCode={details?.displayCode}
          displayTitle={details?.displayTitle}
          displayMeta={details?.displayMeta}
          subtitleBadge={details?.subtitleBadge}
          selected={selectedIds?.includes(entry.id) ?? false}
          onOpen={() => onOpen(entry.id)}
          onPlay={() => onOpen(entry.id)}
          onSelect={(additive, range) => onSelect?.(entry.id, { additive, range })}
          onContext={(anchor, x, y) => onContext?.(entry, anchor, x, y)}
        />;
      })}
    </div>
  </section>;
}
