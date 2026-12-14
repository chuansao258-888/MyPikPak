import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

// LIB-B28 / AC-6 guard: the library and the hosted lists header must reuse the shared
// controls (PageHeader / HeaderActionButton / ViewToggle / SortMenu / BackButton /
// Checkbox / Input / FilterChips). The composition root is included so its
// remaining controls cannot regress to hand-rolled replacements.
const LIBRARY_COMPONENTS = path.join(SRC_ROOT, "features", "library", "components");
const COLLECTION_HEADER = path.join(SRC_ROOT, "features", "collections", "components", "CollectionPageHeader.tsx");

interface Source {
  rel: string;
  text: string;
}

function sources(): Source[] {
  const files = walkFiles(LIBRARY_COMPONENTS, [".tsx"]).map((rel) => path.join(LIBRARY_COMPONENTS, rel));
  files.push(path.join(SRC_ROOT, "features", "library", "LibraryPage.tsx"));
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
  it("lib_b28_entity_tools_use_shared_controls", () => {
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
    // LIB2-6: the import pill left the library header for the shared toolbar
    // action; the header still composes only shared controls (Button/IconButton).
    expect(libraryHeader?.text).toContain("IconButton");
    expect(libraryHeader?.text).toContain("PageHeader");
    expect(libraryHeader?.text).not.toContain("HeaderActionButton");
    expect(collectionHeader?.text).toContain("HeaderActionButton");
    expect(collectionHeader?.text).toContain("ViewToggle");
  });
});
