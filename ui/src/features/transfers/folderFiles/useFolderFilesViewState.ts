import { useCallback, useEffect, useRef, useState } from "react";
import type { UploadFolderFileFilter } from "../state/folderJobs";

/** Kept view state for the folder files page (triggers re-renders only when the open folder or chip changes). */
export interface TransfersFolderFilesView {
  jobId: string | null;
  filter: UploadFolderFileFilter | null;
}

/** Mutable scroll places kept outside React state so scrolling never re-renders parent trees. */
export interface FolderFilesScrollPlaces {
  scrollTop: number;
  listScrollTop: number;
}

export const EMPTY_FOLDER_FILES_VIEW: TransfersFolderFilesView = {
  jobId: null,
  filter: null,
};

export function createEmptyFolderFilesScroll(): FolderFilesScrollPlaces {
  return { scrollTop: 0, listScrollTop: 0 };
}

export function useFolderFilesViewState(sessionId: string | undefined) {
  const [view, setView] = useState<TransfersFolderFilesView>(EMPTY_FOLDER_FILES_VIEW);
  const scrollRef = useRef<FolderFilesScrollPlaces>(createEmptyFolderFilesScroll());
  const sessionRef = useRef(sessionId);

  useEffect(() => {
    if (sessionRef.current === sessionId) return;
    sessionRef.current = sessionId;
    setView(EMPTY_FOLDER_FILES_VIEW);
    scrollRef.current = createEmptyFolderFilesScroll();
  }, [sessionId]);

  const updateView = useCallback(
    (updater: (prev: TransfersFolderFilesView) => TransfersFolderFilesView) => {
      setView((prev) => updater(prev));
    },
    [],
  );

  return { view, setView: updateView, scrollRef };
}
