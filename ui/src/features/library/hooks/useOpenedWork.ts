import { useCallback, useEffect, useMemo, useRef, useState, type Dispatch, type SetStateAction } from "react";
import type { LibraryEntityRef, LibraryPort, LibraryWork, LibraryWorkDetail } from "../../../domain/library";
import { isRefusedInputError } from "../../../domain/portError";
import type { CollectionWorksPort, WorkDetail } from "../../../domain/collectionWorks";
import { zhCN } from "../../../locales/zh-CN";
import { useWorkDetail } from "../../../components/works/useWorkDetail";
import { useOpenedRows, type OpenedRows } from "./useOpenedRows";
import type { ScrapeJobActions } from "../scrapeJob";

interface CoverOverride {
  folderId: string;
  entryId: string | null;
  modifiedAt: string | null;
}

interface Options {
  libraryPort: LibraryPort;
  sessionId: string;
  selectedWork: string | null;
  job: Pick<ScrapeJobActions, "refreshSubtitleStatus">;
  worksPort?: CollectionWorksPort;
  subscribeChanges?: (
    input: { expectedSessionId: string },
    onEvent: (event: { parents: (string | null)[] }) => void,
  ) => () => void;
  works: LibraryWork[];
  /** How often the list was read, see useLibraryWorks. */
  reads: number;
  setWorks: Dispatch<SetStateAction<LibraryWork[]>>;
  openedRows: OpenedRows;
  setOpenedRows: Dispatch<SetStateAction<OpenedRows>>;
  setPageError: (message: string) => void;
  refreshSummary: (folderId: string) => void;
}

