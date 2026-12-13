import { callIpc } from "./client";
import { commands } from "./generated/bindings";
import type { LibraryPort, LibraryWork } from "../domain/library";

function parseState(state: string): LibraryWork["state"] {
  const values: Record<string, LibraryWork["state"]> = { unscraped: "unscraped", nocode: "noCode", scraped: "scraped", nfo: "nfo", nfoinvalid: "nfoInvalid", failed: "failed", missing: "missing", outside: "outside" };
  return values[state] ?? "unscraped";
}

export function createLibraryAdapter(): { libraryPort: LibraryPort } {
  return { libraryPort: {
    rootsList: (input) => callIpc(() => commands.libraryRootsList(input)).then((roots) => roots.map((root) => ({ ...root, contentKind: "jav" as const }))),
    rootsImport: (input) => callIpc(() => commands.libraryRootsImport(input)),
    rootRemove: (input) => callIpc(() => commands.libraryRootRemove(input)).then(() => undefined),
    rootsContains: (input) => callIpc(() => commands.libraryRootsContains(input)),
    worksPage: (input) => callIpc(() => commands.libraryWorksPage(input)).then((page) => ({ ...page, works: page.works.map((work) => ({ ...work, state: parseState(work.state) })) })),
    facets: (input) => callIpc(() => commands.libraryFacets(input)),
    syncNow: (input) => callIpc(() => commands.librarySyncNow(input)),
    setManualCode: (input) => callIpc(() => commands.librarySetManualCode(input)).then(() => undefined),
  } };
}
