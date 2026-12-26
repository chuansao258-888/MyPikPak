import { memo, type ReactNode } from "react";
import type { DriveEntry, PosterCardLabels, WorkSummary } from "./types";
import { Icon } from "../Icon";
import { CoverImage } from "./CoverImage";
import "./truncate.css";

interface Props { labels: PosterCardLabels; entry: DriveEntry; summary?: WorkSummary; thumbnailUrl?: string; selected: boolean; displayCode?: string | null; displayTitle?: string; displayMeta?: string; subtitleBadge?: ReactNode; tabStop?: boolean; onOpen: () => void; onPlay: () => void; onSelect: (additive: boolean, range: boolean) => void; onContext: (anchor: HTMLElement, x: number, y: number) => void }
/** H0-L29: memoised so a thumbnail or summary publish on the page does not
 *  re-render every poster of the wall. */
export const PosterCard = memo(function PosterCard({ labels, entry, summary, thumbnailUrl, selected, displayCode, displayTitle, displayMeta, subtitleBadge, tabStop = true, onOpen, onPlay, onSelect, onContext }: Props) {
  const looseVideo = entry.kind === "file" && entry.category === "video";
  const isFolder = entry.kind === "folder";
  const videoFrame = summary?.cover?.source === "videoFrame" || (summary?.isWork === true && !summary.cover);
  const darkFrame = videoFrame || (looseVideo && !thumbnailUrl);
  const folderTint = isFolder && summary?.isWork !== true;
  const categoryTint = !thumbnailUrl && !darkFrame && !folderTint;
  const tintStyle = categoryTint
    ? { "--poster-tint": `var(--tint-${entry.category})`, "--poster-hue": `var(--hue-${entry.category})` } as React.CSSProperties
    : undefined;
  const canPlay = summary?.isWork === true || looseVideo;
  const progress = summary?.resume && summary.resume.durationMs
    ? Math.min(100, summary.resume.positionMs / summary.resume.durationMs * 100)
    : null;
  // H0-W2: subtitles stay on the 字幕 badge; the meta line never repeats them.
  const metaText = displayMeta
    ? displayMeta
    : summary?.isWork
      ? labels.videoCount(summary.countsTruncated ? "200+" : summary.videoCount)
      : looseVideo ? labels.metaVideo : entry.category === "image" ? labels.metaImage : isFolder ? labels.metaFolder : "";
  const open = () => looseVideo ? onPlay() : onOpen();
  // CONS-R14/R17: the whole card body selects on click and opens on double
  // click. Nested action buttons (frame, play, title) keep their own handlers;
  // targets inside them are ignored here so a click never selects twice.
  const fromControl = (target: EventTarget | null) => target instanceof HTMLElement && Boolean(target.closest("button, a, input"));
  return <article className="mp-work-poster-card" role="option" tabIndex={tabStop ? 0 : -1} aria-selected={selected} data-work-id={entry.id}
    onClick={(event) => { if (!fromControl(event.target)) onSelect(event.ctrlKey || event.metaKey, event.shiftKey); }}
    onDoubleClick={(event) => { if (!fromControl(event.target)) open(); }}
    onKeyDown={(event) => {
      if (event.key === "F10" && event.shiftKey) { event.preventDefault(); const rect = event.currentTarget.getBoundingClientRect(); onContext(event.currentTarget, rect.left, rect.bottom); }
      else if (event.key === "Enter" && event.target === event.currentTarget) { event.preventDefault(); open(); }
      else if ((event.key === " " || event.key === "Spacebar") && event.target === event.currentTarget) { event.preventDefault(); onSelect(true, false); }
    }}
    onContextMenu={(event) => { event.preventDefault(); onContext(event.currentTarget, event.clientX, event.clientY); }}>
    <div className="mp-work-poster-frame">
      <button type="button" tabIndex={-1} className={`mp-work-poster${darkFrame ? " mp-work-poster--frame" : ""}${folderTint ? " mp-work-poster--folder" : ""}${categoryTint ? " mp-work-poster--tint" : ""}`} style={tintStyle} aria-label={labels.openAria(entry.name)}
        onClick={(event) => onSelect(event.ctrlKey || event.metaKey, event.shiftKey)}
        onDoubleClick={(event) => { event.stopPropagation(); open(); }}>
        {thumbnailUrl
          ? <CoverImage src={thumbnailUrl} placeholder={<Icon name={isFolder ? "folder" : entry.category} size={32} />} />
          : <span className="mp-work-poster-fallback"><Icon name={isFolder ? "folder" : entry.category} size={32} /></span>}
        {videoFrame && <small className="mp-work-frame-label">{labels.videoFrame}</small>}
        {progress !== null && <span className="mp-work-progress" style={{ "--work-progress": `${progress}%` } as React.CSSProperties} />}
      </button>
      {canPlay && <button type="button" tabIndex={-1} className="mp-work-play" aria-label={labels.playAria(entry.name)} onClick={onPlay}><Icon name="play" size={20} /></button>}
    </div>
    {selected && <span className="mp-work-selected-badge" aria-hidden="true"><Icon name="check" size={14} /></span>}
    <div className="mp-work-poster-copy">
      <div className="mp-work-poster-code mp-text-truncate" title={displayCode ?? undefined}>{displayCode}</div>
      <button type="button" tabIndex={-1} className="mp-work-poster-title mp-text-clamp-2" title={displayTitle ?? entry.name} onClick={(event) => onSelect(event.ctrlKey || event.metaKey, event.shiftKey)} onDoubleClick={open}>{displayTitle ?? entry.name}</button>
      <div className="mp-work-poster-meta">{subtitleBadge}{metaText}</div>
    </div>
  </article>;
});
