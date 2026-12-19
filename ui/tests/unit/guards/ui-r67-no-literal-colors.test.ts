import postcss, { type Root } from "postcss";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, allowlistDir, allowlistFolderFor, findLiteralColors, loadJsonArrayDir, readSources, walkFiles, writeJsonArrayDir, type SourceMap } from "./guard-helpers";

// UI-R67a / UI-R73a guard: no palette literals in page CSS. Hex colours, rgb()/rgba()/
// hsl() literals and fixed-px blur() are banned outside tokens.css (the token source).
// Exceptions live in allowlists/ui-r67/<folder>.json as {file, pattern, count, reason, ruling}.
// The allowlist is count-keyed and subtract-only (UI-GUARD-R1): a new occurrence of a
// listed literal fails, a vanished occurrence fails until the count is lowered, and a
// wholly absent entry fails.
// Regenerate the baseline counts (subtract-only maintenance aid): UI_GUARDS_UPDATE=1 npx vitest run tests/unit/guards/ui-r67-no-literal-colors.test.ts

const ALLOWLIST_DIR = allowlistDir("ui-r67");
const TOKENS_FILE = "components/styles/tokens.css";

interface AllowlistEntry {
  file: string;
  pattern: string;
  count: number;
  reason: string;
  ruling: string;
}



/** file::pattern -> occurrence count across the scanned CSS sources. */
function scan(cssSources: SourceMap): Map<string, number> {
  const found = new Map<string, number>();
  for (const [file, css] of cssSources) {
    for (const [pattern, count] of findLiteralColors(css)) {
      const key = `${file}::${pattern}`;
      found.set(key, (found.get(key) ?? 0) + count);
    }
  }
  return found;
}

function evaluate(cssSources: SourceMap, allowlist: readonly AllowlistEntry[]): string[] {
  const found = scan(cssSources);
  const listed = new Map(allowlist.map((e) => [`${e.file}::${e.pattern}`, e]));
  const errors: string[] = [];
  for (const [key, n] of found) {
    const entry = listed.get(key);
    if (!entry) {
      const [file, pattern] = key.split("::");
      errors.push(`unlisted literal colour ${pattern} in ${file} (${n} occurrence${n === 1 ? "" : "s"})`);
    } else if (n > entry.count) {
      const [file, pattern] = key.split("::");
      errors.push(`new occurrence of allowlisted literal ${pattern} in ${file}: found ${n}, allowlisted ${entry.count} (subtract-only)`);
    }
  }
  for (const entry of allowlist) {
    const key = `${entry.file}::${entry.pattern}`;
    if (!Number.isInteger(entry.count) || (entry.count as number) < 1) {
      errors.push(`allowlist entry ${key} lacks a positive integer count`);
      continue;
    }
    const n = found.get(key) ?? 0;
    if (n < entry.count) {
      errors.push(`stale allowlist count ${key}: found ${n}, allowlisted ${entry.count}; lower the count (drop the entry at 0)`);
    }
    if (!entry.reason || !entry.ruling) errors.push(`allowlist entry ${key} lacks reason/ruling`);
  }
  return errors.sort();
}

function baselineSources(): SourceMap {
  const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
  sources.delete(TOKENS_FILE);
  return sources;
}

function loadAllowlist(): AllowlistEntry[] {
  return loadJsonArrayDir<AllowlistEntry>(ALLOWLIST_DIR);
}

