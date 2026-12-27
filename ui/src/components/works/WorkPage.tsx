import { type CSSProperties, type ReactNode, useRef, useState } from "react";
import type { DriveEntry, WorkDetail, WorkPageLabels, WorkSummary } from "./types";
import { formatByteSize, formatFixed } from "../../domain/format";
import { Icon } from "../Icon";
import { Button } from "../Button";
import { IconButton } from "../IconButton";
import { DriveMenu } from "../DriveMenu";
import { FileList } from "../FileList";
import { formatWorkTime, WorkReels } from "./WorkReels";
import { WorkStills } from "./WorkStills";
import { useWorkThumbnails } from "./useWorkThumbnails";
import "./truncate.css";
import { resolveCoverEntry } from "./coverEntry";
import { CoverImage, type CoverNaturalSize } from "./CoverImage";
import { driveEntryToListItem } from "./driveEntryToListItem";

/** LUR2-1/R5: the hero cover box follows the loaded image's own ratio, with
 *  the height capped at 480 px (1440×900) by shrinking and centring. */
export const HERO_COVER_MAX_HEIGHT = 480;
export const HERO_COVER_DEFAULT_RATIO = 1.5;

export interface HeroCoverVars {
  "--cover-ratio": string;
  "--cover-max": string;
}

export function heroCoverVars(size: CoverNaturalSize | null): HeroCoverVars {
  const ratio = size && size.width > 0 && size.height > 0 ? size.width / size.height : HERO_COVER_DEFAULT_RATIO;
  return {
    "--cover-ratio": String(ratio),
    "--cover-max": `${formatFixed(HERO_COVER_MAX_HEIGHT * ratio, 2)}px`,
  };
}

interface Props {
  labels: WorkPageLabels;
  extraActions?: ReactNode;
  /** H0-L33: page-specific actions folded into the ⋯ menu next to 恢复自动封面. */
  moreActions?: (run: (action: () => void) => void) => ReactNode;
  /** Stands under the title, also while the details are missing. */
  notice?: ReactNode;
  metadataSection?: ReactNode;
  folder: DriveEntry;
  detail: WorkDetail | null;
  summary?: WorkSummary;
  thumbnails: ReadonlyMap<string, string>;
  onVisibleThumbnails?: (entries: DriveEntry[]) => void;
  collectionNames?: ReadonlyMap<string, string>;
  currentCollectionId?: string | null;
  onPlay: (id: string | null, autoResume?: boolean) => void;
  onReveal: () => void;
  onRevealEntry?: (entry: DriveEntry) => void;
  onOpenOther?: (entry: DriveEntry) => void;
  onDownload: () => void;
  onAdd: () => void;
  onOpenStill: (entry: DriveEntry) => void;
  onSetCover: (id: string | null) => void;
  /** LUB-CR-12: 移出合集 renders only when the route can actually remove it. */
  onRemove?: () => void;
  onAlsoIn: (id: string) => void;
  /** COL-3g: sharp hero layer (cover original bytes or SIZE_LARGE frame). */
  coverUrl?: string;
  onCoverError?: () => void;
}

