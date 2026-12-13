import { useLayoutEffect, useRef, useState } from "react";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkSummary } from "../../../domain/collectionWorks";
import { PosterCard } from "../../../components/works/PosterCard";
import type { LibraryWork } from "../../../domain/library";
export function Shelf({ title, works, summaries, cardDetails, thumbnailUrls, onOpen }: { title: string; works: LibraryWork[]; summaries: Record<string, WorkSummary>; cardDetails?: Record<string, { displayCode?: string | null; displayTitle?: string; displayMeta?: string }>; thumbnailUrls?: ReadonlyMap<string, string>; onOpen: (id: string) => void }) {
  const ref = useRef<HTMLElement>(null); const [count, setCount] = useState(6);
  useLayoutEffect(() => { const node = ref.current; if (!node || typeof ResizeObserver === "undefined") return; const measure = () => setCount(Math.max(1, Math.floor((node.clientWidth + 16) / 196))); measure(); const ro = new ResizeObserver(measure); ro.observe(node); return () => ro.disconnect(); }, []);
  const visible = works.slice(0, Math.min(12, count));
  if (!visible.length) return null;
  return <section className="mp-library-shelf" ref={ref} aria-label={title}><header><h2>{title}</h2></header><div className="mp-library-shelf-row">{visible.map((work) => { const entry: DriveEntry = { id: work.folderId, name: work.manualCode ?? work.code ?? work.title ?? work.folderId, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false }; const summary = summaries[entry.id]; return <PosterCard key={entry.id} entry={entry} summary={summary} thumbnailUrl={thumbnailUrls?.get(summary?.cover?.entryId ?? entry.id)} {...cardDetails?.[entry.id]} selected={false} onOpen={() => onOpen(entry.id)} onPlay={() => onOpen(entry.id)} onSelect={() => onOpen(entry.id)} onContext={() => undefined} />; })}</div></section>;
}
