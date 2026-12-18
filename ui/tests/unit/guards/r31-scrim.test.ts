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

// UIF-R31 / GATE-D1 (FB-10, 2026-12-19): one overlay scrim entry point (`OverlayScrim`).
// Feature CSS may not declare backdrop-filter or -webkit-backdrop-filter (a `none` reset is
// allowed). Stock sites live in allowlists/r31-scrim/<folder>.json as { file, selector, reason }
// and may only shrink; selectors are recorded without line numbers.

export const R31_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r31-scrim");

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

export function findR31Violations(sources: SourceMap): FeatureCssViolation[] {
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && file.startsWith("features/")) cssSources.set(file, raw);
  }
  const violations: FeatureCssViolation[] = [];
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = normalizeSnippet(rule.selectors.join(", "));
      rule.walkDecls((decl) => {
        const property = decl.prop.toLowerCase();
        if (property !== "backdrop-filter" && property !== "-webkit-backdrop-filter") return;
        const value = decl.value.trim();
        if (value.toLowerCase() === "none") return;
        violations.push({ file, selector, property, value, line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.selector}|${a.property}`.localeCompare(`${b.file}|${b.selector}|${b.property}`));
}

export function stockR31Violations(): FeatureCssViolation[] {
  return findR31Violations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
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

describe("r31_scrim_guard", () => {
  it("r31_seeded_feature_backdrop_filter_fails_and_none_reset_passes", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".mp-foo { backdrop-filter: var(--surface-scrim-filter); }",
        ".mp-bar { -webkit-backdrop-filter: var(--v-glass-filter); }",
        ".mp-reset { backdrop-filter: none; -webkit-backdrop-filter: none; }",
      ].join("\n")],
      ["components/styles/components/overlay-scrim.css", ".mp-overlay-scrim { backdrop-filter: var(--blur-8); }"],
    ]);
    const violations = findR31Violations(sample);
    expect(violations).toHaveLength(2);
    expect(evaluateFeatureCssSites(violations, [])).toEqual([
      "new site features/demo/demo.css: .mp-bar",
      "new site features/demo/demo.css: .mp-foo",
    ]);
  });

  it("r31_allowlist_matches_file_selector_and_rejects_stale_entries", () => {
    const violation: FeatureCssViolation = {
      file: "features/demo/demo.css", selector: ".mp-foo", property: "backdrop-filter", value: "var(--surface-scrim-filter)",
    };
    const entry: FeatureCssAllowEntry = { file: "features/demo/demo.css", selector: ".mp-foo", reason: "stock-freeze 2026-12-19" };
    expect(evaluateFeatureCssSites([violation], [entry])).toEqual([]);
    expect(evaluateFeatureCssSites([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .mp-foo",
    ]);
  });

  it("r31_scrim_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    const allowlist = loadJsonArrayDir<FeatureCssAllowEntry>(R31_ALLOWLIST);
    expect(evaluateFeatureCssSites(stockR31Violations(), allowlist)).toEqual([]);
  });
});
