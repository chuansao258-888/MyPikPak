import { useEffect, useMemo, useState, type Dispatch, type SetStateAction } from "react";
import type { LibraryPort, LibraryWork, LibraryWorkDetail } from "../../../domain/library";
import type { CollectionWorksPort, WorkDetail } from "../../../domain/collectionWorks";
import { zhCN } from "../../../locales/zh-CN";
import { useWorkDetail } from "../../../components/works/useWorkDetail";
import type { ScrapeJob } from "./useScrapeJob";

interface CoverOverride {
  folderId: string;
  entryId: string | null;
  modifiedAt: string | null;
}

interface Options {
  libraryPort: LibraryPort;
  sessionId: string;
  selectedWork: string | null;
  job: ScrapeJob;
  worksPort?: CollectionWorksPort;
  works: LibraryWork[];
  setWorks: Dispatch<SetStateAction<LibraryWork[]>>;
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
  works,
  setWorks,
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
    let live = true;
    setDetailError("");
    void libraryPort.workDetail({ expectedSessionId: sessionId, folderId: selectedWork })
      .then((value) => { if (live) setDetail(value); })
      .catch(() => { if (live) setDetailError(zhCN.library.entities.loadFailed); });
    // SCRX R14: load the subtitle job state for the work page's subtitle row.
    void job.refreshSubtitleStatus([selectedWork]);
    return () => { live = false; };
  }, [libraryPort, selectedWork, sessionId]);

  useEffect(() => { setCoverOverride(null); }, [selectedWork]);

  const collectionWorkDetail = useWorkDetail(worksPort, sessionId, selectedWork);
  const openedWork = selectedWork
    ? works.find((item) => item.folderId === selectedWork)
    : undefined;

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

  const saveCode = async (code: string | null) => {
    if (!selectedWork) return;
    setPageError("");
    const previous = detail;
    setWorks((list) => list.map((work) => work.folderId === selectedWork ? { ...work, manualCode: code } : work));
    setDetail((current) => current ? { ...current, manualCode: code } : current);
    try {
      await libraryPort.setManualCode({ expectedSessionId: sessionId, folderId: selectedWork, code });
    } catch {
      setWorks((list) => list.map((work) => work.folderId === selectedWork ? openedWork ?? work : work));
      setDetail(previous);
      setPageError(zhCN.library.scrape.saveFailed);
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
    setCoverOverride({ folderId: selectedWork, entryId: imageEntryId, modifiedAt: still?.modifiedAt ?? null });
    void worksPort
      .setWorkCover({ expectedSessionId: sessionId, folderId: selectedWork, imageEntryId })
      .then(() => {
        collectionWorkDetail.refresh();
        refreshSummary(selectedWork);
      })
      .catch(() => {
        setCoverOverride(previous);
        setPageError(zhCN.library.metadata.coverFailed);
      });
  };

  return {
    detail,
    detailError,
    collectionDetail: collectionWorkDetail.detail,
    openedWork,
    openedDetail,
    saveCode,
    onSetCover,
  };
}
