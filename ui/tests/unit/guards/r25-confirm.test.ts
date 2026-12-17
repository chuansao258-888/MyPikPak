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

// UIF R25 / UIF-06: raw <dialog> renders only in the shared Dialog shell and
// `mp-btn--danger-tint` is owned by ConfirmDialog/Button (shared component
// stylesheets). Frozen stock sites are in allowlists/r25-confirm/<folder>.json.

export const R25_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r25-confirm");
const NATIVE_DIALOG_FILE = "components/Dialog.tsx";
const DANGER_TINT_FILES = new Set(["components/ConfirmDialog.tsx", "components/Button.tsx"]);
const SHARED_STYLES_PREFIX = "components/styles/components/";

export function findR25Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (file.endsWith(".tsx")) {
      const source = stripTsComments(raw);
      for (const tag of parseAllOpeningTags(source)) {
        if (tag.name === "dialog" && file !== NATIVE_DIALOG_FILE) {
          violations.push({
            file,
            snippet: normalizeSnippet(source.slice(tag.start, tag.end + 1)),
            line: tag.line,
          });
        }
        const dangerTint = classNameTokens(tag.attrs).includes("mp-btn--danger-tint");
        if (dangerTint && !DANGER_TINT_FILES.has(file)) {
          violations.push({
            file,
            snippet: normalizeSnippet(source.slice(tag.start, tag.end + 1)),
            line: tag.line,
          });
        }
      }
    }
    if (file.endsWith(".css")) {
      for (const { file: cssFile, root } of parseCssTrees(new Map([[file, raw]]))) {
        root.walkRules((rule) => {
          if (cssFile.startsWith(SHARED_STYLES_PREFIX)) return;
          if (!rule.selectors.some((selector) => /\.mp-btn--danger-tint(?![\w-])/.test(selector))) return;
          violations.push({
            file: cssFile,
            snippet: normalizeSnippet(rule.selectors.join(", ")),
            line: rule.source?.start?.line,
          });
        });
      }
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR25Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".tsx", ".css"]);
  return findR25Violations(readSources(SRC_ROOT, files));
}

describe("uif_r25_confirm", () => {
  it("r25_seeded_violation_raw_dialog_and_feature_danger_tint_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        'const native = <dialog open><p>x</p></dialog>;',
        'const danger = <Button variant="secondary" className="mp-btn--danger-tint">删除</Button>;',
      ].join("\n")],
      ["features/demo/demo.css", ".mp-demo .mp-btn--danger-tint { color: var(--color-danger); }"],
      ["components/Dialog.tsx", 'const ok = <dialog open><p>x</p></dialog>;'],
      ["components/Button.tsx", '<Button className="mp-btn--danger-tint">删除</Button>'],
    ]);
    const violations = findR25Violations(sample);
    expect(violations).toEqual(expect.arrayContaining([
      expect.objectContaining({ file: "features/demo/Demo.tsx", snippet: "<dialog open>" }),
      expect.objectContaining({ file: "features/demo/Demo.tsx", snippet: '<Button variant="secondary" className="mp-btn--danger-tint">' }),
      expect.objectContaining({ file: "features/demo/demo.css", snippet: ".mp-demo .mp-btn--danger-tint" }),
    ]));
    expect(violations.some((v) => v.file === "components/Dialog.tsx")).toBe(false);
    expect(violations.some((v) => v.file === "components/Button.tsx")).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(3);
  });

  it("r25_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Demo.tsx", snippet: "<dialog open>", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/Demo.tsx: <dialog open>",
    ]);
  });

  it("r25_confirm_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR25Violations(), loadSiteAllowlistDir(R25_ALLOWLIST))).toEqual([]);
  });
});
