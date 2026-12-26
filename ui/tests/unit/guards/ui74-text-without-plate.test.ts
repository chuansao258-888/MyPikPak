import { describe, expect, it } from "vitest";
import { classTokensOfCompound, lastCompound, parseCssTrees, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// UI-74 (live-check round 017): text on the wallpaper has no plate behind it. Its contrast comes from
// components/styles/components/wallpaper-ink.css, the only stylesheet that may read the wall inks.
// UI-76: the page header above a scroller has no surface either, at rest or scrolled.

const INK_FILE = "components/styles/components/wallpaper-ink.css";
const TOKEN_FILE = "components/styles/tokens.css";
const BARE_TEXT = ["mp-page-title", "mp-crumb-path"];
const HEADER = ["mp-sticky-page-header", "mp-library-sticky", "mp-library-sticky-inner"];
const SURFACE = /^(?:background(?:-color|-image)?|box-shadow|(?:-webkit-)?backdrop-filter)$/;
const NOTHING = /^(?:none|transparent|0)$/;

export function findPlates(sources: SourceMap): string[] {
  const found: string[] = [];
  for (const { file, root } of parseCssTrees(new Map([...sources].filter(([name]) => name.endsWith(".css"))))) {
    root.walkDecls((decl) => {
      if (file !== INK_FILE && file !== TOKEN_FILE && /--wall-ink/.test(`${decl.prop}:${decl.value}`)) found.push(`${file}: wall ink in ${decl.prop}`);
      if (!SURFACE.test(decl.prop) || NOTHING.test(decl.value.trim()) || decl.parent?.type !== "rule") return;
      for (const selector of (decl.parent as unknown as { selectors: string[] }).selectors) {
        const classes = classTokensOfCompound(lastCompound(selector));
        if (BARE_TEXT.some((name) => classes.includes(name))) found.push(`${file}: ${selector} ${decl.prop}`);
        if (HEADER.some((name) => classes.includes(name))) found.push(`${file}: ${selector} ${decl.prop}`);
      }
    });
  }
  return found;
}

describe("ui74_text_without_plate_guard", () => {
  it("ui74_seeded_plates_and_header_surface_fail", () => {
    expect(findPlates(new Map([
      ["components/a.css", ".mp-x .mp-page-title { background: var(--p); } .mp-crumb-path { box-shadow: 0 0 0 4px var(--p); } .mp-page-title { background: none; }"],
      ["features/b.css", ".mp-sticky-page-header { background: var(--p); } [data-scrolled=\"true\"] > .mp-sticky-page-header { background: var(--p); } .mp-y { color: var(--wall-ink); }"],
    ]))).toEqual([
      "components/a.css: .mp-x .mp-page-title background",
      "components/a.css: .mp-crumb-path box-shadow",
      "features/b.css: .mp-sticky-page-header background",
      "features/b.css: [data-scrolled=\"true\"] > .mp-sticky-page-header background",
      "features/b.css: wall ink in color",
    ]);
  });

  it("ui74_no_plate_behind_title_breadcrumb_or_header", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
    expect(sources.has(INK_FILE)).toBe(true);
    expect(findPlates(sources)).toEqual([]);
  });
});
