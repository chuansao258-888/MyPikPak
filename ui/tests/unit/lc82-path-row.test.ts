import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it } from "vitest";

const source = (name: string) => readFileSync(resolve(import.meta.dirname, "../../src", name), "utf8");

it("lc82_the_path_row_stands_above_the_scroller", () => {
  const library = source("features/library/LibraryPage.tsx");
  const header = library.slice(library.indexOf("<StickyPageHeader"), library.indexOf("</StickyPageHeader>"));
  expect(header).toContain("selectedWork || entity");
  expect(header).toContain("<LibraryTrail");
  expect(library.indexOf("</StickyPageHeader>")).toBeLessThan(library.indexOf("ref={tabScroll.panelRef}"));
  const collections = source("features/collections/CollectionsPage.tsx");
  expect(collections.indexOf("<StickyPageHeader><CollectionPageHeader")).toBeLessThan(collections.indexOf('className="mp-collections-scroll"'));
  expect(collections.indexOf("</StickyPageHeader>")).toBeLessThan(collections.indexOf('ref={contentRef}'));
  const duplicates = source("features/duplicates/DuplicatesView.tsx");
  expect(duplicates).toMatch(/<PageHeader\s+pinned/);
});
