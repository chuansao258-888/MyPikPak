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
import { classNameTokensOfJsx, elementSnippet, parseTsx } from "./tsx-guard-helpers";

// UIF-R31 / W4-A-5 (2026-12-19): overlay scrim markup only via the shared
// `OverlayScrim` entry point. No element may carry a class containing scrim,
// backdrop or dimmer outside components/OverlayScrim.tsx (a class passed to
// `<OverlayScrim className=…>` is the entry point itself and stays allowed).
// Stock sites live in allowlists/r31-scrim-markup/<folder>.json (shrink-only).

export const R31_MARKUP_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r31-scrim-markup");
const EXEMPT_FILE = "components/OverlayScrim.tsx";
const MARKER = /(scrim|backdrop|dimmer)/i;

export function findR31MarkupViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    if (file === EXEMPT_FILE) continue;
    const sourceFile = parseTsx(file, raw);
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tagName = node.tagName.getText(sourceFile);
        if (tagName !== "OverlayScrim") {
          const classTokens = classNameTokensOfJsx(node);
          if (classTokens.some((token) => MARKER.test(token))) {
            violations.push({
              file,
              snippet: elementSnippet(tagName, classTokens),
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

export function stockR31MarkupViolations(): SiteViolation[] {
  return findR31MarkupViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"])));
}

describe("r31_scrim_markup_guard", () => {
  it("r31_markup_seeded_scrim_fails_and_removing_it_passes", () => {
    const sample: SourceMap = new Map([
      ["features/demo/CollectionsPage.tsx", [
        'export function Demo() {',
        '  return <div>',
        '    <button className="mp-collection-drawer-scrim" />',
        '    <div className="mp-cover-backdrop" />',
        '    <OverlayScrim mode="column" className="mp-scrape-scrim" />',
        '    <span className="mp-clean" />',
        "  </div>;",
        "}",
      ].join("\n")],
      ["components/OverlayScrim.tsx", 'export function OverlayScrim() { return <div className="mp-overlay-scrim" />; }'],
    ]);
    const violations = findR31MarkupViolations(sample);
    expect(violations.map((violation) => violation.snippet)).toEqual([
      "<button.mp-collection-drawer-scrim>",
      "<div.mp-cover-backdrop>",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toEqual([
      "new site features/demo/CollectionsPage.tsx: <button.mp-collection-drawer-scrim>",
      "new site features/demo/CollectionsPage.tsx: <div.mp-cover-backdrop>",
    ]);

    const clean: SourceMap = new Map([[
      "features/demo/CollectionsPage.tsx",
      'export function Demo() { return <OverlayScrim mode="column" className="mp-scrape-scrim" />; }',
    ]]);
    expect(findR31MarkupViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist(findR31MarkupViolations(clean), [])).toEqual([]);
  });

  it("r31_markup_allowlist_matches_and_rejects_stale_entries", () => {
    const violation: SiteViolation = {
      file: "features/demo/Demo.tsx",
      snippet: "<button.mp-collection-drawer-scrim>",
    };
    const entry = {
      file: "features/demo/Demo.tsx",
      snippet: "<button.mp-collection-drawer-scrim>",
      reason: "stock-freeze 2026-12-19 (W4; migrate in 4c)",
    };
    expect(evaluateSiteAllowlist([violation], [entry])).toEqual([]);
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: <button.mp-collection-drawer-scrim>",
    ]);
  });

  it("r31_scrim_markup_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const violations = stockR31MarkupViolations();
    expect(violations.length).toBeGreaterThan(0);
    expect(evaluateSiteAllowlist(violations, loadSiteAllowlistDir(R31_MARKUP_ALLOWLIST))).toEqual([]);
  });
});
