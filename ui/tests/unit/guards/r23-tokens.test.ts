import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R23 / UIF-07: spacing, radius and shadow use `--space-*`, `--radius-*`
// and `--shadow-*` tokens. Literal px lengths are allowed only in tokens.css
// (and stock sites frozen in allowlists/r23-tokens/<folder>.json, shrink-only).

export const R23_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r23-tokens");
const TOKENS_CSS = "components/styles/tokens.css";
const SPACING_PROP = /^(?:padding|margin)(?:-(?:top|right|bottom|left|inline|block|inline-start|inline-end|block-start|block-end))?$|^(?:row-|column-)?gap$/i;
const RADIUS_PROP = /^(?:border-radius|border-(?:top|bottom)-(?:left|right)-radius|border-(?:start|end)-(?:start|end)-radius)$/i;

function hasNonZeroPx(value: string): boolean {
  for (const match of value.matchAll(/(?:^|[^\w.-])(-?(?:\d+\.?\d*|\.\d+))px\b/gi)) {
    if (Number.parseFloat(match[1] as string) !== 0) return true;
  }
  return false;
}

export function findR23Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const { file, root } of parseCssTrees(sources)) {
    if (file === TOKENS_CSS) continue;
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        const prop = decl.prop.toLowerCase();
        let flagged = false;
        if (SPACING_PROP.test(prop) || RADIUS_PROP.test(prop)) flagged = hasNonZeroPx(decl.value);
        else if (prop === "box-shadow") {
          const value = decl.value.trim().toLowerCase();
          flagged = value !== "none" && !/var\(/i.test(decl.value);
        }
        if (!flagged) return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR23Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css"]);
  return findR23Violations(readSources(SRC_ROOT, files));
}

describe("uif_r23_tokens", () => {
  it("r23_seeded_violation_new_literal_spacing_radius_shadow_fail", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".bad { padding: 12px 8px; }",
        ".bad2 { gap: 10px; }",
        ".bad3 { border-radius: 8px; }",
        ".bad4 { box-shadow: 0 1px 2px rgba(0, 0, 0, 0.2); }",
        ".ok { padding: 0; margin: var(--space-md); gap: var(--space-sm); border-radius: var(--radius-inner); box-shadow: var(--surface-panel-shadow); }",
        ".ok2 { box-shadow: none; border-radius: 50%; }",
      ].join("\n")],
    ]);
    const violations = findR23Violations(sample);
    expect(violations.map((v) => v.snippet)).toEqual(expect.arrayContaining([
      ".bad { padding: 12px 8px; }",
      ".bad2 { gap: 10px; }",
      ".bad3 { border-radius: 8px; }",
      ".bad4 { box-shadow: 0 1px 2px rgba(0, 0, 0, 0.2); }",
    ]));
    expect(violations).toHaveLength(4);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(4);
  });

  it("r23_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/demo.css", snippet: ".gone { gap: 8px; }", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .gone { gap: 8px; }",
    ]);
  });

  it("r23_tokens_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR23Violations(), loadSiteAllowlistDir(R23_ALLOWLIST))).toEqual([]);
  });
});
