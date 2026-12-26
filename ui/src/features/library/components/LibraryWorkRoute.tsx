import { cloneElement, isValidElement, useState, type ReactElement, type ReactNode } from "react";
import { Button, Input, MenuItem, NoticeCard } from "../../../components";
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
  saveCode: (code: string | null) => Promise<"ok" | "invalid" | "failed">;
  metadataSection?: ReactNode;
  /** LUR2-4/R3: 影库 / … / <work> from the navigation stack. */
  trail: readonly LibraryTrailCrumb[];
  onTrail: (target: LibraryTrailTarget) => void;
  onBack?: () => void;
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
 *  path; the back button (UI-78), crumbs, Alt+←, Esc and mouse-back return. */
export function LibraryWorkRoute({
  work,
  job,
  saveCode,
  metadataSection,
  trail,
  onTrail,
  onBack,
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
  const [codeError, setCodeError] = useState<string | null>(null);
  const text = zhCN.library.scrape;
  // UI-23: the editor opens in the 番号 row itself with one 40 px height for field and buttons.
  const codeForm = editing ? (
    <form className="mp-library-code" onSubmit={(event) => {
      event.preventDefault();
      if (saving) return;
      setCodeError(null);
      setSaving(true);
      void saveCode(code.trim() || null).then((result) => {
        setSaving(false);
        if (result === "ok") setEditing(false);
        else if (result === "invalid") setCodeError(text.codeInvalid);
      });
    }}>
      <div className="mp-library-code-field">
        <Input autoFocus aria-label={text.manual} value={code} aria-invalid={codeError ? true : undefined}
          onChange={(event) => { setCode(event.target.value); if (codeError) setCodeError(null); }}
          onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); setEditing(false); setCodeError(null); } }} />
        {codeError ? <NoticeCard tone="error" message={codeError} /> : null}
      </div>
      <div className="mp-library-code-actions">
        <Button type="submit" variant="primary" pending={saving}>{text.save}</Button>
        <Button onClick={() => { setEditing(false); setCodeError(null); }}>{text.cancel}</Button>
      </div>
    </form>
  ) : null;
  const canInjectEditor = isValidElement(metadataSection);
  return (
    <>
      <div className="mp-work-route-bar">
        <LibraryTrail crumbs={trail} onSelect={onTrail} onBack={onBack} />
      </div>
      <WorkPage
        labels={zhCN.shell.works.workPage}
        extraActions={!canInjectEditor ? codeForm : null}
        moreActions={(run) => <>
          <MenuItem disabled={saving || job.busy || job.open}
            onClick={() => run(() => void job.startPreview([work]))}>
            {work.state === "scraped" || work.state === "nfo" ? text.again : text.start}
          </MenuItem>
          <MenuItem disabled={saving || job.busy}
            onClick={() => run(() => void job.findSubtitle([work.folderId]))}>
            {text.findSubtitle}
          </MenuItem>
          <MenuItem disabled={saving || job.open} onClick={() => run(() => {
            setCode(work.manualCode ?? work.code ?? "");
            setCodeError(null);
            setEditing(true);
          })}>{text.manual}</MenuItem>
        </>}
        metadataSection={<>
          <IncompleteWrites job={job} folderId={work.folderId} />
          {canInjectEditor && codeForm
            ? cloneElement(metadataSection as ReactElement<{ manualCodeEditor?: ReactNode }>, { manualCodeEditor: codeForm })
            : metadataSection}
        </>}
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
