import type { LibraryPort } from "../../domain/library";
import { zhCN } from "../../locales/zh-CN";
import { setLibraryImportState } from "./libraryImportStatus";
import type { LibrarySort } from "../../domain/library";

export const LIBRARY_ROOTS_CHANGED = "mypikpak:library-roots-changed";
export const LIBRARY_ROOTS_OPTIMISTIC = "mypikpak:library-roots-optimistic";
export const LIBRARY_IMPORT_FAILED = "mypikpak:library-import-failed";

interface Deps {
  libraryPort: LibraryPort;
  sessionId: string;
  onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
  dispatch?: (event: Event) => void;
}

function isDriveNotFound(error: unknown) {
  return typeof error === "object" && error !== null && "code" in error &&
    ((error as { code?: unknown }).code === "DriveNotFound" || (error as { code?: unknown }).code === "drive_not_found");
}

export async function libraryImportTotals(libraryPort: LibraryPort, sessionId: string, sort: LibrarySort) {
  const [all, unscraped] = await Promise.all([
    libraryPort.worksPage({ expectedSessionId: sessionId, filter: { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null }, sort, limit: 1 }),
    libraryPort.worksPage({ expectedSessionId: sessionId, filter: { actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped" }, sort, limit: 1 }),
  ]);
  return { works: all.total, unscraped: unscraped.total };
}

/** LIB-B27: the Files menu and Library page share this optimistic import path. */
export async function importFoldersToLibrary(
  { libraryPort, sessionId, onPublishFeedback, dispatch }: Deps,
  folderIds: string[],
): Promise<void> {
  if (!folderIds.length) return;
  const emit = dispatch ?? ((event: Event) => window.dispatchEvent(event));
  emit(new CustomEvent(LIBRARY_ROOTS_OPTIMISTIC, { detail: { folderIds } }));
  setLibraryImportState(sessionId, "indexing");
  try {
    await libraryPort.rootsImport({ expectedSessionId: sessionId, folderIds, contentKind: "jav" });
    emit(new Event(LIBRARY_ROOTS_CHANGED));
  } catch (error) {
    emit(new Event(LIBRARY_ROOTS_CHANGED));
    emit(new CustomEvent(LIBRARY_IMPORT_FAILED, { detail: { message: isDriveNotFound(error) ? zhCN.library.importNotIndexed : zhCN.library.importFailed } }));
    setLibraryImportState(sessionId, "idle");
    const message = isDriveNotFound(error) ? zhCN.library.importNotIndexed : zhCN.library.importFailed;
    onPublishFeedback(message, "alert");
  }
}
