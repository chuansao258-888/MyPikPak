import type { LibraryPort, LibraryWork } from "../../../domain/library";

/** The most ids `library_work_details` takes. */
const NAMES_LIMIT = 500;

/** F7: the names of works that no list of the app has, from the local database. */
// reuse-ignore: reads library_work_details in pages of ids; LibraryWork is the type it returns
export async function readWorkNames(port: LibraryPort, expectedSessionId: string, folderIds: readonly string[]): Promise<LibraryWork[]> {
  const works: LibraryWork[] = [];
  for (let start = 0; start < folderIds.length; start += NAMES_LIMIT) {
    const details = await port.workDetails({ expectedSessionId, folderIds: folderIds.slice(start, start + NAMES_LIMIT) });
    for (const { folderId, state, code, manualCode, title, releaseDate } of details) {
      works.push({
        folderId, rootId: "", state, visible: true, code, manualCode, title, releaseDate, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0,
      });
    }
  }
  return works;
}
