import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  directJsxAttrValue,
  evaluateSiteAllowlist,
  hasJsxAttr,
  jsxChildren,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R28 / UIF-11: `Button` / `IconButton` never hand-roll spinner markup in
// their children, and shared action buttons whose onClick runs async work carry
// the `pending` prop (no double submit). Frozen stock sites live in
// allowlists/r28-pending/<folder>.json.

export const R28_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r28-pending");
const ACTION_COMPONENTS = new Set(["Button", "IconButton", "HeaderActionButton"]);
const SPINNER_MARKUP = /<Spinner\b|mp-spinner\b/;
const ASYNC_ON_CLICK = /\bvoid\s|async\s*\(|async\s+function|\.then\s*\(|\bPromise\./;

export function findR28Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    for (const tag of parseAllOpeningTags(source)) {
      const opening = normalizeSnippet(source.slice(tag.start, tag.end + 1));
      if (tag.name === "Button" || tag.name === "IconButton") {
        const spinner = SPINNER_MARKUP.exec(jsxChildren(source, tag));
        if (spinner) {
          violations.push({ file, snippet: normalizeSnippet(`${opening} ${spinner[0]}`), line: tag.line });
        }
      }
      if (!ACTION_COMPONENTS.has(tag.name)) continue;
      const onClick = directJsxAttrValue(tag.attrs, "onClick");
      const hasPending = directJsxAttrValue(tag.attrs, "pending") !== undefined || hasJsxAttr(tag.attrs, "pending");
      if (onClick !== undefined && ASYNC_ON_CLICK.test(onClick) && !hasPending) {
        violations.push({ file, snippet: opening, line: tag.line });
      }
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR28Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".tsx"]);
  return findR28Violations(readSources(SRC_ROOT, files));
}

describe("uif_r28_pending", () => {
  it("r28_seeded_violation_manual_spinner_and_async_without_pending_fail", () => {
    const sample: SourceMap = new Map([[
      "features/demo/Demo.tsx",
      [
        'const a = <Button onClick={() => void save()}>保存</Button>;',
        'const b = <Button pending={busy} onClick={() => void save()}>保存</Button>;',
        'const c = <Button onClick={() => setOpen(true)}>打开</Button>;',
        'const d = <Button onClick={async () => { await save(); }}>保存</Button>;',
        'const e = <Button><Spinner size="sm" /></Button>;',
        'const f = <IconButton label="x"><span className="mp-spinner" /></IconButton>;',
      ].join("\n"),
    ]]);
    const violations = findR28Violations(sample);
    expect(violations).toHaveLength(4);
    expect(violations.some((v) => v.snippet.includes("pending={busy}"))).toBe(false);
    expect(violations.some((v) => v.snippet.includes("setOpen(true)"))).toBe(false);
    expect(violations.some((v) => v.snippet.includes("Spinner"))).toBe(true);
    expect(violations.some((v) => v.snippet.includes("mp-spinner"))).toBe(true);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(4);
  });

  it("r28_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: "<Button>", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: <Button>",
    ]);
  });

  it("r28_pending_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR28Violations(), loadSiteAllowlistDir(R28_ALLOWLIST))).toEqual([]);
  });
});
