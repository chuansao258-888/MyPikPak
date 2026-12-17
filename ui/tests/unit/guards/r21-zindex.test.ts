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

// UIF R21: z-index uses layering tokens (`--z-*`) or the two structural values
// `-1` (decorative back layer) and `0`; literals duplicate or exceed the layer
// map. Frozen stock sites live in allowlists/r21-zindex/<folder>.json. R21 note: keep
// `--z-menu` as the alias of `--z-popover` until Phase 3 and keep
// `--z-dialog-popover` above `--z-dialog`.

export const R21_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r21-zindex");
const TOKENS_CSS = "components/styles/tokens.css";

function isAllowedZValue(value: string): boolean {
  const normalized = normalizeSnippet(value);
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
    ["--z-selection-bar", "--z-menu"],
    ["--z-menu", "--z-dialog"],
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
  if (vars.has("--z-popover")) {
    const popover = vars.get("--z-popover");
    const menu = vars.get("--z-menu");
    if (menu !== undefined && menu !== "var(--z-popover)" && menu !== popover) {
      errors.push(`--z-menu (${menu}) must remain an alias of --z-popover (${popover})`);
    }
  }
  return errors;
}

export function stockR21Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css"]);
  return findR21Violations(readSources(SRC_ROOT, files));
}

describe("uif_r21_zindex", () => {
  it("r21_seeded_violation_new_literal_z_index_fails", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".bad { z-index: 20; }",
        ".bad2 { z-index: 60; }",
        ".ok { z-index: var(--z-dialog); }",
        ".ok2 { z-index: calc(var(--z-menu) - 1); }",
        ".ok3 { z-index: -1; }",
        ".ok4 { z-index: 0; }",
      ].join("\n"),
    ]]);
    const violations = findR21Violations(sample);
    expect(violations.map((v) => v.snippet)).toEqual([
      ".bad { z-index: 20; }",
      ".bad2 { z-index: 60; }",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(2);
  });

  it("dialog_nested_popover_above_dialog", () => {
    expect(findZTokenOrderErrors(":root { --z-dialog: 40; --z-dialog-popover: 60; }")).toEqual([]);
    expect(findZTokenOrderErrors(":root { --z-dialog: 40; --z-dialog-popover: 30; }")).toEqual([
      "--z-dialog-popover (30) must stay above --z-dialog (40)",
    ]);
    expect(findZTokenOrderErrors(":root { --z-popover: 30; --z-menu: 30; --z-dialog: 40; --z-toast: 50; }")).toEqual([]);
    expect(findZTokenOrderErrors(":root { --z-popover: 30; --z-menu: 20; }")).toEqual([
      "--z-menu (20) must remain an alias of --z-popover (30)",
    ]);
    const stockTokens = fs.readFileSync(path.join(SRC_ROOT, TOKENS_CSS), "utf8");
    expect(findZTokenOrderErrors(stockTokens)).toEqual([]);
  });

  it("r21_zindex_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR21Violations(), loadSiteAllowlistDir(R21_ALLOWLIST))).toEqual([]);
  });
});
