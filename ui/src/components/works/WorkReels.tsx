import type { WorkDetail, WorkReelsLabels } from "./types";
import { Icon } from "../Icon";
import { Thumb } from "../Thumb";
import { formatByteSize, formatMediaDuration } from "../../domain/format";

export function formatWorkTime(ms: number): string {
  return formatMediaDuration(ms);
}

interface Props { labels: WorkReelsLabels; detail: WorkDetail; thumbnails: ReadonlyMap<string, string>; onPlay: (id: string) => void }

export function WorkReels({ labels, detail, thumbnails, onPlay }: Props) {
  return <section className="mp-work-section">
    <h2>{labels.title} <small>{detail.videos.length}</small></h2>
    <div className="mp-work-reels">
      {detail.videos.map(({ entry, subtitleEntryIds, history }) => {
        const duration = history?.durationMs ?? null;
        const finished = duration !== null && (history!.positionMs >= duration || history!.status === "completed");
        const progress = duration ? Math.min(100, history!.positionMs / duration * 100) : 0;
        return <div className="mp-work-reel" key={entry.id}>
          <span className="mp-work-reel-thumb" data-work-thumbnail={entry.id}>
            {thumbnails.get(entry.id) ? <Thumb className="mp-thumb-contents" src={thumbnails.get(entry.id)} alt="" fade={false} loading="eager" style={{ opacity: undefined }} /> : <span className="mp-work-reel-ph"><Icon name="video" size={20} /></span>}
            {progress > 0 && <i style={{ "--work-progress": `${progress}%` } as React.CSSProperties} />}
          </span>
          <span className="mp-work-reel-copy">
            <span className="mp-work-reel-name mp-text-truncate" title={entry.name}>{entry.name}</span>
            <span className="mp-work-reel-sub">
              {subtitleEntryIds.length > 0 && <span className="mp-work-subtitle">{labels.subtitle}</span>}
              {finished ? <span>{labels.finished}</span> : history && history.positionMs > 0 ? <span>{labels.seen(formatWorkTime(history.positionMs))}</span> : null}
            </span>
          </span>
          <span className="mp-work-reel-numbers">
            {duration !== null && <span>{formatWorkTime(duration)}</span>}
            {entry.sizeBytes !== null && <span>{formatByteSize(entry.sizeBytes, "file", "", { compact: true })}</span>}
          </span>
          <button type="button" className="mp-work-reel-play" aria-label={labels.playAria(entry.name)} onClick={() => onPlay(entry.id)}><Icon name="play" size={16} /></button>
        </div>;
      })}
    </div>
  </section>;
}
