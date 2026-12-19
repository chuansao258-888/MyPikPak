import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";
import { classNameTokensOfJsx, elementSnippet, jsxAttributeLiteral, parseTsx } from "./tsx-guard-helpers";

// CONS-R16 / W4-A-1,2,6,7 (2026-12-19): pages render shared controls only. TSX under
// features/** and app/** may not render raw <select>, <textarea>, <input> (hidden/file
// stay allowed for shared components) or <button>; pages use Button, IconButton,
// HeaderActionButton, Input, FieldShell, Checkbox, Toggle, Slider, Select and shared
// menu items (MenuItem, FilterChip, FilterChips, TabButton, ActionButton, Textarea).
// W4-A-4c (M508, 2026-12-19) migrated all 125 frozen stock sites; the
// allowlists/raw-controls/<folder>.json files are empty and any new raw site fails.

export const RAW_CONTROLS_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "raw-controls");
const RAW_TAGS = new Set(["select", "textarea", "input", "button"]);
const ALLOWED_INPUT_TYPES = new Set(["hidden", "file"]);

export function findRawControlViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    if (!file.startsWith("features/") && !file.startsWith("app/")) continue;
    const sourceFile = parseTsx(file, raw);
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        if (ts.isIdentifier(node.tagName) && RAW_TAGS.has(node.tagName.text)) {
          const tag = node.tagName.text;
          const type = jsxAttributeLiteral(node, "type")?.toLowerCase() ?? "";
          const allowedInput = tag === "input" && ALLOWED_INPUT_TYPES.has(type);
          if (!allowedInput) {
            violations.push({
              file,
              snippet: elementSnippet(tag, classNameTokensOfJsx(node)),
              line: sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1,
            });
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockRawControlViolations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".tsx"]).filter((file) => file.startsWith("features/") || file.startsWith("app/"));
  return findRawControlViolations(readSources(SRC_ROOT, files));
}

describe("raw_controls_guard", () => {
  it("raw_controls_seeded_violation_fails_and_removing_it_passes", () => {
    const sample: SourceMap = new Map([[
      "features/demo/Demo.tsx",
      [
        "export function Demo() {",
        "  return <div>",
        '    <select value="a"><option value="a">A</option></select>',
        "    <textarea />",
        '    <input type="text" />',
        '    <input type="checkbox" />',
        '    <input type="hidden" />',
        '    <input type="file" />',
        '    <button type="button" className="mp-demo-btn">x</button>',
        "  </div>;",
        "}",
      ].join("\n"),
    ]]);
    const violations = findRawControlViolations(sample);
    expect(violations.map((violation) => violation.snippet)).toEqual([
      "<button.mp-demo-btn>",
      "<input>",
      "<input>",
      "<select>",
      "<textarea>",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toEqual([
      "new site features/demo/Demo.tsx: <button.mp-demo-btn>",
      "new site features/demo/Demo.tsx: <input>",
      "new site features/demo/Demo.tsx: <input>",
      "new site features/demo/Demo.tsx: <select>",
      "new site features/demo/Demo.tsx: <textarea>",
    ]);

    const clean: SourceMap = new Map([[
      "features/demo/Demo.tsx",
      'export function Demo() { return <div><Button>x</Button><Input type="hidden" /><Input type="file" /></div>; }',
    ]]);
    expect(findRawControlViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist(findRawControlViolations(clean), [])).toEqual([]);
  });

  it("raw_controls_allowlist_matches_and_rejects_stale_entries", () => {
    const violation: SiteViolation = { file: "features/demo/Demo.tsx", snippet: "<select>" };
    const entry = {
      file: "features/demo/Demo.tsx",
      snippet: "<select>",
      reason: "stock-freeze 2026-12-19 (W4; migrate in 4c)",
    };
    expect(evaluateSiteAllowlist([violation], [entry])).toEqual([]);
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: <select>",
    ]);
  });

  it("raw_controls_tree_stays_empty_with_empty_allowlists", { timeout: 30_000 }, () => {
    // Non-vacuity: the seeded sample above proves the scanner finds raw controls;
    // after the 4c migration the stock tree must report zero sites and the
    // allowlist directories must stay empty (shrink-to-zero complete).
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]).filter((file) => file.startsWith("features/") || file.startsWith("app/")));
    expect(sources.size).toBeGreaterThan(80);
    const violations = stockRawControlViolations();
    expect(violations).toEqual([]);
    const allowlist = loadSiteAllowlistDir(RAW_CONTROLS_ALLOWLIST);
    expect(allowlist).toEqual([]);
    expect(evaluateSiteAllowlist(violations, allowlist)).toEqual([]);
  });
});
