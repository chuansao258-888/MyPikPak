import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  lineNumberAt,
  lineSnippetAt,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R20 / UIF-09: transitions and animations use `--motion-*` tokens only
// (shorthand and duration/delay longhands), JS `duration:` values come from the
// motion module's constants, and reduced-motion exception blocks live in one
// file (`components/styles/motion-reduced.css` plus the token defaults in
// tokens.css). Frozen stock sites live in allowlists/r20-motion/<folder>.json.

export const R20_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r20-motion");

const DURATION_PROPS = new Set([
  "transition",
  "transition-duration",
  "transition-delay",
  "animation",
  "animation-duration",
  "animation-delay",
]);
const REDUCED_MOTION_FILES = new Set(["components/styles/tokens.css", "components/styles/motion-reduced.css"]);

function stripVarCalls(value: string): string {
  let out = value;
  let previous = "";
  while (out !== previous) {
    previous = out;
    out = out.replace(/var\((?:[^()]|\([^()]*\))*\)/gi, " ");
  }
  return out;
}

function motionValueViolation(value: string): boolean {
  const normalized = normalizeSnippet(value).toLowerCase();
  if (/^(none|0|0ms|0s)$/.test(normalized)) return false;
  const rest = stripVarCalls(value);
  const times = [...rest.matchAll(/(?:^|[^\w.-])((?:\d+\.?\d*|\.\d+)(?:ms|s))\b/gi)]
    .map((match) => Number.parseFloat(match[1] as string));
  if (times.some((time) => time > 0)) return true;
  return !/var\(--motion-/.test(value);
}

export function findR20CssViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  const cssSources: SourceMap = new Map([...sources].filter(([file]) => file.endsWith(".css")));
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        if (!DURATION_PROPS.has(decl.prop.toLowerCase())) return;
        if (!motionValueViolation(decl.value)) return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
    root.walkAtRules(/^media$/i, (atRule) => {
      if (REDUCED_MOTION_FILES.has(file)) return;
      if (!/prefers-reduced-motion/i.test(atRule.params)) return;
      violations.push({
        file,
        snippet: normalizeSnippet(`@media ${atRule.params}`),
        line: atRule.source?.start?.line,
      });
    });
    root.walkRules((rule) => {
      if (REDUCED_MOTION_FILES.has(file)) return;
      if (!rule.selectors.some((selector) => selector.includes("data-reduced-motion"))) return;
      violations.push({
        file,
        snippet: normalizeSnippet(rule.selectors.join(", ")),
        line: rule.source?.start?.line,
      });
    });
  }
  return violations;
}

export function findR20TsViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    for (const match of source.matchAll(/\bduration\s*[:=]\s*([^,;\n}]+)/g)) {
      const value = match[1] ?? "";
      if (!/\b\d+(?:\.\d+)?\b/.test(value)) continue;
      violations.push({
        file,
        snippet: lineSnippetAt(source, match.index ?? 0),
        line: lineNumberAt(source, match.index ?? 0),
      });
    }
  }
  return violations;
}

export function findR20Violations(sources: SourceMap): SiteViolation[] {
  return [...findR20CssViolations(sources), ...findR20TsViolations(sources)]
    .sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR20Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".ts", ".tsx"]);
  return findR20Violations(readSources(SRC_ROOT, files));
}

describe("uif_r20_motion", () => {
  it("r20_seeded_violation_literal_timing_longhand_and_duration_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".x { transition: opacity 120ms ease; }",
        ".y { animation-duration: 1s; }",
        ".z { transition-delay: 40ms; }",
        ".ok { transition: opacity var(--motion-duration-fast) var(--motion-ease-standard); }",
        ".off { transition: none; animation: none; }",
        "@media (prefers-reduced-motion: reduce) { .x { transition: none; } }",
        ':root[data-reduced-motion="true"] .y { animation: none; }',
      ].join("\n")],
      ["components/styles/motion-reduced.css", "@media (prefers-reduced-motion: reduce) { .x { animation-duration: 0ms; } }"],
      ["features/demo/motion.ts", 'const a = { duration: 140 }; const b = { duration: DURATION.fast };'],
    ]);
    const violations = findR20Violations(sample);
    const css = violations.filter((v) => v.file === "features/demo/demo.css").map((v) => v.snippet);
    expect(css).toEqual(expect.arrayContaining([
      expect.stringContaining(".x { transition: opacity 120ms ease; }"),
      expect.stringContaining(".y { animation-duration: 1s; }"),
      expect.stringContaining(".z { transition-delay: 40ms; }"),
      expect.stringContaining("@media (prefers-reduced-motion: reduce)"),
      expect.stringContaining(':root[data-reduced-motion="true"] .y'),
    ]));
    expect(css.some((snippet) => snippet.includes("--motion-duration-fast"))).toBe(false);
    expect(css.some((snippet) => snippet.includes("transition: none"))).toBe(false);
    expect(violations.some((v) => v.file === "components/styles/motion-reduced.css")).toBe(false);
    expect(violations.filter((v) => v.file === "features/demo/motion.ts")).toHaveLength(1);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(6);
  });

  it("r20_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/demo.css", snippet: ".x { transition: none; }", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .x { transition: none; }",
    ]);
  });

  it("r20_motion_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR20Violations(), loadSiteAllowlistDir(R20_ALLOWLIST))).toEqual([]);
  });
});
