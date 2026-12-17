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

// UIF R22 / UIF-07: the type scale is `--font-size-*` tokens; feature and
// component CSS must not declare literal px font sizes. Frozen stock sites are
// in allowlists/r22-type/<folder>.json and may only shrink.

export const R22_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r22-type");
const TOKENS_CSS = "components/styles/tokens.css";

export function findR22Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const { file, root } of parseCssTrees(sources)) {
    if (file === TOKENS_CSS) continue;
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        if (decl.prop.toLowerCase() !== "font-size") return;
        if (!/(?:^|[^\w.-])(?:\d+\.?\d*|\.\d+)px\b/i.test(decl.value)) return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR22Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css"]);
  return findR22Violations(readSources(SRC_ROOT, files));
}

describe("uif_r22_type", () => {
  it("r22_seeded_violation_new_literal_font_size_fails", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".bad { font-size: 13px; }",
        ".bad2 { font-size: 1.25rem; }",
        ".ok { font-size: var(--font-size-control); }",
      ].join("\n"),
    ]]);
    const violations = findR22Violations(sample);
    expect(violations.map((v) => v.snippet)).toEqual([".bad { font-size: 13px; }"]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(1);
  });

  it("r22_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/demo.css", snippet: ".gone { font-size: 13px; }", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .gone { font-size: 13px; }",
    ]);
  });

  it("r22_type_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR22Violations(), loadSiteAllowlistDir(R22_ALLOWLIST))).toEqual([]);
  });
});
