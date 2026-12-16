import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  lineNumberAt,
  lineSnippetAt,
  loadSiteAllowlistDir,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R29 / UIF-10: focus rings come from the shared components / `--focus-ring`
// (feature CSS declares no `outline`), and global keydown listeners live in the
// shortcut registry (future `components/shortcuts/**`); existing bootstrap,
// Escape-dismiss and drag listeners are frozen in allowlists/r29-focus/<folder>.json.

export const R29_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r29-focus");
const SHORTCUTS_PREFIX = "components/shortcuts/";
const KEYDOWN_LISTENER = /(?:window|document)\.addEventListener\(\s*["']key(?:down|up|press)["']/g;

function isFeatureCss(file: string): boolean {
  return file.startsWith("features/") || file.startsWith("components/styles/features/");
}

export function findR29Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && isFeatureCss(file)) cssSources.set(file, raw);
  }
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        if (decl.prop.toLowerCase() !== "outline") return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  for (const [file, raw] of sources) {
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    if (file.startsWith(SHORTCUTS_PREFIX)) continue;
    const source = stripTsComments(raw);
    for (const match of source.matchAll(KEYDOWN_LISTENER)) {
      violations.push({
        file,
        snippet: lineSnippetAt(source, match.index ?? 0),
        line: lineNumberAt(source, match.index ?? 0),
      });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR29Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".ts", ".tsx"]);
  return findR29Violations(readSources(SRC_ROOT, files));
}

describe("uif_r29_focus", () => {
  it("r29_seeded_violation_feature_outline_and_global_keydown_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", ".mp-demo:focus-visible { outline: 2px solid var(--color-accent-ring); }"],
      ["components/styles/features/demo.css", ".mp-shared:focus-visible { outline: 2px solid Highlight; }"],
      ["features/demo/Demo.tsx", 'window.addEventListener("keydown", onKey);'],
      ["features/demo/drag.ts", 'document.addEventListener("keydown", handle, true);'],
      ["components/shortcuts/registry.ts", 'window.addEventListener("keydown", handle);'],
      ["components/styles/components/shared-controls.css", ".mp-ok:focus-visible { outline: 2px solid var(--color-accent-ring); }"],
    ]);
    const violations = findR29Violations(sample);
    expect(violations.filter((v) => v.file.endsWith(".css")).map((v) => v.file)).toEqual([
      "components/styles/features/demo.css",
      "features/demo/demo.css",
    ]);
    expect(violations.filter((v) => v.file.endsWith(".ts") || v.file.endsWith(".tsx")).map((v) => v.file)).toEqual([
      "features/demo/Demo.tsx",
      "features/demo/drag.ts",
    ]);
    expect(violations.some((v) => v.file.startsWith("components/shortcuts/"))).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(4);
  });

  it("r29_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: 'window.addEventListener("keydown", old);', reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      'stale allowlist entry features/demo/Demo.tsx: window.addEventListener("keydown", old);',
    ]);
  });

  it("r29_focus_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR29Violations(), loadSiteAllowlistDir(R29_ALLOWLIST))).toEqual([]);
  });
});
