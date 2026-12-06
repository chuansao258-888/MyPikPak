import type { WorkDetail } from "../../../../domain/collectionWorks";
import { Icon } from "../../../../components/Icon";
import { formatByteSize } from "../../../../domain/format";

export function formatWorkTime(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const seconds = String(total % 60).padStart(2, "0");
  const minutes = Math.floor(total / 60);
  if (minutes >= 60) return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, "0")}:${seconds}`;
  return `${minutes}:${seconds}`;
}

interface Props { detail: WorkDetail; thumbnails: ReadonlyMap<string, string>; onPlay: (id: string) => void }

export function WorkReels({ detail, thumbnails, onPlay }: Props) {
  return <section className="mp-work-section">
    <h2>视频 <small>{detail.videos.length}</small></h2>
    <div className="mp-work-reels">
      {detail.videos.map(({ entry, subtitleEntryIds, history }) => {
        const duration = history?.durationMs ?? null;
        const finished = duration !== null && (history!.positionMs >= duration || history!.status === "completed");
        const progress = duration ? Math.min(100, history!.positionMs / duration * 100) : 0;
        return <div className="mp-work-reel" key={entry.id}>
          <span className="mp-work-reel-thumb" data-work-thumbnail={entry.id}>
            {thumbnails.get(entry.id) ? <img src={thumbnails.get(entry.id)} alt="" /> : <span className="mp-work-reel-ph"><Icon name="video" size={20} /></span>}
            {progress > 0 && <i style={{ "--work-progress": `${progress}%` } as React.CSSProperties} />}
          </span>
          <span className="mp-work-reel-copy">
            <span className="mp-work-reel-name">{entry.name}</span>
            <span className="mp-work-reel-sub">
              {subtitleEntryIds.length > 0 && <span className="mp-work-subtitle">字幕</span>}
              {finished ? <span>已看完</span> : history && history.positionMs > 0 ? <span>看到 {formatWorkTime(history.positionMs)}</span> : null}
            </span>
          </span>
          <span className="mp-work-reel-numbers">
            {duration !== null && <span>{formatWorkTime(duration)}</span>}
            {entry.sizeBytes !== null && <span>{formatByteSize(entry.sizeBytes, "file", "", { compact: true })}</span>}
          </span>
          <button type="button" className="mp-work-reel-play" aria-label={`播放${entry.name}`} onClick={() => onPlay(entry.id)}><Icon name="play" size={16} /></button>
        </div>;
      })}
    </div>
  </section>;
}