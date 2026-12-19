import fs from "node:fs";
import path from "node:path";
import postcss from "postcss";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";
import { collectJsxStyleSites, elementSnippet, parseTsx } from "./tsx-guard-helpers";

// UIF R21: z-index uses layering tokens (`--z-*`) or the two structural values
// `-1` (decorative back layer) and `0`; literals duplicate or exceed the layer
// map. Frozen stock sites live in allowlists/r21-zindex/<folder>.json. Phase 3
// migrated the last `--z-menu` uses to `--z-popover` and removed the alias;
// keep `--z-dialog-popover` above `--z-dialog`.

export const R21_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r21-zindex");
const TOKENS_CSS = "components/styles/tokens.css";

function isAllowedZValue(value: string): boolean {
  const normalized = normalizeSnippet(value);
  if (/var\(--z-menu\)/i.test(normalized)) return false;
  if (/^(?:var\(--z-[a-z0-9-]+\)|-1|0)$/i.test(normalized)) return true;
  return /^calc\(\s*var\(--z-[a-z0-9-]+\)\s*[-+]\s*\d+\s*\)$/i.test(normalized);
}

export function findR21Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const { file, root } of parseCssTrees(sources)) {
    if (file === TOKENS_CSS) continue;
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        if (decl.prop.toLowerCase() !== "z-index") return;
        if (isAllowedZValue(decl.value)) return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

function numericToken(vars: ReadonlyMap<string, string>, name: string): number | null {
  const value = vars.get(name);
  if (value === undefined) return null;
  if (!/^-?\d+(?:\.\d+)?$/.test(value.trim())) return null;
  return Number.parseFloat(value);
}

/** Pure layer-map invariants for the `--z-*` tokens in a stylesheet. */
export function findZTokenOrderErrors(css: string): string[] {
  const vars = new Map<string, string>();
  postcss.parse(css).walkDecls((decl) => {
    if (decl.prop.startsWith("--z-")) vars.set(decl.prop, normalizeSnippet(decl.value));
  });
  const errors: string[] = [];
  const ordered: [string, string][] = [
    ["--z-selection-bar", "--z-popover"],
    ["--z-popover", "--z-dialog"],
    ["--z-dialog", "--z-toast"],
  ];
  for (const [below, above] of ordered) {
    const a = numericToken(vars, below);
    const b = numericToken(vars, above);
    if (a !== null && b !== null && !(a < b)) {
      errors.push(`${below} (${a}) must stay below ${above} (${b})`);
    }
  }
  if (vars.has("--z-dialog-popover")) {
    const dialog = numericToken(vars, "--z-dialog");
    const nested = numericToken(vars, "--z-dialog-popover");
    if (dialog !== null && nested !== null && !(nested > dialog)) {
      errors.push(`--z-dialog-popover (${nested}) must stay above --z-dialog (${dialog})`);
    }
  }
  if (vars.has("--z-menu")) {
    errors.push("--z-menu was retired in Phase 3; use --z-popover");
  }
  return errors;
}

export function stockR21Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css"]);
  return findR21Violations(readSources(SRC_ROOT, files));
}

