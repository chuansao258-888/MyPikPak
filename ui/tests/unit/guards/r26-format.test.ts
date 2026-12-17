import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  lineNumberAt,
  lineSnippetAt,
  loadSiteAllowlistDir,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R26 / UIF-08: display formatting lives in `domain/format.ts`; numeric
// precision (`Intl.Collator`, spring/CSS math) is not display formatting and
// is not matched. Frozen stock sites are in allowlists/r26-format/<folder>.json.

export const R26_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r26-format");
const FORMAT_ENTRY_PREFIX = "domain/format";
const DISPLAY_FORMAT = /\.toLocaleString\s*\(|\.toFixed\s*\(|\bIntl\.(?:DateTimeFormat|NumberFormat)\b/g;

export function findR26Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (file.startsWith(FORMAT_ENTRY_PREFIX)) continue;
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    const hit = new Map<number, string>();
    for (const match of source.matchAll(DISPLAY_FORMAT)) {
      const line = lineNumberAt(source, match.index ?? 0);
      hit.set(line, lineSnippetAt(source, match.index ?? 0));
    }
    for (const [line, snippet] of [...hit].sort((a, b) => a[0] - b[0])) {
      violations.push({ file, snippet, line });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR26Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  return findR26Violations(readSources(SRC_ROOT, files));
}

describe("uif_r26_format", () => {
  it("r26_seeded_violation_new_display_formatting_fails", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        'const a = count.toLocaleString();',
        'const b = size.toFixed(2);',
        'const c = new Intl.DateTimeFormat("zh-CN").format(day);',
        'const d = new Intl.NumberFormat("zh-CN").format(count);',
        'const ok = new Intl.Collator("zh-CN", { numeric: true });',
      ].join("\n")],
      ["domain/format.ts", 'export const ok = size.toFixed(2);'],
    ]);
    const violations = findR26Violations(sample);
    expect(violations).toHaveLength(4);
    expect(violations.some((v) => v.snippet.includes("Intl.Collator"))).toBe(false);
    expect(violations.some((v) => v.file === "domain/format.ts")).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(4);
  });

  it("r26_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: "const a = count.toLocaleString();", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: const a = count.toLocaleString();",
    ]);
  });

  it("r26_format_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR26Violations(), loadSiteAllowlistDir(R26_ALLOWLIST))).toEqual([]);
  });
});
