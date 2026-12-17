import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  classNameTokens,
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R24 / UIF-11: `EmptyState` is not a loading state (use `LoadingState`)
// and custom `mp-*-empty` state classes live only in `components/states/**`.
// Frozen stock sites are in allowlists/r24-states/<folder>.json.

export const R24_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r24-states");
const STATES_PREFIX = "components/states/";
const LOADING_EMPTY_STATE = /LOADING_COPY|loadingTitle|loadingDesc|正在加载/;

export function isCustomEmptyToken(token: string): boolean {
  if (!/^mp-/.test(token)) return false;
  if (token.startsWith("mp-empty-")) return false;
  if (!/-empty(?:-|$)/.test(token)) return false;
  // "清空回收站" action button, not an empty-state class.
  if (token === "mp-trash-empty-btn") return false;
  return true;
}

export function findR24Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  const seen = new Set<string>();
  const push = (file: string, snippet: string, line?: number) => {
    const key = `${file}|${snippet}`;
    if (seen.has(key)) return;
    seen.add(key);
    violations.push({ file, snippet, line });
  };
  const cssSources: SourceMap = new Map([...sources].filter(([file]) => file.endsWith(".css")));
  for (const { file, root } of parseCssTrees(cssSources)) {
    if (file.startsWith(STATES_PREFIX)) continue;
    root.walkRules((rule) => {
      for (const selector of rule.selectors) {
        for (const match of selector.matchAll(/\.(mp-[\w-]+)/g)) {
          const token = match[1] as string;
          if (isCustomEmptyToken(token)) push(file, token, rule.source?.start?.line);
        }
      }
    });
  }
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    for (const tag of parseAllOpeningTags(source)) {
      for (const token of classNameTokens(tag.attrs)) {
        if (file.startsWith(STATES_PREFIX)) continue;
        if (isCustomEmptyToken(token)) push(file, token, tag.line);
      }
      if (tag.name !== "EmptyState") continue;
      if (!LOADING_EMPTY_STATE.test(tag.attrs)) continue;
      push(file, normalizeSnippet(source.slice(tag.start, tag.end + 1)), tag.line);
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR24Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".tsx"]);
  return findR24Violations(readSources(SRC_ROOT, files));
}

describe("uif_r24_states", () => {
  it("r24_seeded_violation_loading_empty_state_and_custom_empty_class_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        'const loading = <EmptyState icon="clock" title={LOADING_COPY} description="" />;',
        'const empty = <EmptyState icon="folder" title="暂无内容" description="" />;',
        'const custom = <div className="mp-demo-empty">x</div>;',
        'const shared = <div className="mp-empty-state">x</div>;',
      ].join("\n")],
      ["features/demo/demo.css", ".mp-demo-empty { color: inherit; }"],
      ["components/states/LoadingState.tsx", 'const ok = <div className="mp-loading-state-empty">x</div>;'],
    ]);
    const violations = findR24Violations(sample);
    expect(violations).toEqual(expect.arrayContaining([
      expect.objectContaining({ file: "features/demo/Demo.tsx", snippet: '<EmptyState icon="clock" title={LOADING_COPY} description="" />' }),
      expect.objectContaining({ file: "features/demo/Demo.tsx", snippet: "mp-demo-empty" }),
      expect.objectContaining({ file: "features/demo/demo.css", snippet: "mp-demo-empty" }),
    ]));
    expect(violations).toHaveLength(3);
    expect(violations.some((v) => v.snippet.includes("mp-empty-state"))).toBe(false);
    expect(violations.some((v) => v.file.startsWith("components/states/"))).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
  });

  it("r24_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: "mp-demo-empty", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: mp-demo-empty",
    ]);
  });

  it("r24_states_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR24Violations(), loadSiteAllowlistDir(R24_ALLOWLIST))).toEqual([]);
  });
});
