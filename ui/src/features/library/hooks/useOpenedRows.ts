import { useCallback, type Dispatch, type SetStateAction } from "react";
import type { LibraryWork } from "../../../domain/library";

export type OpenedRows = ReadonlyMap<string, LibraryWork>;
export const NO_OPENED_ROWS: OpenedRows = new Map();

interface Options {
  works: readonly LibraryWork[];
  setWorks: Dispatch<SetStateAction<LibraryWork[]>>;
  /** The open work; its row is kept for the rest of the session. */
  selectedWork: string | null;
  /** The state of the page: the crumbs name a work from it before this hook runs. */
  kept: OpenedRows;
  setKept: Dispatch<SetStateAction<OpenedRows>>;
}

/** V1: a reload brings the first page only, so the list can lose the row of an open work, or of one
 *  that waits behind an actor page. The last row that was seen answers for it then. */
export function useOpenedRows({ works, setWorks, selectedWork, kept, setKept }: Options) {
  const listed = selectedWork === null ? undefined : works.find((work) => work.folderId === selectedWork);
  if (listed && kept.get(listed.folderId) !== listed) setKept(new Map(kept).set(listed.folderId, listed));
  const patchRow = useCallback((folderId: string, change: (work: LibraryWork) => LibraryWork) => {
    setWorks((list) => list.map((work) => work.folderId === folderId ? change(work) : work));
    setKept((rows) => {
      const row = rows.get(folderId);
      return row ? new Map(rows).set(folderId, change(row)) : rows;
    });
  }, [setKept, setWorks]);
  return { listed: listed !== undefined, openedWork: listed ?? (selectedWork === null ? undefined : kept.get(selectedWork)), patchRow };
}
