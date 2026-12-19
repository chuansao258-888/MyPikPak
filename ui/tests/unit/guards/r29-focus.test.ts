import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  classNameTokens,
  cssDeclarationSite,
  evaluateSiteAllowlist,
  lineNumberAt,
  lineSnippetAt,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";
import { collectJsxStyleSites, elementSnippet, parseTsx } from "./tsx-guard-helpers";

// UIF R29 / UIF-10 + GATE-D3 (FB-02, 2026-12-19): focus rings come from the shared
// components / `--focus-ring` (feature CSS declares no `outline`), and global keydown
// listeners live in the shortcut registry (future `components/shortcuts/**`); existing
// bootstrap, Escape-dismiss and drag listeners are frozen in allowlists/r29-focus/<folder>.json.
// Composite input shells (`FieldShell`/`Input` classes) own `:focus-within` and suppress the
// inner input outline in shared CSS: feature CSS may not declare `:focus-within` on a field
// shell or any `outline`/`outline-style`/`outline-width`/`outline-color` there (zero allowlist).

export const R29_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r29-focus");
const SHORTCUTS_PREFIX = "components/shortcuts/";
const KEYDOWN_LISTENER = /(?:window|document)\.addEventListener\(\s*["']key(?:down|up|press)["']/g;
const FIELD_SHELL_COMPONENTS = new Set(["FieldShell", "Input"]);

function isFeatureCss(file: string): boolean {
  return file.startsWith("features/");
}

/** Class tokens passed to the shared FieldShell/Input entry points (plus their base classes). */
export function collectFieldShellClasses(sources: SourceMap): Set<string> {
  const classes = new Set(["mp-field-shell", "mp-input"]);
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    for (const tag of parseAllOpeningTags(source)) {
      if (!FIELD_SHELL_COMPONENTS.has(tag.name)) continue;
      for (const token of classNameTokens(tag.attrs)) classes.add(token);
    }
  }
  return classes;
}

function selectorClassTokens(selector: string): string[] {
  return [...selector.matchAll(/\.([A-Za-z_][\w-]*)/g)].map((match) => match[1] as string);
}

export function findR29Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && isFeatureCss(file)) cssSources.set(file, raw);
  }
  const fieldShellClasses = collectFieldShellClasses(sources);
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      const fieldRule = rule.selectors.some((one) =>
        selectorClassTokens(one).some((token) => fieldShellClasses.has(token)));
      if (fieldRule && rule.selectors.some((one) => /:focus-within\b/.test(one))) {
        violations.push({
          file,
          snippet: normalizeSnippet(`${selector} { :focus-within }`),
          line: rule.source?.start?.line,
        });
      }
      rule.walkDecls((decl) => {
        const prop = decl.prop.toLowerCase();
        if (prop.startsWith("outline")) {
          violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
        }
      });
    });
  }
  for (const [file, raw] of sources) {
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    if (file.startsWith(SHORTCUTS_PREFIX)) continue;
    const source = stripTsComments(raw);
    for (const match of source.matchAll(KEYDOWN_LISTENER)) {
      violations.push({
        file,
        snippet: lineSnippetAt(source, match.index ?? 0),
        line: lineNumberAt(source, match.index ?? 0),
      });
    }
  }
  violations.push(...findR29InlineStyleViolations(sources));
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

/** W4-A-12/16 (2026-12-19): inline `outline*` style literals bypass feature CSS. */
export function findR29InlineStyleViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const sourceFile = parseTsx(file, raw);
    for (const site of collectJsxStyleSites(sourceFile)) {
      for (const literal of site.literals) {
        if (!literal.property.startsWith("outline")) continue;
        violations.push({
          file,
          snippet: elementSnippet(site.tagName, site.classTokens, `${literal.property}: ${literal.text}`),
          line: literal.line,
        });
      }
    }
  }
  return violations;
}

export function stockR29Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".ts", ".tsx"]);
  return findR29Violations(readSources(SRC_ROOT, files));
}

