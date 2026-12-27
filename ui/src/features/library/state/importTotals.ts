import type { LibraryPort, LibrarySort } from "../../../domain/library";

export async function libraryImportTotals(libraryPort: LibraryPort, sessionId: string, sort: LibrarySort) {
  const [all, unscraped] = await Promise.all([
    libraryPort.worksPage({ expectedSessionId: sessionId, filter: { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }, sort, limit: 1 }),
    libraryPort.worksPage({ expectedSessionId: sessionId, filter: { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: "unscraped", subtitle: null }, sort, limit: 1 }),
  ]);
  return { works: all.total ?? 0, unscraped: unscraped.total ?? 0 };
}
