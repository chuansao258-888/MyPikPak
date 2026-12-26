import { describe, expect, it } from "vitest";
import { classTokensOfCompound, lastCompound, parseCssTrees, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// UI-80 (live-check round 017): glass that holds text takes its ink from the second part of
// components/styles/components/wallpaper-ink.css. A new translucent surface joins a list there or is named here with a reason.

const INK_FILE = "components/styles/components/wallpaper-ink.css";
const TOKEN_FILE = "components/styles/tokens.css";
const GLASS = /--surface-(?:glass|toolbar|card|panel|content|elevated|notice-base|menu)-bg\b/;

const IN_DIALOG = "stands in a dialog or menu, which keeps the dark ink on its own white";
const NO_TEXT = "a picture frame, tile or placeholder without text of its own";
const EXEMPT: Record<string, string> = {
  "mp-account-profile-row": IN_DIALOG,
  "mp-account-rows": IN_DIALOG,
  "mp-batch-grid": IN_DIALOG,
  "mp-batch-preset-chip": IN_DIALOG,
  "mp-batch-preview-scroll": IN_DIALOG,
  "mp-batch-rule": IN_DIALOG,
  "mp-cloud-target": IN_DIALOG,
  "mp-download-dest": IN_DIALOG,
  "mp-import-check": IN_DIALOG,
  "mp-import-search": IN_DIALOG,
  "mp-share-fields": IN_DIALOG,
  "mp-share-stats": IN_DIALOG,
  "mp-upload-menu": IN_DIALOG,
  "mp-wallpaper-tile": IN_DIALOG,
  "mp-cinema-fan": NO_TEXT,
  "mp-cover-image": NO_TEXT,
  "mp-empty-state-icon": NO_TEXT,
  "mp-history-thumb--unavailable": NO_TEXT,
  "mp-lib-fan-slot": NO_TEXT,
  "mp-loading-skeleton": NO_TEXT,
  "mp-select-circle-ring": NO_TEXT,
  "mp-work-cover": NO_TEXT,
  "mp-work-poster": NO_TEXT,
  "mp-login-card": "the login page has its own dense surface",
  "mp-login-status-box": "the login page has its own dense surface",
  "mp-login-tab--on": "the login page has its own dense surface",
  "mp-player-popover": "the player has its own dark page and inks",
  "mp-player-resume-pill": "the player has its own dark page and inks",
  "mp-glass": "the material only; the class beside it names the surface",
};

/** The selector without its `:not(...)` parts: what a selector leaves out is not covered by it. */
function withoutNot(selector: string): string {
  let out = "";
  for (let at = 0; at < selector.length; at += 1) {
    if (!selector.startsWith(":not(", at)) {
      out += selector[at];
      continue;
    }
    let depth = 0;
    for (at += 4; at < selector.length; at += 1) {
      if (selector[at] === "(") depth += 1;
      else if (selector[at] === ")" && (depth -= 1) === 0) break;
    }
  }
  return out;
}

/** Classes that a rule of the ink file sets inks on: the last class of each entry of its lists. */
function coveredClasses(sources: SourceMap): Set<string> {
  const covered = new Set<string>();
  for (const { root } of parseCssTrees(new Map([[INK_FILE, sources.get(INK_FILE) ?? ""]]))) {
    root.walkRules((rule) => {
      if (!rule.some((node) => node.type === "decl" && node.prop.startsWith("--"))) return;
      for (const [, name] of withoutNot(rule.selector.replace(/\/\*[\s\S]*?\*\//g, "")).matchAll(/\.(mp-[\w-]+)(?=\s*(?:[,)]|$))/g)) covered.add(name!);
    });
  }
  return covered;
}

/** `file: selector` of every glass background that neither the ink file nor `EXEMPT` names. */
export function findUncoveredGlass(sources: SourceMap): string[] {
  const covered = coveredClasses(sources);
  const found: string[] = [];
  for (const { file, root } of parseCssTrees(new Map([...sources].filter(([name]) => name.endsWith(".css"))))) {
    if (file === INK_FILE || file === TOKEN_FILE) continue;
    root.walkDecls(/^background(?:-color|-image)?$/, (decl) => {
      if (!GLASS.test(decl.value) || decl.parent?.type !== "rule") return;
      for (const selector of (decl.parent as unknown as { selectors: string[] }).selectors) {
        const own = classTokensOfCompound(lastCompound(selector));
        // A bare element, such as a table head or a span, belongs to the class before it.
        const classes = own.length > 0 ? own : [...selector.matchAll(/\.(mp-[\w-]+)/g)].map(([, name]) => name!);
        if (!classes.some((name) => covered.has(name) || name in EXEMPT)) found.push(`${file}: ${selector}`);
      }
    });
  }
  return found;
}

describe("ui80_glass_ink_coverage_guard", () => {
  it("ui80_seeded_glass_without_an_ink_fails", () => {
    expect(findUncoveredGlass(new Map([
      [INK_FILE, ":root :is(.mp-known, .mp-parent .mp-child):not(:is(.mp-x:not(.mp-y), .mp-left-out) *) { --color-ink-primary: var(--glass-ink); }"],
      ["features/a.css", ".mp-known { background: var(--surface-card-bg); } .mp-new { background: var(--surface-card-bg); } .mp-parent, .mp-left-out { background-color: var(--surface-elevated-bg); }"],
      ["features/b.css", ".mp-solid { background: var(--surface-menu-solid-bg); } .mp-hover:hover { background: var(--surface-card-hover-bg); } .mp-batch-grid th { background: var(--surface-elevated-bg); }"],
    ]))).toEqual(["features/a.css: .mp-new", "features/a.css: .mp-parent", "features/a.css: .mp-left-out"]);
  });

  it("ui80_every_glass_surface_has_an_ink_or_a_reason", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
    expect(findUncoveredGlass(sources)).toEqual([]);
  });

  it("ui80_no_exemption_outlives_its_surface", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
    const all = [...sources].filter(([name]) => name !== INK_FILE && name !== TOKEN_FILE).map(([, css]) => css).join("\n");
    expect(Object.keys(EXEMPT).filter((name) => !new RegExp(`\\.${name}(?![\\w-])`).test(all))).toEqual([]);
  });
});
