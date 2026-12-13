import { useState, type ReactNode } from "react";
import { Button } from "../../../components";
import type { ScrapeJob } from "../hooks/useScrapeJob";
import { IncompleteWrites } from "./ScrapePanel";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkDetail, WorkSummary } from "../../../domain/collectionWorks";
import type { LibraryWork } from "../../../domain/library";
import { WorkPage } from "../../../components/works/WorkPage";
import { zhCN } from "../../../locales/zh-CN";

interface Props {
  job: ScrapeJob;
  saveCode: (code: string | null) => Promise<void>;
  metadataSection?: ReactNode;
  middleLabel: string;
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
  job,
  saveCode,
  metadataSection,
  middleLabel,
  folder,
  detail,
  summary,
  thumbnails,
  onVisibleThumbnails,
  onBack,
  onPlay,
  onSetCover,
}: Props) {
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [code, setCode] = useState("");
  const text = zhCN.library.scrape;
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
              {middleLabel}
            </button>
          </span>
          <span aria-hidden="true"> / </span>
          <span>
            <button aria-current="page">{name}</button>
          </span>
        </nav>
      </div>
      <WorkPage
        extraActions={<>
          <IncompleteWrites job={job} folderId={work.folderId} />
          {editing ? <form className="mp-library-code" onSubmit={(event) => {
            event.preventDefault();
            if (saving) return;
            setEditing(false);
            setSaving(true);
            void saveCode(code.trim() || null).finally(() => setSaving(false));
          }}>
            <input autoFocus aria-label={text.manual} value={code} onChange={(event) => setCode(event.target.value)}
              onKeyDown={(event) => { if (event.key === "Escape") setEditing(false); }} />
            <Button size="sm" type="submit" variant="primary">{text.save}</Button>
            <Button size="sm" onClick={() => setEditing(false)}>{text.cancel}</Button>
          </form> : <div className="mp-library-code">
            <Button size="sm" disabled={saving || job.busy || job.open} onClick={() => void job.startPreview([work])}>
              {work.state === "scraped" || work.state === "nfo" ? text.again : text.start}
            </Button>
            <Button size="sm" disabled={saving || job.open} onClick={() => {
              setCode(work.manualCode ?? work.code ?? "");
              setEditing(true);
            }}>{text.manual}</Button>
          </div>}
        </>}
        metadataSection={metadataSection}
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