describe("ui_r67_no_literal_colors", () => {
  it("flags unlisted literals, stale allowlist entries, and missing reason/ruling", () => {
    const sample: SourceMap = new Map([
      ["components/bad.css", ".a { color: #fff; background: rgba(0, 0, 0, 0.5); backdrop-filter: blur(10px); }"],
    ]);
    expect(findLiteralColors(".a{color:#fff}")).toEqual([["#fff", 1]]);
    const errors = evaluate(sample, []);
    expect(errors).toEqual([
      "unlisted literal colour #fff in components/bad.css (1 occurrence)",
      "unlisted literal colour blur(10px) in components/bad.css (1 occurrence)",
      "unlisted literal colour rgba(0, 0, 0, 0.5) in components/bad.css (1 occurrence)",
    ]);
    // Same sample passes when every pattern is allowlisted at count 1; an entry whose
    // pattern is wholly absent reports the stale error.
    expect(evaluate(sample, [
      { file: "components/bad.css", pattern: "#fff", count: 1, reason: "x", ruling: "y" },
      { file: "components/bad.css", pattern: "rgba(0, 0, 0, 0.5)", count: 1, reason: "x", ruling: "y" },
      { file: "components/bad.css", pattern: "blur(10px)", count: 1, reason: "x", ruling: "y" },
      { file: "components/gone.css", pattern: "#000", count: 1, reason: "x", ruling: "y" },
    ])).toEqual(["stale allowlist count components/gone.css::#000: found 0, allowlisted 1; lower the count (drop the entry at 0)"]);
    const malformed = ["#fff", "rgba(0, 0, 0, 0.5)", "blur(10px)"].map((p) => ({
      file: "components/bad.css", pattern: p, count: 1, reason: "x", ruling: "y",
    }));
    malformed[0] = { ...malformed[0]!, reason: "", ruling: "" };
    expect(evaluate(sample, malformed)).toEqual(["allowlist entry components/bad.css::#fff lacks reason/ruling"]);
    // Comments, strings and settings-driven blur()/calc() are not literals.
    expect(findLiteralColors("/* rgba(1, 2, 3, 4) */ .a { content: \"#fff\"; backdrop-filter: blur(calc(28px * var(--glass-blur-scale))); }"))
      .toEqual([]);
  });

  it("count-keyed (UI-GUARD-R1): a duplicate of a listed literal fails; a removed occurrence fails until lowered", () => {
    const dup: SourceMap = new Map([["components/dup.css", ".a { color: #fff; } .b { color: #fff; }"]]);
    const once: SourceMap = new Map([["components/dup.css", ".a { color: #fff; }"]]);
    const entry = (count: number): AllowlistEntry => ({ file: "components/dup.css", pattern: "#fff", count, reason: "r", ruling: "y" });
    // listed once, appears twice -> new occurrence fails
    expect(evaluate(dup, [entry(1)])).toEqual([
      "new occurrence of allowlisted literal #fff in components/dup.css: found 2, allowlisted 1 (subtract-only)",
    ]);
    expect(evaluate(dup, [entry(2)])).toEqual([]);
    // listed twice, one occurrence removed -> stale until the count is lowered
    expect(evaluate(once, [entry(2)])).toEqual([
      "stale allowlist count components/dup.css::#fff: found 1, allowlisted 2; lower the count (drop the entry at 0)",
    ]);
    expect(evaluate(once, [entry(1)])).toEqual([]);
    // count is required
    expect(evaluate(once, [{ file: "components/dup.css", pattern: "#fff", reason: "r", ruling: "y" } as unknown as AllowlistEntry]))
      .toEqual(["allowlist entry components/dup.css::#fff lacks a positive integer count"]);
  });

  it("ui_r67_named_and_system_colour_keywords_fail_outside_tokens_and_forced_colors", () => {
    const sample: SourceMap = new Map([[
      "features/demo/demo.css",
      [
        ".a { background: white; color: CanvasText; border-color: black; }",
        ".ok { color: transparent; background: currentColor; mask-image: linear-gradient(var(--color-black), transparent); }",
        '@media (forced-colors: active) { .b { background: Canvas; color: ButtonText; outline-color: Highlight; } }',
      ].join("\n"),
    ]]);
    expect(findLiteralColors(".a{color:white}")).toEqual([["white", 1]]);
    expect(evaluate(sample, [])).toEqual([
      "unlisted literal colour black in features/demo/demo.css (1 occurrence)",
      "unlisted literal colour canvastext in features/demo/demo.css (1 occurrence)",
      "unlisted literal colour white in features/demo/demo.css (1 occurrence)",
    ]);

    const clean: SourceMap = new Map([[
      "features/demo/clean.css",
      [
        ".a { color: var(--color-ink-primary); background: transparent; }",
        '@media (forced-colors: active) { .b { background: Canvas; color: ButtonText; } }',
      ].join("\n"),
    ]]);
    expect(evaluate(clean, [])).toEqual([]);
    expect(findLiteralColors(".a{color:var(--color-white)}")).toEqual([]);
  });

  it("repository CSS matches the count-keyed allowlist baseline exactly (subtract-only)", { timeout: 30_000 }, () => {
    const sources = baselineSources();
    const allowlist = loadAllowlist();
    if (process.env.UI_GUARDS_UPDATE === "1") {
      // Subtract-only (UI-R73a): the update aid may lower counts and drop entries, never add an
      // entry or raise a count. New literals need a reviewed, hand-written entry with its ruling.
      const found = scan(sources);
      const next: AllowlistEntry[] = allowlist
        .map((e) => ({ ...e, count: Math.min(e.count, found.get(`${e.file}::${e.pattern}`) ?? 0) }))
        .filter((e) => e.count > 0);
      writeJsonArrayDir(ALLOWLIST_DIR, next, (entry) => allowlistFolderFor(entry.file));
      return;
    }
    const errors = evaluate(sources, allowlist);
    expect(errors).toEqual([]);
    // Non-vacuity (matching uif_tokens R2): literals shrank to zero as lanes migrated,
    // so the scan itself must prove it ran over the repository CSS.
    expect(sources.size).toBeGreaterThan(20);
  });
});


