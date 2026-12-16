import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

// CONS-R14 (beta.4 screenshot review 2026-12-16): every card that a single
// click selects must draw its selected state. aria-selected without a style
// left collection cards selected invisibly.
const SRC = path.resolve(import.meta.dirname, "../../../src");
const css = (rel: string) => fs.readFileSync(path.join(SRC, rel), "utf8");

describe("cons_r14_selected_state_is_visible", () => {
  it.each([
    ["components/styles/features/collections-works.css", ".mp-collection-overview-card[aria-selected=\"true\"]"],
    ["components/styles/components/control-variants.css", ".mp-child-collection-card[aria-selected=\"true\"]"],
    ["components/styles/features/collections-works.css", ".mp-work-poster-card[aria-selected=\"true\"]"],
    ["features/library/library-entities.css", ".mp-lib-entity-card[aria-selected=\"true\"]"],
  ])("%s styles %s", (file, selector) => {
    expect(css(file)).toContain(selector);
  });
});