export function WorkPage({ labels, extraActions, moreActions, notice, metadataSection, folder, detail, summary, thumbnails, onVisibleThumbnails, collectionNames, currentCollectionId, onPlay, onReveal, onRevealEntry, onOpenOther, onDownload, onAdd, onOpenStill, onSetCover, onRemove, onAlsoIn, coverUrl, onCoverError }: Props) {
  const pageRef = useRef<HTMLDivElement>(null);
  useWorkThumbnails(pageRef, detail, onVisibleThumbnails);
  const [othersOpen, setOthersOpen] = useState(false);
  const [menu, setMenu] = useState<HTMLButtonElement | null>(null);
  const [readyCoverUrl, setReadyCoverUrl] = useState<string | null>(null);
  // R5/LUB-CR-15: the sharp layer owns the frame ratio; a thumbnail decode
  // that lands later must never pull it back to the coarse ratio.
  const [thumbSize, setThumbSize] = useState<CoverNaturalSize | null>(null);
  const [sharpSize, setSharpSize] = useState<CoverNaturalSize | null>(null);
  const heroStyle = heroCoverVars(sharpSize ?? thumbSize) as CSSProperties;
  const cover = detail?.cover && thumbnails.get(detail.cover.entryId);
  const coverEntry = resolveCoverEntry(detail);
  // LIB-R1-2: an image cover opens the same viewer as a still; a video-frame or
  // absent cover stays a plain surface. Only the image case is clickable.
  const coverOpensViewer = coverEntry?.category === "image";
  const stills = detail?.stills.filter((entry) => entry.id !== detail.cover?.entryId) ?? [];
  const resume = summary?.resume;
  const fallbackResume = !summary
    ? detail?.videos.find(({ history }) => history && history.positionMs > 0 && (history.durationMs === null || history.positionMs < history.durationMs))
    : undefined;
  const resumeEntryId = resume?.entryId ?? fallbackResume?.entry.id;
  const resumePosition = resume?.positionMs ?? fallbackResume?.history?.positionMs;
  const resumeVideo = resumeEntryId ? detail?.videos.find(({ entry }) => entry.id === resumeEntryId) : undefined;
  const subtitles = summary?.subtitleCount ?? new Set(detail?.videos.flatMap((video) => video.subtitleEntryIds)).size;
  const memberships = (detail?.alsoIn ?? []).flatMap((id) => {
    const label = collectionNames?.get(id);
    return label && id !== currentCollectionId ? [{ id, label }] : [];
  });
  const size = detail?.totalSizeBytes ?? 0;
  const choose = (action: () => void) => {
    menu?.focus({ preventScroll: true });
    setMenu(null);
    action();
  };

  return <div className="mp-work-page" ref={pageRef}>
    {coverOpensViewer && coverEntry
      ? <button type="button" className="mp-work-cover mp-work-cover--button" data-work-thumbnail={detail?.cover?.entryId} aria-label={labels.coverAria} style={heroStyle} onClick={() => onOpenStill(coverEntry)}>{cover ? <CoverImage src={cover} mode="hero" onNaturalSize={setThumbSize} placeholder={<Icon name="video" size={44} />} /> : <Icon name="video" size={44} />}{coverUrl && <CoverImage key={coverUrl} className={`mp-work-cover-sharp${readyCoverUrl === coverUrl ? " is-ready" : ""}`} mode="hero" src={coverUrl} onNaturalSize={setSharpSize} onLoad={() => setReadyCoverUrl(coverUrl)} onError={() => onCoverError?.()} />}</button>
      : <div className="mp-work-cover" data-work-thumbnail={detail?.cover?.entryId} style={heroStyle}>{cover ? <CoverImage src={cover} mode="hero" onNaturalSize={setThumbSize} placeholder={<Icon name="video" size={44} />} /> : <Icon name="video" size={44} />}{coverUrl && <CoverImage key={coverUrl} className={`mp-work-cover-sharp${readyCoverUrl === coverUrl ? " is-ready" : ""}`} mode="hero" src={coverUrl} onNaturalSize={setSharpSize} onLoad={() => setReadyCoverUrl(coverUrl)} onError={() => onCoverError?.()} />}</div>}
    <div className="mp-work-main">
    <header className="mp-work-hero">
      <div className="mp-work-heading">
        <h1 tabIndex={-1} className="mp-text-clamp-2" title={folder.name}>{folder.name}</h1>
        {!detail ? <p role="status">{labels.loadingWork}</p> : (
          <div className="mp-work-facts">
            {detail.videos.length > 0 && <span>{labels.videoCount(detail.videos.length)}</span>}
            {size > 0 && <span>{formatByteSize(size, "file", "", { compact: true })}</span>}
            {subtitles > 0 && <span>{labels.subtitleCount(subtitles)}</span>}
            {stills.length > 0 && <span>{labels.stillCount(stills.length)}</span>}
          </div>
        )}
        {notice}
        {detail && <>
          {metadataSection}
          {memberships.length > 0 && <div className="mp-work-also">{labels.alsoIn}
            {memberships.map(({ id, label }) => <Button key={id} variant="secondary" size="sm" onClick={() => onAlsoIn(id)}>{label}</Button>)}
          </div>}
          <div className="mp-work-actions">
            <Button variant="primary" size="sm" onClick={() => onPlay(resumeVideo?.entry.id ?? detail.videos[0]?.entry.id ?? null, Boolean(resumeVideo))}><Icon name="play" size={18} />{resumeVideo ? labels.continuePlay : labels.play}</Button>
            <Button variant="secondary" size="sm" onClick={onDownload}><Icon name="download" size={16} />{labels.download}</Button>
            <Button variant="secondary" size="sm" onClick={onAdd}><Icon name="collection" size={16} />{labels.addToCollection}</Button>
            <IconButton size="md" label={labels.moreAria} aria-haspopup="menu" aria-expanded={Boolean(menu)} onClick={(event) => setMenu(menu ? null : event.currentTarget)}><Icon name="ellipsis" size={18} /></IconButton>
          </div>
          {resumeVideo && resumePosition !== undefined && <p className="mp-work-resume">{labels.resume(resumeVideo.entry.name, formatWorkTime(resumePosition))}</p>}
          {menu && <DriveMenu className="mp-context-menu" label={labels.menuLabel} anchor={menu} placement="bottom-end" offset={4} onClose={(restore) => { if (restore) menu.focus({ preventScroll: true }); setMenu(null); }}>
            <button type="button" role="menuitem" onClick={() => choose(onReveal)}>{labels.reveal}</button>
            {stills[0] && <button type="button" role="menuitem" onClick={() => choose(() => onSetCover(stills[0]!.id))}>{labels.setCover}</button>}
            <button type="button" role="menuitem" onClick={() => choose(() => onSetCover(null))}>{labels.resetCover}</button>
            {moreActions?.((action) => choose(action))}
            {onRemove && <button type="button" role="menuitem" onClick={() => choose(onRemove)}>{labels.removeFromCollection}</button>}
          </DriveMenu>}
        </>}
        {extraActions}
      </div>
    </header>
    {detail && <>
      <WorkReels labels={labels.reels} detail={detail} thumbnails={thumbnails} onPlay={(id) => onPlay(id)} />
      <WorkStills labels={labels.stills} stills={detail.stills} coverId={detail.cover?.entryId ?? null} thumbnails={thumbnails} onOpen={onOpenStill} onReveal={onRevealEntry} onSetCover={(entry) => onSetCover(entry.id)} />
      {detail.others.length > 0 && <section className="mp-work-section">
        <button type="button" className="mp-work-others-toggle" aria-expanded={othersOpen} onClick={() => setOthersOpen(!othersOpen)}><Icon name={othersOpen ? "chevron-down" : "chevron-right"} size={16} />{labels.othersToggle(detail.others.length)}</button>
        {othersOpen && <FileList items={detail.others.map((entry) => driveEntryToListItem(entry, { unknown: labels.unknown, folder: labels.folderKind }))} selectedIds={[]} viewMode="list" scrollSelector=".mp-collections-scroll" labels={labels.otherFilesLabels} onSelect={() => {}} onOpen={(entry) => { const original = detail.others.find((candidate) => candidate.id === entry.id); if (original) onOpenOther?.(original); }} />}
      </section>}
    </>}
    </div>
  </div>;
}
