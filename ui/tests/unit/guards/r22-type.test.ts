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
const PX_SIZE = /(?:^|[^\w.-])(?:\d+\.?\d*|\.\d+)px\b/i;
const PRE_SIZE_KEYWORDS = new Set([
  "normal", "italic", "oblique", "small-caps", "bold", "bolder", "lighter",
  "ultra-condensed", "extra-condensed", "condensed", "semi-condensed",
  "semi-expanded", "expanded", "extra-expanded", "ultra-expanded",
]);
const CSS_WIDE_KEYWORDS = new Set(["inherit", "initial", "unset", "revert", "revert-layer"]);

function splitTopLevelWhitespace(value: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let depth = 0;
  let quote: string | null = null;
  for (let i = 0; i < value.length; i++) {
    const ch = value[i] as string;
    if (quote) {
      current += ch;
      if (ch === "\\") {
        i++;
        if (i < value.length) current += value[i];
      } else if (ch === quote) quote = null;
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
      current += ch;
    } else if (ch === "(") {
      depth++;
      current += ch;
    } else if (ch === ")") {
      depth = Math.max(0, depth - 1);
      current += ch;
    } else if (/\s/.test(ch) && depth === 0) {
      if (current) {
        tokens.push(current);
        current = "";
      }
    } else {
      current += ch;
    }
  }
  if (current) tokens.push(current);
  return tokens;
}

function sizeComponent(token: string): string {
  let depth = 0;
  for (let i = 0; i < token.length; i++) {
    const ch = token[i];
    if (ch === "(") depth++;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    else if (ch === "/" && depth === 0) return token.slice(0, i);
  }
  return token;
}

/** R22 extension (W4-A-14): literal px in the size slot of the `font` shorthand. */
export function fontShorthandHasLiteralPx(value: string): boolean {
  const cleaned = value.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/!important/gi, " ");
  const tokens = splitTopLevelWhitespace(cleaned.trim());
  const first = tokens[0]?.toLowerCase();
  if (first && CSS_WIDE_KEYWORDS.has(first)) return false;
  for (const token of tokens) {
    const lower = token.toLowerCase();
    if (PRE_SIZE_KEYWORDS.has(lower) || /^\d{1,3}$/.test(lower)) continue;
    return PX_SIZE.test(sizeComponent(token));
  }
  return false;
}

export function findR22Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const { file, root } of parseCssTrees(sources)) {
    if (file === TOKENS_CSS) continue;
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        const prop = decl.prop.toLowerCase();
        if (prop === "font-size") {
          if (!PX_SIZE.test(decl.value)) return;
        } else if (prop === "font") {
          if (!fontShorthandHasLiteralPx(decl.value)) return;
        } else {
          return;
        }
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

  it("r22_font_shorthand_seeded_px_fails_and_tokenized_shorthand_passes", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".bad { font: 700 28px/1.25 var(--font-sans, serif); }",
        ".bad2 { font: 600 32px/1.2 Georgia, serif; }",
        ".bad3 { font: 14px/1.65 var(--font-sans); }",
        ".ok { font: 700 var(--font-size-28)/1.25 var(--font-sans, serif); }",
        ".ok2 { font: inherit; }",
        ".ok3 { font: italic 1rem/1.5 Georgia, serif; }",
      ].join("\n"),
    ]]);
    const violations = findR22Violations(sample);
    expect(violations.map((violation) => violation.snippet)).toEqual([
      ".bad { font: 700 28px/1.25 var(--font-sans, serif); }",
      ".bad2 { font: 600 32px/1.2 Georgia, serif; }",
      ".bad3 { font: 14px/1.65 var(--font-sans); }",
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
    expect(findR22Violations(new Map([["features/demo/clean.css", ".ok { font: 700 var(--font-size-28)/1.25 var(--font-sans); } .ok2 { font: inherit; }"]]))).toEqual([]);
    expect(evaluateSiteAllowlist([], [])).toEqual([]);
  });

  it("r22_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/demo.css", snippet: ".gone { font-size: 13px; }", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .gone { font-size: 13px; }",
    ]);
  });

  it("r22_type_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const violations = stockR22Violations();
    // W4 close-out (M1 batch, 2026-12-19): the last frozen px-font sites migrated to
    // `--font-size-*` tokens; production stock is zero. Detection is proven by the
    // seeded positive fixtures above.
    expect(violations).toEqual([]);
    expect(evaluateSiteAllowlist(violations, loadSiteAllowlistDir(R22_ALLOWLIST))).toEqual([]);
  });
});