// GATE-D6 (FB-11 root, 2026-12-19): CSS value integrity. A declaration value may not glue an
// identifier/hex run to var(...) (e.g. `var(--color-primary-fg)fff`) and its parentheses/var()
// must balance. Stock corrupt values live in allowlists/gate-d6-value-integrity/<folder>.json
// and may only shrink (lane E fixes the 4 player.css sites in wave 2).

const VALUE_ALLOWLIST_DIR = allowlistDir("gate-d6-value-integrity");

interface ValueAllowlistEntry {
  file: string;
  selector: string;
  value: string;
  reason: string;
}

export interface ValueIntegrityViolation {
  file: string;
  selector: string;
  value: string;
  issue: "glued-var" | "unbalanced-parens";
}

function blankCssStrings(value: string): string {
  return value.replace(/"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'/g, (match) => " ".repeat(match.length));
}

export function valueIntegrityIssues(rawValue: string): ("glued-var" | "unbalanced-parens")[] {
  const value = blankCssStrings(rawValue);
  const issues: ("glued-var" | "unbalanced-parens")[] = [];
  let depth = 0;
  for (let i = 0; i < value.length; i++) {
    if (value[i] === "(") depth++;
    else if (value[i] === ")") {
      depth--;
      if (depth < 0) { issues.push("unbalanced-parens"); depth = 0; }
    }
  }
  if (depth !== 0) issues.push("unbalanced-parens");
  const varPattern = /var\s*\(/gi;
  let match: RegExpExecArray | null;
  while ((match = varPattern.exec(value))) {
    const open = match.index + match[0].length - 1;
    let inner = 0;
    let close = -1;
    for (let i = open; i < value.length; i++) {
      if (value[i] === "(") inner++;
      else if (value[i] === ")") {
        inner--;
        if (inner === 0) { close = i; break; }
      }
    }
    if (close < 0) {
      if (!issues.includes("unbalanced-parens")) issues.push("unbalanced-parens");
      continue;
    }
    const before = value[match.index - 1];
    const after = value[close + 1];
    if ((before && /[A-Za-z0-9_-]/.test(before)) || (after && /[A-Za-z0-9_-]/.test(after))) {
      if (!issues.includes("glued-var")) issues.push("glued-var");
    }
  }
  return issues;
}

export function scanValueIntegrity(sources: SourceMap): ValueIntegrityViolation[] {
  const violations: ValueIntegrityViolation[] = [];
  for (const [file, css] of sources) {
    let root: Root;
    try {
      root = postcss.parse(css, { from: file });
    } catch (error) {
      violations.push({
        file,
        selector: "<parse-error>",
        value: error instanceof Error ? error.message : String(error),
        issue: "unbalanced-parens",
      });
      continue;
    }
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ").replace(/\s+/g, " ").trim();
      rule.walkDecls((decl) => {
        const issues = valueIntegrityIssues(decl.value);
        for (const issue of issues) {
          violations.push({ file, selector, value: decl.value.trim(), issue });
        }
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.selector}|${a.value}|${a.issue}`.localeCompare(`${b.file}|${b.selector}|${b.value}|${b.issue}`));
}

function evaluateValueIntegrity(
  violations: readonly ValueIntegrityViolation[],
  allowlist: readonly ValueAllowlistEntry[],
): string[] {
  const keyOf = (site: { file: string; selector: string; value: string }) => `${site.file}|${site.selector}|${site.value}`;
  const actual = new Map<string, ValueIntegrityViolation>();
  for (const violation of violations) actual.set(keyOf(violation), violation);
  const allowed = new Map(allowlist.map((entry) => [keyOf(entry), entry]));
  const errors: string[] = [];
  for (const entry of allowlist) {
    if (!entry.reason || !entry.reason.trim()) errors.push(`allowlist entry ${keyOf(entry)} lacks reason`);
  }
  for (const [key, violation] of actual) {
    if (!allowed.has(key)) errors.push(`invalid CSS value ${violation.issue} in ${key}`);
  }
  for (const [key, entry] of allowed) {
    if (!actual.has(key)) errors.push(`stale allowlist entry ${entry.file}: ${entry.selector} ${entry.value}`);
  }
  return errors.sort();
}

describe("gate_d6_css_value_integrity", () => {
  it("flags glued var() fragments and unbalanced parentheses", () => {
    expect(valueIntegrityIssues("var(--color-primary-fg)fff")).toEqual(["glued-var"]);
    expect(valueIntegrityIssues("calc(var(--space-1) + 2px")).toEqual(["unbalanced-parens"]);
    expect(valueIntegrityIssues("var(--x")).toEqual(["unbalanced-parens"]);
    expect(valueIntegrityIssues("fffvar(--color-primary-fg)")).toEqual(["glued-var"]);
    expect(valueIntegrityIssues("color-mix(in srgb, var(--color-primary-fg) 28%, transparent)")).toEqual([]);
    expect(valueIntegrityIssues("var(--color-primary-fg) 0%")).toEqual([]);
    const sample: SourceMap = new Map([
      ["features/demo/glued.css", ".mp-bad { color: var(--color-primary-fg)fff; }"],
      ["features/demo/unbalanced.css", ".mp-open { width: calc(var(--space-1) + 2px; }"],
    ]);
    const violations = scanValueIntegrity(sample);
    expect(violations.map((v) => v.issue)).toEqual(["glued-var", "unbalanced-parens"]);
    expect(evaluateValueIntegrity(violations, [])).toHaveLength(2);
  });

  it("repository CSS matches the shrink-only value-integrity allowlist", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
    const violations = scanValueIntegrity(sources);
    const allowlist = loadJsonArrayDir<ValueAllowlistEntry>(VALUE_ALLOWLIST_DIR);
    expect(evaluateValueIntegrity(violations, allowlist)).toEqual([]);
    expect(sources.size).toBeGreaterThan(20);
  });
});
