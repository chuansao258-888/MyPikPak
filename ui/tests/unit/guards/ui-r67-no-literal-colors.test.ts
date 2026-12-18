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

  it("repository CSS matches the count-keyed allowlist baseline exactly (subtract-only)", () => {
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
