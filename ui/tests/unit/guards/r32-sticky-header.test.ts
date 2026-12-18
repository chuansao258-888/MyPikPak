import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  loadJsonArrayDir,
  normalizeSnippet,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SourceMap,
} from "./guard-helpers";

// UIF-R32 / GATE-D2 (FB-07, 2026-12-19): one sticky page header entry point (`StickyPageHeader`).
// Feature CSS may not declare `position: sticky`. Stock sites live in
// allowlists/r32-sticky-header/<folder>.json as { file, selector, reason } and may only shrink;
// selectors are recorded without line numbers.

export const R32_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r32-sticky-header");

export interface FeatureCssAllowEntry {
  file: string;
  selector: string;
  reason: string;
}

export interface FeatureCssViolation {
  file: string;
  selector: string;
  property: string;
  value: string;
  line?: number;
}

export function findR32Violations(sources: SourceMap): FeatureCssViolation[] {
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && file.startsWith("features/")) cssSources.set(file, raw);
  }
  const violations: FeatureCssViolation[] = [];
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = normalizeSnippet(rule.selectors.join(", "));
      rule.walkDecls((decl) => {
        if (decl.prop.toLowerCase() !== "position") return;
        const value = decl.value.trim().toLowerCase();
        if (value !== "sticky") return;
        violations.push({ file, selector, property: "position", value: decl.value.trim(), line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.selector}`.localeCompare(`${b.file}|${b.selector}`));
}

export function stockR32Violations(): FeatureCssViolation[] {
  return findR32Violations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
}

export function evaluateFeatureCssSites(
  violations: readonly FeatureCssViolation[],
  allowlist: readonly FeatureCssAllowEntry[],
): string[] {
  const actual = new Set(violations.map((violation) => `${violation.file}|${violation.selector}`));
  const allowed = new Set(allowlist.map((entry) => `${entry.file}|${entry.selector}`));
  const errors: string[] = [];
  for (const entry of allowlist) {
    if (!entry.reason || !entry.reason.trim()) errors.push(`allowlist entry ${entry.file}: ${entry.selector} lacks reason`);
  }
  for (const key of actual) {
    if (!allowed.has(key)) {
      const [file, selector] = key.split("|") as [string, string];
      errors.push(`new site ${file}: ${selector}`);
    }
  }
  for (const entry of allowlist) {
    const key = `${entry.file}|${entry.selector}`;
    if (!actual.has(key)) {
      errors.push(`stale allowlist entry ${entry.file}: ${entry.selector}`);
    }
  }
  return errors.sort();
}

describe("r32_sticky_header_guard", () => {
  it("r32_seeded_feature_sticky_rule_fails", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", ".mp-bar { position: sticky; top: 0; }"],
      ["features/demo/clean.css", ".mp-static { position: relative; }"],
    ]);
    const violations = findR32Violations(sample);
    expect(violations).toHaveLength(1);
    expect(evaluateFeatureCssSites(violations, [])).toEqual([
      "new site features/demo/demo.css: .mp-bar",
    ]);
  });

  it("r32_allowlist_matches_file_selector_and_rejects_stale_entries", () => {
    const violation: FeatureCssViolation = {
      file: "features/demo/demo.css", selector: ".mp-bar", property: "position", value: "sticky",
    };
    const entry: FeatureCssAllowEntry = { file: "features/demo/demo.css", selector: ".mp-bar", reason: "stock-freeze 2026-12-19" };
    expect(evaluateFeatureCssSites([violation], [entry])).toEqual([]);
    expect(evaluateFeatureCssSites([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .mp-bar",
    ]);
  });

  it("r32_sticky_header_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    const allowlist = loadJsonArrayDir<FeatureCssAllowEntry>(R32_ALLOWLIST);
    expect(evaluateFeatureCssSites(stockR32Violations(), allowlist)).toEqual([]);
  });
});
