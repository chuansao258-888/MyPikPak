import { callIpc } from "./client";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { commands, type LibraryChangedDto, type LibraryScrapeProgressDto, type LibraryWriteProgressDto_Serialize } from "./generated/bindings";
import type { LibraryChanged, LibraryEntityKind, LibraryPort, LibrarySubtitleStatus, LibraryWork } from "../domain/library";

const STATE_BY_WIRE: Record<string, LibraryWork["state"]> = {
  unscraped: "unscraped",
  nocode: "noCode",
  scraped: "scraped",
  nfo: "nfo",
  nfoinvalid: "nfoInvalid",
  failed: "failed",
  missing: "missing",
  outside: "outside",
};

function parseState(state: string): LibraryWork["state"] {
  return STATE_BY_WIRE[state] ?? "unscraped";
}

export function createLibraryAdapter(): { libraryPort: LibraryPort } {
  const libraryPort: LibraryPort = {
    scrapePreview: (input) => callIpc(() => commands.libraryScrapePreview(input)),
    scrapeChoose: (input) => callIpc(() => commands.libraryScrapeChoose(input)).then(() => undefined),
    scrapeCancel: (input) => callIpc(() => commands.libraryScrapeCancel(input)).then(() => undefined),
    scrapeCommit: (input) => callIpc(() => commands.libraryScrapeCommit(input)),
    subtitleEnqueue: (input) => callIpc(() => commands.librarySubtitleEnqueue(input)).then(() => undefined),
    subtitleStatus: (input) => callIpc(() => commands.librarySubtitleStatus(input))
      .then((list) => list.map((item) => ({ ...item, state: item.state as LibrarySubtitleStatus["state"] }))),
    writeOpsList: (input) => callIpc(() => commands.libraryWriteOpsList(input)),
    writeRetry: (input) => callIpc(() => commands.libraryWriteRetry(input)).then(() => undefined),
    writeDiscard: (input) => callIpc(() => commands.libraryWriteDiscard(input)).then(() => undefined),
    onScrapeProgress: (handler) => getCurrentWebviewWindow().listen<LibraryScrapeProgressDto>(
      "library://scrape-progress", ({ payload }) => handler(payload),
    ),
    onWriteProgress: (handler) => getCurrentWebviewWindow().listen<LibraryWriteProgressDto_Serialize>(
      "library://write-progress", ({ payload }) => handler(payload),
    ),
    onLibraryChanged: (handler) => getCurrentWebviewWindow().listen<LibraryChangedDto>(
      "library://changed", ({ payload }) => handler(payload as LibraryChanged),
    ),
    rootsList: (input) =>
      callIpc(() => commands.libraryRootsList(input)).then((roots) =>
        roots.map((root) => ({ ...root, contentKind: "jav" as const })),
      ),
    rootsImport: (input) => callIpc(() => commands.libraryRootsImport(input)),
    rootsMergeCount: (input) => callIpc(() => commands.libraryRootsMergeCount(input)),
    rootRemove: (input) => callIpc(() => commands.libraryRootRemove(input)).then(() => undefined),
    rootsContains: (input) => callIpc(() => commands.libraryRootsContains(input)),
    worksPage: (input) =>
      callIpc(() => commands.libraryWorksPage(input)).then((page) => ({
        ...page,
        works: page.works.map((work) => ({ ...work, state: parseState(work.state) })),
      })),
    facets: (input) => callIpc(() => commands.libraryFacets(input)),
    entitiesPage: (input) => callIpc(() => commands.libraryEntitiesPage({ ...input, cursor: input.cursor ?? null, limit: input.limit ?? 200 }))
      .then((page) => ({ ...page, items: page.items.map((item) => ({ ...item, kind: item.kind as LibraryEntityKind })) })),
    workDetail: (input) => callIpc(() => commands.libraryWorkDetail(input)).then((detail) => ({ ...detail, state: parseState(detail.state) })),
    workDetails: (input) => callIpc(() => commands.libraryWorkDetails(input))
      .then((details) => details.map((detail) => ({ ...detail, state: parseState(detail.state) }))),
    tagsEdit: (input) => callIpc(() => commands.libraryTagsEdit(input)),
    tagRename: (input) => callIpc(() => commands.libraryTagRename(input)),
    tagDelete: (input) => callIpc(() => commands.libraryTagDelete(input)),
    syncNow: (input) => callIpc(() => commands.librarySyncNow(input)).then(() => undefined),
    setManualCode: (input) => callIpc(() => commands.librarySetManualCode(input)).then(() => undefined),
  };
  return { libraryPort };
}
