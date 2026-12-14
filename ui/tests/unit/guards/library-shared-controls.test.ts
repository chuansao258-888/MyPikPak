import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

// LIB-B28 / AC-6 guard: the library and the hosted lists header must reuse the shared
// controls (PageHeader / HeaderActionButton / ViewToggle / SortMenu / BackButton /
// Checkbox / Input / FilterChips). The replacements are banned here, not everywhere:
// lane B still owns the entity tools inside features/library/LibraryPage.tsx
// (mp-library-sort-pill / mp-lib-search) and is outside this scan until its rewrite lands.
const LIBRARY_COMPONENTS = path.join(SRC_ROOT, "features", "library", "components");
const COLLECTION_HEADER = path.join(SRC_ROOT, "features", "collections", "components", "CollectionPageHeader.tsx");

interface Source {
  rel: string;
  text: string;
}

function sources(): Source[] {
  const files = walkFiles(LIBRARY_COMPONENTS, [".tsx"]).map((rel) => path.join(LIBRARY_COMPONENTS, rel));
  files.push(COLLECTION_HEADER);
  return files.map((abs) => ({
    rel: path.relative(SRC_ROOT, abs).split(path.sep).join("/"),
    text: fs.readFileSync(abs, "utf8"),
  }));
}

const FORBIDDEN: Array<{ pattern: RegExp; label: string }> = [
  { pattern: /<select\b/, label: "native <select>" },
  { pattern: /type="checkbox"/, label: 'raw input type="checkbox"' },
  { pattern: /mp-library-sort-pill/, label: "mp-library-sort-pill" },
  { pattern: /‹/, label: "character ‹" },
  { pattern: /mp-lib-back/, label: "mp-lib-back" },
];

describe("library_shared_controls (LIB-B28)", () => {
  it("library components and CollectionPageHeader carry no hand-rolled replacements", () => {
    for (const { rel, text } of sources()) {
      for (const { pattern, label } of FORBIDDEN) {
        expect(pattern.test(text), `${rel} must not contain ${label}`).toBe(false);
      }
    }
  });

  it("the library and lists headers import the shared title-row actions", () => {
    const all = sources();
    const libraryHeader = all.find((source) => source.rel.endsWith("library/components/LibraryHeader.tsx"));
    const collectionHeader = all.find((source) => source.rel.endsWith("collections/components/CollectionPageHeader.tsx"));
    expect(libraryHeader?.text).toContain("HeaderActionButton");
    expect(collectionHeader?.text).toContain("HeaderActionButton");
    expect(collectionHeader?.text).toContain("ViewToggle");
  });
});