describe("uif_r29_focus", () => {
  it("r29_seeded_violation_feature_outline_and_global_keydown_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".mp-demo:focus-visible { outline: 2px solid var(--color-accent-ring); }",
        ".mp-demo-search:focus-within { box-shadow: 0 0 0 4px var(--color-accent-focus-halo); }",
        ".mp-demo-search input { outline-style: none; }",
        ".mp-demo-card { outline-width: 2px; }",
        ".mp-demo-row:focus-within { background: var(--surface-hover); }",
      ].join("\n")],
      ["features/demo/Demo.tsx", [
        'window.addEventListener("keydown", onKey);',
        '<FieldShell className="mp-demo-search" />;',
        '<div style={{ outline: "none", outlineOffset: 2 }} />;',
      ].join("\n")],
      ["features/demo/Clean.tsx", 'export function Clean() { return <div style={{ outlineWidth: 0 }} />; }'],
      ["features/demo/Blank.tsx", 'export function Blank() { return <div style={{ color: "red" }} />; }'],
      ["features/demo/drag.ts", 'document.addEventListener("keydown", handle, true);'],
      ["components/shortcuts/registry.ts", 'window.addEventListener("keydown", handle);'],
      ["components/styles/components/shared-controls.css", ".mp-ok:focus-visible { outline: 2px solid var(--color-accent-ring); }"],
    ]);
    const violations = findR29Violations(sample);
    const css = violations.filter((v) => v.file.endsWith(".css")).map((v) => v.snippet);
    expect(css).toEqual(expect.arrayContaining([
      ".mp-demo:focus-visible { outline: 2px solid var(--color-accent-ring); }",
      ".mp-demo-search:focus-within { :focus-within }",
      ".mp-demo-search input { outline-style: none; }",
      ".mp-demo-card { outline-width: 2px; }",
    ]));
    expect(css.some((snippet) => snippet.includes(".mp-demo-row"))).toBe(false);
    expect(violations.filter((v) => v.file.endsWith(".ts") || v.file.endsWith(".tsx")).map((v) => `${v.file}:${v.snippet}`)).toEqual([
      'features/demo/Clean.tsx:<div> outline-width: 0',
      'features/demo/Demo.tsx:<div> outline-offset: 2',
      'features/demo/Demo.tsx:<div> outline: "none"',
      'features/demo/Demo.tsx:window.addEventListener("keydown", onKey);',
      "features/demo/drag.ts:document.addEventListener(\"keydown\", handle, true);",
    ]);
    expect(violations.some((v) => v.file.startsWith("components/shortcuts/"))).toBe(false);
    expect(violations.some((v) => v.file.endsWith("Blank.tsx"))).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(9);
  });

  it("r29_inline_outline_seeded_violation_fails_and_removing_it_passes", () => {
    const sample: SourceMap = new Map([[
      "features/player/PlayerPage.tsx",
      'export function Player() { return <main style={{ outline: "none" }} />; }',
    ]]);
    const violations = findR29InlineStyleViolations(sample);
    expect(violations.map((violation) => violation.snippet)).toEqual(['<main> outline: "none"']);
    expect(evaluateSiteAllowlist(violations, [])).toEqual([
      'new site features/player/PlayerPage.tsx: <main> outline: "none"',
    ]);
    const clean: SourceMap = new Map([[
      "features/player/PlayerPage.tsx",
      'export function Player() { return <main style={{ color: "inherit" }} />; }',
    ]]);
    expect(findR29InlineStyleViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist(findR29InlineStyleViolations(clean), [])).toEqual([]);
  });

  it("r29_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: 'window.addEventListener("keydown", old);', reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      'stale allowlist entry features/demo/Demo.tsx: window.addEventListener("keydown", old);',
    ]);
  });

  it("r29_focus_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const violations = stockR29Violations();
    expect(evaluateSiteAllowlist(violations, loadSiteAllowlistDir(R29_ALLOWLIST))).toEqual([]);
    expect(findR29InlineStyleViolations(new Map([
      ["features/demo/Demo.tsx", 'export function Demo() { return <div style={{ outline: "none" }} />; }'],
    ])).some((violation) => violation.snippet.includes('outline: "none"'))).toBe(true);
  });
});
