import type { LibraryPort } from "../../domain/library";
import { LIBRARY_IMPORT_FAILED, LIBRARY_ROOTS_CHANGED, LIBRARY_ROOTS_OPTIMISTIC } from "../../domain/library";
import { zhCN } from "../../locales/zh-CN";
import { setLibraryImportState } from "./libraryImportStatus";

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
