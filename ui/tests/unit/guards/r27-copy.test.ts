import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  normalizeSnippet,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R27 / UIF-08: user-facing copy lives in `locales/zh-CN/**`; `.ts` and
// `.tsx` outside locales/ and ipc/generated/ carry no CJK literals (comments are
// excluded; rename rule tokens in domain data are frozen in
// allowlists/r27-copy/<folder>.json, shrink-only).

export const R27_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r27-copy");
const CJK = /[\u4e00-\u9fff]/;

function isExcluded(file: string): boolean {
  return file.startsWith("locales/") || file.startsWith("ipc/generated/");
}

export function findR27Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (isExcluded(file)) continue;
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    const lines = stripTsComments(raw).split("\n");
    for (let index = 0; index < lines.length; index++) {
      const line = lines[index] ?? "";
      if (!CJK.test(line)) continue;
      violations.push({ file, snippet: normalizeSnippet(line), line: index + 1 });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR27Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  return findR27Violations(readSources(SRC_ROOT, files));
}

describe("uif_r27_copy", () => {
  it("r27_seeded_violation_cjk_string_and_ts_literal_fail_but_comments_and_locales_pass", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        '// 这是注释，不算文案',
        '/* 块注释 也是 */',
        'const label = "保存";',
      ].join("\n")],
      ["features/demo/data.ts", 'export const tokens = ["删除合集", "移到回收站"];'],
      ["locales/zh-CN/demo.ts", 'export const demo = "保存";'],
      ["ipc/generated/bindings.ts", 'export const generated = "保存";'],
    ]);
    const violations = findR27Violations(sample);
    expect(violations).toEqual([
      { file: "features/demo/data.ts", snippet: 'export const tokens = ["删除合集", "移到回收站"];', line: 1 },
      { file: "features/demo/Demo.tsx", snippet: 'const label = "保存";', line: 3 },
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(2);
  });

  it("r27_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: 'const old = "旧";', reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      'stale allowlist entry features/demo/Demo.tsx: const old = "旧";',
    ]);
  });

  it("r27_copy_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR27Violations(), loadSiteAllowlistDir(R27_ALLOWLIST))).toEqual([]);
  });
});
