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

// W2A-R2: components/** never carries user-facing copy (architecture-boundaries Rule 2
// forbids importing locales/**; copy arrives through props or the App-level
// FolderPickerContext). No CJK characters (ideographs, CJK punctuation, fullwidth forms)
// and no \u escapes in those ranges outside comments. Frozen stock sites live in
// allowlists/components-no-copy/<folder>.json and may only shrink.

export const COMPONENTS_NO_COPY_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "components-no-copy");

const CJK_CHAR = /[\u3000-\u303f\u4e00-\u9fff\uff00-\uffef]/;
const UNICODE_ESCAPE = /\\u(?:\{([0-9a-fA-F]+)\}|([0-9a-fA-F]{4}))/g;

function inCjkRange(code: number): boolean {
  return (code >= 0x3000 && code <= 0x303f)
    || (code >= 0x4e00 && code <= 0x9fff)
    || (code >= 0xff00 && code <= 0xffef);
}

function hasCjkEscape(line: string): boolean {
  UNICODE_ESCAPE.lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = UNICODE_ESCAPE.exec(line))) {
    const code = Number.parseInt(match[1] ?? match[2] ?? "", 16);
    if (inCjkRange(code)) return true;
  }
  return false;
}

export function findComponentsNoCopyViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.startsWith("components/")) continue;
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    const lines = stripTsComments(raw).split("\n");
    for (let index = 0; index < lines.length; index++) {
      const line = lines[index] ?? "";
      if (!CJK_CHAR.test(line) && !hasCjkEscape(line)) continue;
      violations.push({ file, snippet: normalizeSnippet(line), line: index + 1 });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockComponentsNoCopyViolations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]).filter((file) => file.startsWith("components/"));
  return findComponentsNoCopyViolations(readSources(SRC_ROOT, files));
}

describe("components_no_copy", () => {
  it("cjk_literals_and_escapes_fail_but_comments_other_files_and_latin_escapes_pass", () => {
    const sample: SourceMap = new Map([
      ["components/Demo.tsx", [
        "// 注释里的中文不算文案",
        "/* 块注释：也不算 */",
        'const label = "保存";',
        'const fallback = "\\u4e0d\\u80fd";',
        'const punctuation = "\\uFF1A";',
        'const latin = "\\u0041";',
      ].join("\n")],
      ["features/demo/View.tsx", 'const copy = "保存";'],
    ]);
    const violations = findComponentsNoCopyViolations(sample);
    expect(violations.map(({ file, line }) => ({ file, line }))).toEqual([
      { file: "components/Demo.tsx", line: 4 },
      { file: "components/Demo.tsx", line: 3 },
      { file: "components/Demo.tsx", line: 5 },
    ]);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
  });

  it("allowlist_rejects_stale_entries", () => {
    const entry = {
      file: "components/Demo.tsx",
      snippet: 'const old = "旧";',
      reason: "stock-freeze 2026-12-19",
    };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry components/Demo.tsx: const old = \"旧\";",
    ]);
  });

  it("components_tree_has_no_copy_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockComponentsNoCopyViolations(), loadSiteAllowlistDir(COMPONENTS_NO_COPY_ALLOWLIST)))
      .toEqual([]);
  });
});
