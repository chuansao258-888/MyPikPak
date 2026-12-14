import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkSummary } from "../../../domain/collectionWorks";
import { PosterCard } from "../../../components/works/PosterCard";
import type { LibraryWork } from "../../../domain/library";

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

/** H0-L05: 继续观看 lists only works with a resume point. */
export function continueShelfWorks(
  works: LibraryWork[],
  summaries: Record<string, WorkSummary>,
): LibraryWork[] {
  return works.filter((work) => Boolean(summaries[work.folderId]?.resume));
}

/** H0-L05: hide 继续观看 while it is a prefix of 最近加入 — the same rows twice
 *  on one screen is exactly the duplication DESIGN-PREF-08 forbids. */
export function shelfIsPrefix(ids: readonly string[], recentIds: readonly string[]): boolean {
  if (ids.length === 0 || ids.length > recentIds.length) return false;
  return ids.every((id, index) => recentIds[index] === id);
}

interface Props {
  title: string;
  works: LibraryWork[];
  summaries: Record<string, WorkSummary>;
  cardDetails?: Record<string, { displayCode?: string | null; displayTitle?: string; displayMeta?: string; subtitleBadge?: ReactNode }>;
  thumbnailUrls?: ReadonlyMap<string, string>;
  onOpen: (id: string) => void;
}

export function Shelf({ title, works, summaries, cardDetails, thumbnailUrls, onOpen }: Props) {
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
          entry={entry}
          summary={summary}
          thumbnailUrl={thumbnailUrls?.get(summary?.cover?.entryId ?? entry.id)}
          displayCode={details?.displayCode}
          displayTitle={details?.displayTitle}
          displayMeta={details?.displayMeta}
          subtitleBadge={details?.subtitleBadge}
          selected={false}
          onOpen={() => onOpen(entry.id)}
          onPlay={() => onOpen(entry.id)}
          onSelect={() => onOpen(entry.id)}
          onContext={() => undefined}
        />;
      })}
    </div>
  </section>;
}
