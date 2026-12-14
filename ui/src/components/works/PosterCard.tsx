import { memo, type ReactNode } from "react";
import type { DriveEntry, WorkSummary } from "./types";
import { Icon } from "../Icon";
import { CoverImage } from "./CoverImage";
import "./truncate.css";

interface Props { entry: DriveEntry; summary?: WorkSummary; thumbnailUrl?: string; selected: boolean; displayCode?: string | null; displayTitle?: string; displayMeta?: string; subtitleBadge?: ReactNode; onOpen: () => void; onPlay: () => void; onSelect: (additive: boolean, range: boolean) => void; onContext: (anchor: HTMLElement, x: number, y: number) => void }
/** H0-L29: memoised so a thumbnail or summary publish on the page does not
 *  re-render every poster of the wall. */
export const PosterCard = memo(function PosterCard({ entry, summary, thumbnailUrl, selected, displayCode, displayTitle, displayMeta, subtitleBadge, onOpen, onPlay, onSelect, onContext }: Props) {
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
      ? `${summary.countsTruncated ? "200+" : summary.videoCount} 个视频`
      : looseVideo ? "视频" : entry.category === "image" ? "图片" : isFolder ? "文件夹" : "";
  const meta = metaText || subtitleBadge
    ? <div className="mp-work-poster-meta">{subtitleBadge}{metaText}</div>
    : null;
  const open = () => looseVideo ? onPlay() : onOpen();
  return <article className="mp-work-poster-card" role="option" tabIndex={0} aria-selected={selected} data-work-id={entry.id}
    onClick={(event) => { if (event.target === event.currentTarget) onSelect(event.ctrlKey || event.metaKey, event.shiftKey); }}
    onDoubleClick={(event) => { if (event.target === event.currentTarget) open(); }}
    onKeyDown={(event) => {
      if (event.key === "F10" && event.shiftKey) { event.preventDefault(); const rect = event.currentTarget.getBoundingClientRect(); onContext(event.currentTarget, rect.left, rect.bottom); }
      else if (event.key === "Enter" && event.target === event.currentTarget) { event.preventDefault(); open(); }
    }}
    onContextMenu={(event) => { event.preventDefault(); onContext(event.currentTarget, event.clientX, event.clientY); }}>
    <div className="mp-work-poster-frame">
      <button type="button" className={`mp-work-poster${darkFrame ? " mp-work-poster--frame" : ""}${folderTint ? " mp-work-poster--folder" : ""}${categoryTint ? " mp-work-poster--tint" : ""}`} style={tintStyle} aria-label={`打开${entry.name}`}
        onClick={(event) => onSelect(event.ctrlKey || event.metaKey, event.shiftKey)}
        onDoubleClick={(event) => { event.stopPropagation(); open(); }}>
        {thumbnailUrl
          ? <CoverImage src={thumbnailUrl} placeholder={<Icon name={isFolder ? "folder" : entry.category} size={32} />} />
          : <span className="mp-work-poster-fallback"><Icon name={isFolder ? "folder" : entry.category} size={32} /></span>}
        {videoFrame && <small className="mp-work-frame-label">视频画面</small>}
        {progress !== null && <span className="mp-work-progress" style={{ "--work-progress": `${progress}%` } as React.CSSProperties} />}
      </button>
      {canPlay && <button type="button" className="mp-work-play" aria-label={`播放${entry.name}`} onClick={onPlay}><Icon name="play" size={20} /></button>}
    </div>
    {selected && <span className="mp-work-selected-badge" aria-hidden="true"><Icon name="check" size={14} /></span>}
    <div className="mp-work-poster-copy">
      {displayCode ? <div className="mp-work-poster-code">{displayCode}</div> : null}
      <button type="button" className="mp-work-poster-title mp-text-clamp-2" title={displayTitle ?? entry.name} onClick={(event) => onSelect(event.ctrlKey || event.metaKey, event.shiftKey)} onDoubleClick={open}>{displayTitle ?? entry.name}</button>
    </div>
    {meta}
  </article>;
});