// reuse-ignore: hook that calls CollectionWorksPort; the match is its own parameter type
export function useOpenedWork({
  libraryPort,
  sessionId,
  selectedWork,
  job,
  worksPort,
  subscribeChanges,
  works,
  reads,
  setWorks,
  openedRows,
  setOpenedRows,
  setPageError,
  refreshSummary,
}: Options) {
  const [detail, setDetail] = useState<LibraryWorkDetail | null>(null);
  const [detailError, setDetailError] = useState("");
  const [coverOverride, setCoverOverride] = useState<CoverOverride | null>(null);

  useEffect(() => {
    if (!selectedWork) {
      setDetail(null);
      setDetailError("");
      return;
    }
    setDetailError("");
    // SCRX R14: load the subtitle job state for the work page's subtitle row.
    void job.refreshSubtitleStatus([selectedWork]);
  }, [libraryPort, selectedWork, sessionId]);

  useEffect(() => { setCoverOverride(null); }, [selectedWork]);

  const collectionWorkDetail = useWorkDetail(worksPort, sessionId, selectedWork, subscribeChanges);
  const refreshFiles = useCallback((folderId: string) => {
    if (folderId === selectedWork) collectionWorkDetail.refresh();
  }, [collectionWorkDetail.refresh, selectedWork]);
  const { listed, openedWork, patchRow } = useOpenedRows({ works, setWorks, selectedWork, kept: openedRows, setKept: setOpenedRows });

  const [revision, setRevision] = useState(0);
  /** The number of the last question for details; the answer to an older one is dropped. */
  const asked = useRef(0);

  /** G4: a tag edit of a work is finished. Details that were asked for before it have the old tags: those that
   *  are still on their way are dropped, those that are here get the new tags, and the details are read again. */
  const tagsSaved = useCallback((folderId: string, tags: LibraryEntityRef[]) => {
    asked.current += 1;
    setDetail((current) => current?.folderId === folderId ? { ...current, tags } : current);
    setRevision((value) => value + 1);
  }, []);

  // Q13: a list that was read again, e.g. after a scrape, means that people, tags, facts, cover and files of the
  // open work may be new as well. A row that only changed, e.g. by a new number, means nothing of that (G3).
  // This line is for the files; those of a work that is just being opened are read by useWorkDetail itself.
  useEffect(() => { if (reads > 0 && selectedWork) collectionWorkDetail.refresh(); }, [reads]);

  // What is shown stays until the answer is there, also when the read fails.
  // The number of the user stays out: only saveCode changes it, and an answer from before a save would bring
  // the old one back.
  useEffect(() => {
    const question = ++asked.current;
    if (!selectedWork) return;
    void libraryPort.workDetail({ expectedSessionId: sessionId, folderId: selectedWork })
      .then((value) => {
        if (question !== asked.current) return;
        setDetailError("");
        setDetail((current) => current?.folderId === value.folderId ? { ...value, manualCode: current.manualCode } : value);
        // F5: a list without the open work, e.g. 未刮削 after a scrape, says nothing about it; its details do.
        const { title, code, releaseDate, state } = value;
        if (!listed) patchRow(selectedWork, (work) => ({ ...work, title, code, releaseDate, state }));
      })
      .catch(() => { if (question === asked.current) setDetailError(zhCN.library.entities.loadFailed); });
  }, [libraryPort, reads, revision, selectedWork, sessionId]);

  // H0-L32: 设为封面 shows the chosen still immediately; a failure rolls back.
  const openedDetail: WorkDetail | null = useMemo(() => {
    const base = collectionWorkDetail.detail;
    if (!base || coverOverride?.folderId !== base.folderId) return base;
    return {
      ...base,
      cover: coverOverride.entryId
        ? { entryId: coverOverride.entryId, modifiedAt: coverOverride.modifiedAt, source: "manual" as const }
        : null,
    };
  }, [collectionWorkDetail.detail, coverOverride]);

  const saveCode = async (code: string | null): Promise<"ok" | "invalid" | "failed"> => {
    if (!selectedWork) return "ok";
    setPageError("");
    const previous = openedWork?.manualCode ?? null;
    const show = (manualCode: string | null) => {
      patchRow(selectedWork, (work) => ({ ...work, manualCode }));
      // Another work may be open by now: its details are not touched.
      setDetail((current) => current?.folderId === selectedWork ? { ...current, manualCode } : current);
    };
    show(code);
    try {
      await libraryPort.setManualCode({ expectedSessionId: sessionId, folderId: selectedWork, code });
      // A list that was read while the number was being saved may have brought the old one back.
      show(code);
      return "ok";
    } catch (raw) {
      // G3: only the number goes back; the rest may have been read again meanwhile.
      show(previous);
      // LC-40: a refused code keeps the field open with its own message under it.
      if (isRefusedInputError(raw)) return "invalid";
      setPageError(zhCN.library.scrape.saveFailed);
      return "failed";
    }
  };

  const onSetCover = (imageEntryId: string | null) => {
    if (!worksPort || !selectedWork) {
      return;
    }
    // H0-L32/UX-01: the cover changes in the same frame; a failed
    // write restores the previous cover and reports in the page.
    const previous = coverOverride;
    setPageError("");
    const still = collectionWorkDetail.detail?.stills.find((entry) => entry.id === imageEntryId);
    const chosen: CoverOverride = { folderId: selectedWork, entryId: imageEntryId, modifiedAt: still?.modifiedAt ?? null };
    setCoverOverride(chosen);
    void worksPort
      .setWorkCover({ expectedSessionId: sessionId, folderId: selectedWork, imageEntryId })
      .then(() => {
        collectionWorkDetail.refresh();
        refreshSummary(selectedWork);
      })
      .catch(() => {
        // Another work, or a newer choice on this one, may have its own cover by now.
        setCoverOverride((current) => current === chosen ? previous : current);
        setPageError(zhCN.library.metadata.coverFailed);
      });
  };

  return {
    // The details of the work before are no answer for this one, least of all when its own read fails.
    detail: detail?.folderId === selectedWork ? detail : null,
    detailError,
    collectionDetail: collectionWorkDetail.detail,
    openedWork,
    openedDetail,
    tagsSaved,
    saveCode,
    onSetCover,
    refreshFiles,
  };
}
