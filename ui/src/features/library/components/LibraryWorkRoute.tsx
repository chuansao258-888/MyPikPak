import type { DriveEntry } from "../../../domain/drive";
import type { WorkDetail, WorkSummary } from "../../../domain/collectionWorks";
import type { LibraryWork } from "../../../domain/library";
import { WorkPage } from "../../../components/works/WorkPage";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  work: LibraryWork;
  folder: DriveEntry;
  detail: WorkDetail | null;
  summary?: WorkSummary;
  thumbnails: ReadonlyMap<string, string>;
  onVisibleThumbnails: (entries: DriveEntry[]) => void;
  onBack: () => void;
  onPlay: (videoEntry: { id: string; name: string; category: string }, autoResume?: boolean) => void;
  onSetCover: (imageEntryId: string | null) => void;
}

/** LIB-B17: opening a work renders the shared WorkPage with the
 *  「影库 / 作品 / <name>」 breadcrumb over the wall. */
export function LibraryWorkRoute({
  work,
  folder,
  detail,
  summary,
  thumbnails,
  onVisibleThumbnails,
  onBack,
  onPlay,
  onSetCover,
}: Props) {
  const name = work.title ?? work.manualCode ?? work.code ?? folder.name;
  return (
    <>
      <div className="mp-work-route-bar">
        <button type="button" className="mp-cinema-back" aria-label="返回作品列表" onClick={onBack}>
          ‹
        </button>
        <nav aria-label="面包屑">
          <span>
            <button type="button" onClick={onBack}>
              {zhCN.library.title}
            </button>
          </span>
          <span aria-hidden="true"> / </span>
          <span>
            <button type="button" onClick={onBack}>
              作品
            </button>
          </span>
          <span aria-hidden="true"> / </span>
          <span>
            <button aria-current="page">{name}</button>
          </span>
        </nav>
      </div>
      <WorkPage
        folder={folder}
        detail={detail}
        summary={summary}
        thumbnails={thumbnails}
        onVisibleThumbnails={onVisibleThumbnails}
        onPlay={(id, autoResume) => {
          const video = detail?.videos.find((item) => item.entry.id === id)?.entry;
          if (video) {
            onPlay(video, autoResume);
          }
        }}
        onReveal={() => undefined}
        onDownload={() => undefined}
        onAdd={() => undefined}
        onOpenStill={() => undefined}
        onSetCover={onSetCover}
        onRemove={() => undefined}
        onAlsoIn={() => undefined}
      />
    </>
  );
}
