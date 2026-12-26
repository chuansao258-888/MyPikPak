import { expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles } from "./guard-helpers";

const HOST = "features/library/scrapeJob/ScrapeJobHost.tsx";
const DEFINITION = "features/library/scrapeJob/useScrapeJob.ts";

/** SCT D1: one job per session. A second caller would run a second look-up and a second line of writes. */
function secondJobs(sources: ReadonlyMap<string, string>): string[] {
  return [...sources].filter(([file, source]) => file !== HOST && file !== DEFINITION && /\buseScrapeJob\s*\(/.test(source)).map(([file]) => file);
}

it("sct_d1_only_the_host_runs_the_scrape_job", () => {
  const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"]));
  expect(sources.get(HOST)).toMatch(/\buseScrapeJob\s*\(/);
  expect(secondJobs(sources)).toEqual([]);
  expect(secondJobs(new Map([["features/library/LibraryPage.tsx", "const job = useScrapeJob({ port });"]]))).toEqual(["features/library/LibraryPage.tsx"]);
});

it("sct_7_the_library_page_has_no_panel_for_many_works_and_no_entry_for_writes", () => {
  const page = readSources(SRC_ROOT, ["features/library/LibraryPage.tsx"]).get("features/library/LibraryPage.tsx")!;
  expect(page).toMatch(/<ScrapePanel [^>]*folderId=/);
  expect(page).not.toMatch(/writeProgress|progressRows|state\.lookup/);
});
