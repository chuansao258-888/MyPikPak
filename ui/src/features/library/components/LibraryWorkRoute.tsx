import { useState, type ReactNode } from "react";
import { Button, Input } from "../../../components";
import type { ScrapeJob } from "../hooks/useScrapeJob";
import { IncompleteWrites } from "./ScrapePanel";
import type { DriveEntry } from "../../../domain/drive";
import type { WorkDetail, WorkSummary } from "../../../domain/collectionWorks";
import type { LibraryWork } from "../../../domain/library";
import type { LibraryTrailCrumb, LibraryTrailTarget } from "../hooks/useWorkRoute";
import { WorkPage } from "../../../components/works/WorkPage";
import { zhCN } from "../../../locales/zh-CN";
import { LibraryTrail } from "./LibraryTrail";

interface Props {
  job: ScrapeJob;
  saveCode: (code: string | null) => Promise<void>;
  metadataSection?: ReactNode;
  /** LUR2-4/R3: 影库 / … / <work> from the navigation stack. */
  trail: readonly LibraryTrailCrumb[];
  onTrail: (target: LibraryTrailTarget) => void;
  work: LibraryWork;
  folder: DriveEntry;
  detail: WorkDetail | null;
  summary?: WorkSummary;
  thumbnails: ReadonlyMap<string, string>;
  onVisibleThumbnails: (entries: DriveEntry[]) => void;
  onPlay: (videoEntry: { id: string; name: string; category: string }, autoResume?: boolean) => void;
  onSetCover: (imageEntryId: string | null) => void;
  /** R-LIB2: the same reveal / download / add-to-collection path as 片单. */
  onRevealWorkFolder?: (folderId: string) => void;
  onDownloadWork?: (entries: DriveEntry[]) => void;
  onAddWorkToCollection?: (folderId: string) => void;
  onOpenStill?: (entry: DriveEntry) => void;
}

/** LIB-B17/LUR2-4: opening a work renders the shared WorkPage under the real
 *  path; the old BackButton is gone — crumbs, Alt+←, Esc and mouse-back return. */
export function LibraryWorkRoute({
  work,
  job,
  saveCode,
  metadataSection,
  trail,
  onTrail,
  folder,
  detail,
  summary,
  thumbnails,
  onVisibleThumbnails,
  onPlay,
  onSetCover,
  onRevealWorkFolder,
  onDownloadWork,
  onAddWorkToCollection,
  onOpenStill,
}: Props) {
  const [editing, setEditing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [code, setCode] = useState("");
  const text = zhCN.library.scrape;
  return (
    <>
      <div className="mp-work-route-bar">
        <LibraryTrail crumbs={trail} onSelect={onTrail} />
      </div>
      <WorkPage
        labels={zhCN.shell.works.workPage}
        extraActions={<>
          <IncompleteWrites job={job} folderId={work.folderId} />
          {editing && <form className="mp-library-code" onSubmit={(event) => {
            event.preventDefault();
            if (saving) return;
            setEditing(false);
            setSaving(true);
            void saveCode(code.trim() || null).finally(() => setSaving(false));
          }}>
            <Input autoFocus aria-label={text.manual} value={code} onChange={(event) => setCode(event.target.value)}
              onKeyDown={(event) => { if (event.key === "Escape") setEditing(false); }} />
            <Button size="sm" type="submit" variant="primary">{text.save}</Button>
            <Button size="sm" onClick={() => setEditing(false)}>{text.cancel}</Button>
          </form>}
        </>}
        moreActions={(run) => <>
          <button type="button" role="menuitem" disabled={saving || job.busy || job.open}
            onClick={() => run(() => void job.startPreview([work]))}>
            {work.state === "scraped" || work.state === "nfo" ? text.again : text.start}
          </button>
          <button type="button" role="menuitem" disabled={saving || job.busy}
            onClick={() => run(() => void job.findSubtitle([work.folderId]))}>
            {text.findSubtitle}
          </button>
          <button type="button" role="menuitem" disabled={saving || job.open} onClick={() => run(() => {
            setCode(work.manualCode ?? work.code ?? "");
            setEditing(true);
          })}>{text.manual}</button>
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
        onReveal={() => onRevealWorkFolder?.(work.folderId)}
        onRevealEntry={(entry) => onRevealWorkFolder?.(entry.id)}
        onDownload={() => onDownloadWork?.([folder])}
        onAdd={() => onAddWorkToCollection?.(work.folderId)}
        onOpenStill={(entry) => onOpenStill?.(entry)}
        onSetCover={onSetCover}
        onAlsoIn={() => undefined}
      />
    </>
  );
}
