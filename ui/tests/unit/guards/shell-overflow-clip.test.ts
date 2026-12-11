import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT } from "./guard-helpers";

// Guard (2026-12-11, m3-transfers flake): the app's outer boxes must clip, never be scroll
// containers. With `overflow: hidden`, focus()/scrollIntoView on a file card scrolled .mp-shell
// by up to 104 px: the toolbar left the window and the selection bar stopped receiving clicks.
// `overflow: clip` paints identically but cannot be scrolled.

const STYLES = path.join(SRC_ROOT, "components", "styles");

function cssFiles(dir: string): string[] {
  return fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return cssFiles(full);
    return entry.name.endsWith(".css") ? [full] : [];
  });
}

/** Declarations of every rule whose selector list contains exactly `selector`. */
function declarationsFor(css: string, selector: string): string[] {
  const out: string[] = [];
  const stripped = css.replace(/\/\*[\s\S]*?\*\//g, "");
  for (const match of stripped.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = (match[1] ?? "").split(",").map((part) => part.trim());
    if (selectors.includes(selector)) out.push(match[2] ?? "");
  }
  return out;
}

describe("app shell never becomes a scroll container", () => {
  for (const selector of ["#root", ".mp-shell"]) {
    it(`${selector} uses overflow: clip and nothing scrollable`, () => {
      const blocks = cssFiles(STYLES).flatMap((file) => declarationsFor(fs.readFileSync(file, "utf8"), selector));
      const overflow = blocks.flatMap((block) => [...block.matchAll(/overflow(?:-[xy])?\s*:\s*([^;]+)/g)].map((m) => (m[1] ?? "").trim()));
      expect(overflow, `${selector} overflow declarations`).toContain("clip");
      expect(overflow.filter((value) => /hidden|auto|scroll/.test(value)), `${selector} must not be scrollable`).toEqual([]);
    });
  }
});
