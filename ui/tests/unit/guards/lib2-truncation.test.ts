import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { classNameTokens, hasJsxAttr, parseOpeningTags, SRC_ROOT } from "./guard-helpers";

// LIB2-7 / R-LIB7: the names that still missed truncation — poster card titles
// (two lines), the collection page title and the sub-collection card — carry the
// shared truncation class AND the full name in `title`. The work detail h1 keeps
// the shared two-line clamp entry point with the full name in `title` (UIF shell item 7).
function read(relative: string): string {
  return fs.readFileSync(path.join(SRC_ROOT, relative), "utf8");
}

describe("lib2_7 collection names truncate", () => {
  it("lib2_7_collection_names_truncate", () => {
    const poster = read("components/works/PosterCard.tsx");
    const posterTitle = parseOpeningTags(poster, "button")
      .filter((tag) => classNameTokens(tag.attrs).includes("mp-work-poster-title"));
    expect(posterTitle).toHaveLength(1);
    expect(classNameTokens(posterTitle[0]!.attrs)).toContain("mp-text-clamp-2");
    expect(hasJsxAttr(posterTitle[0]!.attrs, "title")).toBe(true);
    expect(poster).toContain('import "./truncate.css"');

    const header = read("features/collections/components/CollectionPageHeader.tsx");
    const pageTitle = parseOpeningTags(header, "Title").filter((tag) => classNameTokens(tag.attrs).includes("mp-text-truncate"));
    expect(pageTitle).toHaveLength(1);
    expect(hasJsxAttr(pageTitle[0]!.attrs, "title")).toBe(true);

    const strip = read("features/collections/components/ChildCollectionStrip.tsx");
    const cardName = parseOpeningTags(strip, "span").filter((tag) => classNameTokens(tag.attrs).includes("mp-collection-card-name"));
    expect(cardName).toHaveLength(1);
    expect(hasJsxAttr(cardName[0]!.attrs, "title")).toBe(true);

    const util = read("components/works/truncate.css");
    expect(util).toMatch(/\.mp-text-truncate\b/);
    expect(util).toMatch(/\.mp-text-clamp-2\b/);

    const workPage = read("components/works/WorkPage.tsx");
    const headings = parseOpeningTags(workPage, "h1");
    expect(headings).toHaveLength(1);
    const tokens = classNameTokens(headings[0]!.attrs);
    expect(tokens).toContain("mp-text-clamp-2");
    expect(hasJsxAttr(headings[0]!.attrs, "title")).toBe(true);
  });
});
