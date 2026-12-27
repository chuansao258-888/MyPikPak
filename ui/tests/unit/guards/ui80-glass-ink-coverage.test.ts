import type { AtRule } from "postcss";
import { describe, expect, it } from "vitest";
import { classTokensOfCompound, lastCompound, parseCssTrees, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// UI-80 (live-check round 017): glass that holds text takes its ink from the second part of
// components/styles/components/wallpaper-ink.css. A new translucent surface joins a list there or is named here with a reason.

const INK_FILE = "components/styles/components/wallpaper-ink.css";
const TOKEN_FILE = "components/styles/tokens.css";
// Every ground token of tokens.css but the opaque menu, the scrim and fade that lie over a page, and the content panel (UI-74).
const GLASS = /--surface-(?!menu-solid-|scrim-|scroll-edge-|content-panel-)[\w-]+-bg\b/;
/** What makes a class covered: its ink, or a ground that its ink can be read on. A ground of one state covers only that state. */
const INK_OR_GROUND = /^--(?:color-ink-primary|surface-[\w-]+-bg)$/;
const STATE_GROUND = /--surface-[\w-]*(?:hover|selected|press)[\w-]*/;
const MATERIAL = "mp-glass";

const IN_DIALOG = "stands in a dialog or menu, which keeps the dark ink on its own white";
const NO_TEXT = "a picture frame, tile or placeholder without text of its own";
const EXEMPT: Record<string, string> = {
  "mp-account-profile-row": IN_DIALOG,
  "mp-account-rows": IN_DIALOG,
  "mp-batch-grid": IN_DIALOG,
  "mp-batch-preset-chip": IN_DIALOG,
  "mp-batch-preview-scroll": IN_DIALOG,
  "mp-batch-rule": IN_DIALOG,
  "mp-btn--danger-tint": IN_DIALOG,
  "mp-candidate-card": IN_DIALOG,
  "mp-cloud-target": IN_DIALOG,
  "mp-detail-copy-btn": IN_DIALOG,
  "mp-download-dest": IN_DIALOG,
  "mp-import-check": IN_DIALOG,
  "mp-import-list": IN_DIALOG,
  "mp-import-search": IN_DIALOG,
  "mp-import-search-clear": IN_DIALOG,
  "mp-lib-batch-tags": IN_DIALOG,
  "mp-library-facet-menu": IN_DIALOG,
  "mp-library-root-menu": IN_DIALOG,
  "mp-share-fields": IN_DIALOG,
  "mp-share-stats": IN_DIALOG,
  "mp-upload-draft-list": IN_DIALOG,
  "mp-upload-menu": IN_DIALOG,
  "mp-upload-target": IN_DIALOG,
  "mp-wallpaper-tile": IN_DIALOG,
  "mp-candidate-cover": NO_TEXT,
  "mp-candidate-cover-placeholder": NO_TEXT,
  "mp-cinema-fan": NO_TEXT,
  "mp-cover-image": NO_TEXT,
  "mp-empty-state-icon": NO_TEXT,
  "mp-history-thumb--unavailable": NO_TEXT,
  "mp-lib-fan-slot": NO_TEXT,
  "mp-loading-skeleton": NO_TEXT,
  "mp-loading-skeleton-line": NO_TEXT,
  "mp-select-circle-ring": NO_TEXT,
  "mp-work-cover": NO_TEXT,
  "mp-work-poster": NO_TEXT,
  "mp-library-facet-x": "stands in .mp-menu-trigger, which keeps the normal inks",
  "mp-scrape-badge": "stands in the scrape panel, which keeps the dark ink on its own white",
  "mp-work-anchor-missing": "opaque white on the bare page, with its normal ink",
  "mp-work-frame-label": "opaque white on a picture, with its normal ink",
  "mp-work-route-bar": "the hover of its path, for which .mp-lib-trail and .mp-collection-breadcrumb have the ground",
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

/** Classes that a rule of the ink file gives an ink or a ground (of a state only if `states`): the last class of each entry of its lists. */
function coveredClasses(sources: SourceMap, states = false): Set<string> {
  const covered = new Set<string>();
  for (const { root } of parseCssTrees(new Map([[INK_FILE, sources.get(INK_FILE) ?? ""]]))) {
    root.walkRules((rule) => {
      if (!rule.some((node) => node.type === "decl" && INK_OR_GROUND.test(node.prop) && (states || !STATE_GROUND.test(node.prop)))) return;
      for (const [, name] of withoutNot(rule.selector.replace(/\/\*[\s\S]*?\*\//g, "")).matchAll(/\.(mp-[\w-]+)(?=\s*(?:[,)]|$))/g)) covered.add(name!);
    });
  }
  return covered;
}

/** `file: selector` of every glass background that neither the ink file nor `EXEMPT` names. */
export function findUncoveredGlass(sources: SourceMap): string[] {
  const covered = coveredClasses(sources);
  const coveredState = coveredClasses(sources, true);
  const found: string[] = [];
  for (const { file, root } of parseCssTrees(new Map([...sources].filter(([name]) => name.endsWith(".css"))))) {
    if (file === INK_FILE || file === TOKEN_FILE) continue;
    root.walkDecls(/^background(?:-color|-image)?$/, (decl) => {
      if (!GLASS.test(decl.value) || decl.parent?.type !== "rule") return;
      for (const selector of (decl.parent as unknown as { selectors: string[] }).selectors) {
        const own = classTokensOfCompound(lastCompound(selector));
        // A bare element, such as a table head or a span, belongs to the class before it.
        const classes = own.length > 0 ? own : [...selector.matchAll(/\.(mp-[\w-]+)/g)].map(([, name]) => name!);
        const known = STATE_GROUND.test(decl.value) ? coveredState : covered;
        if (!classes.some((name) => known.has(name) || name in EXEMPT)) found.push(`${file}: ${selector}`);
      }
    });
  }
  // The material class is in no selector with its surface: the class beside it in the markup names that.
  for (const [file, code] of sources) {
    if (!file.endsWith(".tsx")) continue;
    for (const match of code.matchAll(/["`]([^"`\n]*)["`]/g)) {
      const classes = match[1]!.split(/[\s$]+/).filter((name) => /^mp-[\w-]+$/.test(name));
      if (!classes.includes(MATERIAL)) continue;
      if (/(?:<IconButton\b|\bcompactTrigger=)[^<]*$/.test(code.slice(0, match.index))) classes.push("mp-icon-button--default");
      if (!classes.some((name) => name !== MATERIAL && (covered.has(name) || name in EXEMPT))) found.push(`${file}: ${classes.join(".")}`);
    }
  }
  return found;
}

describe("ui80_glass_ink_coverage_guard", () => {
  it("ui80_seeded_glass_without_an_ink_fails", () => {
    expect(findUncoveredGlass(new Map([
      [INK_FILE, ".mp-new { --glass-ink: var(--x); } :root :is(.mp-icon-button--default, .mp-known, .mp-parent .mp-child):not(:is(.mp-x:not(.mp-y), .mp-left-out) *) { --color-ink-primary: var(--glass-ink); }"],
      ["features/a.css", ".mp-known { background: var(--surface-card-bg); } .mp-new { background: var(--surface-card-bg); } .mp-parent, .mp-left-out { background-color: var(--surface-elevated-bg); }"],
      ["features/c.tsx", '<aside className="mp-aside mp-glass" /><main className={`mp-known mp-glass${x ? " mp-y" : ""}`} /><IconButton className="mp-glass mp-lit" />'],
      ["features/b.css", ".mp-solid { background: var(--surface-menu-solid-bg); } .mp-hover:hover { background: var(--surface-card-hover-bg); } .mp-batch-grid th { background: var(--surface-elevated-bg); }"],
    ]))).toEqual(["features/a.css: .mp-new", "features/a.css: .mp-parent", "features/a.css: .mp-left-out", "features/b.css: .mp-hover:hover", "features/c.tsx: mp-aside.mp-glass"]);
  });

  it("ui84_a_surface_that_leaves_the_list_of_inks_is_found", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css", ".tsx"]));
    const without = (entry: string) => {
      const ink = sources.get(INK_FILE)!;
      const at = ink.indexOf(entry, ink.indexOf(":is([data-glass-ink], [data-card-ink], [data-panel-card-ink])"));
      expect(at, entry).toBeGreaterThan(0);
      return findUncoveredGlass(new Map([...sources, [INK_FILE, ink.slice(0, at) + ink.slice(at + entry.length)]])).join("\n");
    };
    expect(without(".mp-sidebar, ")).toBe("components/Sidebar.tsx: mp-sidebar.mp-glass");
    expect(without(".mp-toolbar, ")).toContain(".mp-toolbar");
    expect(without(".mp-selection-header, ")).toBe("components/styles/components/content.css: .mp-selection-header");
    // A rule for the hover state alone does not cover the card.
    expect(without(".mp-file-card, ")).toContain(".mp-file-card");
  });

  it("ui84_every_ground_token_that_lets_the_page_through_counts_as_glass", () => {
    const { root } = parseCssTrees(new Map([[TOKEN_FILE, readSources(SRC_ROOT, [TOKEN_FILE]).get(TOKEN_FILE)!]]))[0]!;
    const translucent = new Set<string>();
    root.walkDecls(/^--surface-[\w-]+-bg$/, (decl) => { if (/\/|rgba/.test(decl.value)) translucent.add(decl.prop); });
    expect([...translucent].filter((name) => !GLASS.test(name)).sort()).toEqual(["--surface-content-panel-bg", "--surface-scrim-bg", "--surface-scroll-edge-bg"]);
    for (const name of ["card-hover", "card-selected", "secondary-btn", "over-text"]) expect(GLASS.test(`var(--surface-${name}-bg)`), name).toBe(true);
  });

  it("ui84_an_ink_rule_leaves_the_grounds_of_high_contrast_alone", () => {
    const { root } = parseCssTrees(new Map([[TOKEN_FILE, readSources(SRC_ROOT, [TOKEN_FILE]).get(TOKEN_FILE)!]]))[0]!;
    const media: string[] = [];
    root.walkRules(/data-(?:panel-)?(?:card|glass)-ink/, (rule) => { media.push(rule.parent?.type === "atrule" ? (rule.parent as AtRule).params : "none"); });
    expect(media.length).toBeGreaterThan(0);
    for (const params of media) {
      for (const off of ["prefers-reduced-transparency: no-preference", "prefers-contrast: no-preference", "forced-colors: none"]) expect(params).toContain(off);
    }
  });

  it("ui80_every_glass_surface_has_an_ink_or_a_reason", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css", ".tsx"]));
    expect(findUncoveredGlass(sources)).toEqual([]);
  });

  it("ui80_no_exemption_outlives_its_surface", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css", ".tsx"]));
    const all = [...sources].filter(([name]) => name !== INK_FILE && name !== TOKEN_FILE).map(([, css]) => css).join("\n");
    expect(Object.keys(EXEMPT).filter((name) => !new RegExp(`\\.${name}(?![\\w-])`).test(all))).toEqual([]);
  });
});
