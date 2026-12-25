import fs from "node:fs";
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

// UIF-R33 (user report 2026-12-19 「托盘怎么是这样的」): one shared bottom tray entry point
// (`ActionTray`, reusing the selection tray geometry/surface/motion). Feature CSS may not
// pair `position: fixed` with a bottom anchor (`bottom` / `inset` / `inset-block` /
// `inset-block-end`). Stock sites live in allowlists/r33-bottom-tray/<folder>.json as
// { file, selector, reason } and may only shrink; selectors are recorded without line numbers.

export const R33_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r33-bottom-tray");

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

function splitCssValues(value: string): string[] {
  const parts: string[] = [];
  let current = "";
  let depth = 0;
  for (const ch of value.trim()) {
    if (ch === "(") depth += 1;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    if (/\s/.test(ch) && depth === 0) {
      if (current) { parts.push(current); current = ""; }
    } else {
      current += ch;
    }
  }
  if (current) parts.push(current);
  return parts;
}

function bottomComponent(property: string, value: string): string | null {
  const parts = splitCssValues(value);
  if (parts.length === 0) return null;
  if (property === "bottom" || property === "inset-block-end") return parts[0] ?? null;
  if (property === "inset-block") return parts.length >= 2 ? parts[1]! : parts[0]!;
  if (property === "inset") {
    if (parts.length === 1) return parts[0]!;
    if (parts.length === 2) return parts[0]!;
    return parts[2] ?? null;
  }
  return null;
}

const BOTTOM_PROPERTIES = new Set(["bottom", "inset", "inset-block", "inset-block-end"]);

export function findR33Violations(sources: SourceMap): FeatureCssViolation[] {
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && file.startsWith("features/")) cssSources.set(file, raw);
  }
  const violations: FeatureCssViolation[] = [];
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = normalizeSnippet(rule.selectors.join(", "));
      let fixed = false;
      const anchors: { property: string; value: string; line?: number }[] = [];
      rule.walkDecls((decl) => {
        const property = decl.prop.toLowerCase();
        const value = decl.value.trim();
        if (property === "position" && value.toLowerCase() === "fixed") {
          fixed = true;
          return;
        }
        if (!BOTTOM_PROPERTIES.has(property)) return;
        const bottom = bottomComponent(property, value);
        if (!bottom || bottom.toLowerCase() === "auto") return;
        anchors.push({ property, value, line: decl.source?.start?.line });
      });
      const anchor = anchors[0];
      if (!fixed || !anchor) return;
      violations.push({ file, selector, property: anchor.property, value: anchor.value, line: anchor.line });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.selector}`.localeCompare(`${b.file}|${b.selector}`));
}

export function stockR33Violations(): FeatureCssViolation[] {
  return findR33Violations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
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

describe("r33_bottom_tray_guard", () => {
  it("r33_seeded_feature_fixed_bottom_fails_and_clean_rules_pass", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".mp-tray { position: fixed; left: 50%; bottom: 24px; }",
        ".mp-layer { position: fixed; inset: 0; }",
        ".mp-float { position: absolute; bottom: 0; }",
        ".mp-menu { position: fixed; top: 56px; right: 16px; }",
        ".mp-reset { position: fixed; inset: 0 0 auto; }",
      ].join("\n")],
      ["components/styles/components/selection-bar.css", ".mp-selection-bar { position: fixed; bottom: 40px; }"],
    ]);
    const violations = findR33Violations(sample);
    expect(violations.map((violation) => violation.selector)).toEqual([".mp-layer", ".mp-tray"]);
    expect(evaluateFeatureCssSites(violations, [])).toEqual([
      "new site features/demo/demo.css: .mp-layer",
      "new site features/demo/demo.css: .mp-tray",
    ]);
  });

  it("r33_allowlist_matches_file_selector_and_rejects_stale_entries", () => {
    const violation: FeatureCssViolation = {
      file: "features/demo/demo.css", selector: ".mp-tray", property: "bottom", value: "24px",
    };
    const entry: FeatureCssAllowEntry = { file: "features/demo/demo.css", selector: ".mp-tray", reason: "stock-freeze 2026-12-19" };
    expect(evaluateFeatureCssSites([violation], [entry])).toEqual([]);
    expect(evaluateFeatureCssSites([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .mp-tray",
    ]);
  });

  it("r33_bottom_tray_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    const allowlist = loadJsonArrayDir<FeatureCssAllowEntry>(R33_ALLOWLIST);
    expect(evaluateFeatureCssSites(stockR33Violations(), allowlist)).toEqual([]);
  });

  it("ui11_selection_action_bar_portals_to_shell_root", () => {
    const source = fs.readFileSync(path.join(SRC_ROOT, "components/SelectionActionBar.tsx"), "utf8");
    expect(source).toContain("createPortal");
    expect(source).toContain(".mp-shell");
  });
});
