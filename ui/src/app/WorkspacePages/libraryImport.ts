import type { LibraryPort } from "../../domain/library";
import { zhCN } from "../../locales/zh-CN";

const EMPTY_FILTER = {
  actorIds: [] as number[],
  directorIds: [] as number[],
  tagIds: [] as number[],
  seriesId: null,
  studioId: null,
  labelId: null,
  state: null,
} as const;

export const LIBRARY_ROOTS_CHANGED = "mypikpak:library-roots-changed";
export const LIBRARY_ROOTS_OPTIMISTIC = "mypikpak:library-roots-optimistic";
export const LIBRARY_IMPORT_FAILED = "mypikpak:library-import-failed";

interface Deps {
  libraryPort: LibraryPort;
  sessionId: string;
  onPublishFeedback: (message: string, icon?: "check" | "alert") => void;
  dispatch?: (event: Event) => void;
}

/** Files-menu 「导入到影库」: optimistic same-frame root add (UX-01), then the
 *  real import; on failure the optimistic rows roll back via the changed
 *  event and the alert feedback reports the in-page error. */
export async function importFoldersToLibrary(
  { libraryPort, sessionId, onPublishFeedback, dispatch }: Deps,
  folderIds: string[],
): Promise<void> {
  if (folderIds.length === 0) return;
  const emit = dispatch ?? ((event: Event) => window.dispatchEvent(event));
  emit(
    new CustomEvent(LIBRARY_ROOTS_OPTIMISTIC, { detail: { folderIds } }),
  );
  try {
    const result = await libraryPort.rootsImport({
      expectedSessionId: sessionId,
      folderIds,
      contentKind: "jav",
    });
    emit(new Event(LIBRARY_ROOTS_CHANGED));
    try {
      await libraryPort.syncNow({ expectedSessionId: sessionId });
    } catch {
      /* the index observer performs the same refresh */
    }
    onPublishFeedback(zhCN.library.importedRoots(result.added), "check");
    const page = await libraryPort.worksPage({
      expectedSessionId: sessionId,
      filter: { ...EMPTY_FILTER },
      sort: "added",
      limit: 96,
    });
    const unscraped = page.works.filter(
      (work) => work.state === "unscraped" || work.state === "noCode",
    ).length;
    onPublishFeedback(zhCN.library.discoveredWorks(page.total, unscraped), "check");
  } catch {
    emit(new Event(LIBRARY_ROOTS_CHANGED));
    emit(new CustomEvent(LIBRARY_IMPORT_FAILED, { detail: { message: zhCN.library.importFailed } }));
    onPublishFeedback(zhCN.library.importFailed, "alert");
  }
}