// W4-A-12 (2026-12-19): inline TSX style literals count too — literal `zIndex`
// (numeric or non-token string) and inline `position: fixed|sticky` (the CSS
// position rules are bypassed otherwise). Stock sites share the r21 allowlist.
export function findR21InlineViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const sourceFile = parseTsx(file, raw);
    for (const site of collectJsxStyleSites(sourceFile)) {
      for (const literal of site.literals) {
        if (literal.property === "z-index") {
          const allowed = literal.kind === "string" || literal.kind === "number"
            ? isAllowedZValue(literal.kind === "string" ? literal.value : literal.text)
            : true;
          if (allowed) continue;
          violations.push({
            file,
            snippet: elementSnippet(site.tagName, site.classTokens, `z-index: ${literal.text}`),
            line: literal.line,
          });
        } else if (literal.property === "position" && literal.kind === "string") {
          const value = literal.value.toLowerCase();
          if (value !== "fixed" && value !== "sticky") continue;
          violations.push({
            file,
            snippet: elementSnippet(site.tagName, site.classTokens, `position: ${value}`),
            line: literal.line,
          });
        }
      }
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR21InlineViolations(): SiteViolation[] {
  return findR21InlineViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"])));
}

describe("uif_r21_zindex", () => {
  it("r21_seeded_violation_new_literal_z_index_fails", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".bad { z-index: 20; }",
        ".bad2 { z-index: 60; }",
        ".bad3 { z-index: var(--z-menu); }",
        ".ok { z-index: var(--z-dialog); }",
        ".ok2 { z-index: calc(var(--z-popover) - 1); }",
        ".ok3 { z-index: -1; }",
        ".ok4 { z-index: 0; }",
      ].join("\n"),
    ]]);
    const violations = findR21Violations(sample);
    expect(violations.map((v) => v.snippet)).toEqual([
      ".bad { z-index: 20; }",
      ".bad2 { z-index: 60; }",
      ".bad3 { z-index: var(--z-menu); }",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
  });

  it("dialog_nested_popover_above_dialog", () => {
    expect(findZTokenOrderErrors(":root { --z-dialog: 40; --z-dialog-popover: 60; }")).toEqual([]);
    expect(findZTokenOrderErrors(":root { --z-dialog: 40; --z-dialog-popover: 30; }")).toEqual([
      "--z-dialog-popover (30) must stay above --z-dialog (40)",
    ]);
    expect(findZTokenOrderErrors(":root { --z-popover: 30; --z-dialog: 40; --z-toast: 50; }")).toEqual([]);
    expect(findZTokenOrderErrors(":root { --z-popover: 40; --z-dialog: 40; }")).toEqual([
      "--z-popover (40) must stay below --z-dialog (40)",
    ]);
    expect(findZTokenOrderErrors(":root { --z-popover: 30; --z-menu: 30; }")).toEqual([
      "--z-menu was retired in Phase 3; use --z-popover",
    ]);
    const stockTokens = fs.readFileSync(path.join(SRC_ROOT, TOKENS_CSS), "utf8");
    expect(findZTokenOrderErrors(stockTokens)).toEqual([]);
    expect(stockTokens).not.toMatch(/--z-menu\s*:/);
  });

  it("r21_inline_zindex_and_position_seeded_violation_fails_and_removing_it_passes", () => {
    const sample: SourceMap = new Map([[
      "app/LoginWorkspace.tsx",
      [
        "export function Demo() {",
        "  return <div>",
        '    <div style={{ position: "fixed", bottom: 24, zIndex: 2 }} />',
        '    <div style={{ position: "sticky", right: 0 }} />',
        '    <div style={{ zIndex: "var(--z-popover)" }} />',
        '    <div style={{ zIndex: -1 }} />',
        '    <div style={{ zIndex: 0 }} />',
        "  </div>;",
        "}",
      ].join("\n"),
    ]]);
    const violations = findR21InlineViolations(sample);
    expect(violations.map((violation) => violation.snippet)).toEqual([
      "<div> position: fixed",
      "<div> position: sticky",
      "<div> z-index: 2",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toEqual([
      "new site app/LoginWorkspace.tsx: <div> position: fixed",
      "new site app/LoginWorkspace.tsx: <div> position: sticky",
      "new site app/LoginWorkspace.tsx: <div> z-index: 2",
    ]);

    const clean: SourceMap = new Map([[
      "app/LoginWorkspace.tsx",
      'export function Demo() { return <div><div style={{ zIndex: "var(--z-popover)" }} /><div style={{ zIndex: 0 }} /><div style={{ position: "relative" }} /></div>; }',
    ]]);
    expect(findR21InlineViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist(findR21InlineViolations(clean), [])).toEqual([]);
  });

  it("r21_zindex_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const allowlist = loadSiteAllowlistDir(R21_ALLOWLIST);
    const inline = stockR21InlineViolations();
    expect(inline.length).toBeGreaterThan(0);
    expect(evaluateSiteAllowlist([...stockR21Violations(), ...inline], allowlist)).toEqual([]);
  });
});
