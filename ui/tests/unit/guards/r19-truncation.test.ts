import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  classNameTokens,
  cssDeclarationSite,
  evaluateSiteAllowlist,
  hasJsxAttr,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteAllowlistEntry,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R19: truncation has one utility module (`works/truncate.css` +
// `Truncate`). No new `text-overflow` / line-clamp declaration outside it, and
// every element carrying the truncation utility class exposes the full text via
// `title` or `aria-label`. Frozen stock sites live in
// allowlists/r19-truncation/<folder>.json.

export const R19_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r19-truncation");

const TRUNCATE_CSS = "components/works/truncate.css";
const TRUNCATE_CLASSES = new Set(["mp-text-truncate", "mp-text-clamp-2"]);

export function findR19CssViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  const cssSources: SourceMap = new Map([...sources].filter(([file]) => file.endsWith(".css")));
  for (const { file, root } of parseCssTrees(cssSources)) {
    if (file === TRUNCATE_CSS) continue;
    root.walkRules((rule) => {
      const selector = rule.selectors.join(", ");
      rule.walkDecls((decl) => {
        const prop = decl.prop.toLowerCase();
        if (prop !== "text-overflow" && prop !== "-webkit-line-clamp" && prop !== "line-clamp") return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  return violations;
}

export function findR19TsxViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const source = stripTsComments(raw);
    for (const tag of parseAllOpeningTags(source)) {
      const tokens = classNameTokens(tag.attrs);
      if (!tokens.some((token) => TRUNCATE_CLASSES.has(token))) continue;
      if (hasJsxAttr(tag.attrs, "title") || hasJsxAttr(tag.attrs, "aria-label")) continue;
      violations.push({
        file,
        snippet: normalizeSnippet(source.slice(tag.start, tag.end + 1)),
        line: tag.line,
      });
    }
  }
  return violations;
}

export function findR19Violations(sources: SourceMap): SiteViolation[] {
  return [...findR19CssViolations(sources), ...findR19TsxViolations(sources)]
    .sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR19Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".tsx"]);
  return findR19Violations(readSources(SRC_ROOT, files));
}

describe("uif_r19_truncation", () => {
  it("r19_seeded_violation_new_ellipsis_and_titless_truncate_fail", () => {
    const sample: SourceMap = new Map<string, string>([
      ["components/works/truncate.css", ".mp-text-truncate { text-overflow: ellipsis; }"],
      ["features/demo/new.css", ".mp-demo-name { overflow: hidden; text-overflow: ellipsis; -webkit-line-clamp: 2; }"],
      ["features/demo/Demo.tsx", [
        'const ok = <span className="mp-text-truncate" title={name}>ok</span>;',
        'const bad = <span className="mp-text-clamp-2">{name}</span>;',
        'const labelled = <span className="mp-text-truncate" aria-label={name}>ok</span>;',
      ].join("\n")],
    ]);
    const violations = findR19Violations(sample);
    expect(violations.filter((v) => v.file === "components/works/truncate.css")).toEqual([]);
    expect(violations.filter((v) => v.file === "features/demo/new.css")).toHaveLength(2);
    expect(violations).toEqual(expect.arrayContaining([
      expect.objectContaining({ file: "features/demo/Demo.tsx", snippet: '<span className="mp-text-clamp-2">' }),
    ]));
    expect(violations.filter((v) => v.file === "features/demo/Demo.tsx")).toHaveLength(1);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
  });

  it("r19_allowlist_bloat_is_rejected_as_stale", () => {
    const entry: SiteAllowlistEntry = {
      file: "features/demo/new.css",
      snippet: ".mp-demo-name { text-overflow: ellipsis; }",
      reason: "stock-freeze 2026-12-16",
    };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/new.css: .mp-demo-name { text-overflow: ellipsis; }",
    ]);
  });

  it("r19_truncation_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR19Violations(), loadSiteAllowlistDir(R19_ALLOWLIST))).toEqual([]);
  });
});
