import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  findCallExpressions,
  lineNumberAt,
  lineSnippetAt,
  loadSiteAllowlistDir,
  normalizeSnippet,
  parseAllOpeningTags,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  splitTopLevelArgs,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R17 / DESIGN T0-T4: one feedback entry point (`useFeedback()`), a toast is
// only rendered by the app host, errors are never a 4 s transient toast, and no
// feature owns a local toast state store. Frozen stock sites are in
// allowlists/r17-feedback/<folder>.json and may only shrink.

export const R17_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r17-feedback");

const TOAST_HOST_FILES = new Set(["components/Toast.tsx"]);
const LOCAL_TOAST_STATE_HOSTS = new Set(["app/hooks/useAppFeedback.ts"]);

function isToastHost(file: string): boolean {
  return file.startsWith("app/") || TOAST_HOST_FILES.has(file);
}

export function findR17Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    const source = stripTsComments(raw);
    if (!isToastHost(file)) {
      for (const tag of parseAllOpeningTags(source)) {
        if (tag.name !== "Toast") continue;
        violations.push({ file, snippet: lineSnippetAt(source, tag.start), line: tag.line });
      }
    }
    for (const name of ["showToast", "publishFeedback"] as const) {
      for (const call of findCallExpressions(source, name)) {
        const iconArg = splitTopLevelArgs(call.args)[1] ?? "";
        if (!/["'`]alert["'`]/.test(iconArg)) continue;
        violations.push({ file, snippet: normalizeSnippet(call.text), line: call.line });
      }
    }
    if (!LOCAL_TOAST_STATE_HOSTS.has(file)) {
      const toastLines = new Set<number>();
      for (const match of source.matchAll(/\b(?:const|let)\s+\[\s*\w*[Tt]oast\w*\s*,\s*set\w*[Tt]oast\w*\s*\]\s*=\s*useState/g)) {
        toastLines.add(lineNumberAt(source, match.index ?? 0));
      }
      for (const match of source.matchAll(/useState<[^>\n]*\bmessage\s*:\s*string[^>\n]*\bicon\b/g)) {
        toastLines.add(lineNumberAt(source, match.index ?? 0));
      }
      for (const line of [...toastLines].sort((a, b) => a - b)) {
        const text = source.split("\n")[line - 1] ?? "";
        violations.push({ file, snippet: normalizeSnippet(text), line });
      }
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR17Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  return findR17Violations(readSources(SRC_ROOT, files));
}

// GATE-D5 (FB-21 option A, user 2026-12-19): NoticeCard (notice-card.css) owns the notice
// background, border, radius and shadow. Features, content.css and feedback.css may not override them.
const NOTICE_SELECTOR = /\.(?:mp-inline-notice|mp-notice-card|mp-toast)(?:--[\w-]+)?(?![\w-])/;
const NOTICE_SURFACE_PROP = /^(?:background|border|border-radius|border-color|border-width|border-style|box-shadow|backdrop-filter|-webkit-backdrop-filter)/;

function isNoticeOverrideScope(file: string): boolean {
  return file.startsWith("features/")
    || file === "components/styles/components/content.css"
    || file === "components/feedback/feedback.css";
}

export function findR17NoticeCssViolations(sources: SourceMap): SiteViolation[] {
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && isNoticeOverrideScope(file)) cssSources.set(file, raw);
  }
  const violations: SiteViolation[] = [];
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selectors = rule.selectors.filter((selector) => NOTICE_SELECTOR.test(selector));
      if (selectors.length === 0) return;
      const selector = selectors.join(", ");
      rule.walkDecls((decl) => {
        if (!NOTICE_SURFACE_PROP.test(decl.prop.toLowerCase())) return;
        violations.push({ file, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
      });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR17NoticeCssViolations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css"]);
  return findR17NoticeCssViolations(readSources(SRC_ROOT, files));
}

describe("uif_r17_feedback", () => {
  it("r17_seeded_violation_new_toast_alert_and_local_state_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        'const [toast, setToast] = useState<{ id: number; message: string; icon: string } | null>(null);',
        'function Demo() {',
        '  showToast("失败", "alert");',
        '  publishFeedback("失败", "alert");',
        '  return <Toast message="ok" onDone={() => setToast(null)} />;',
        '}',
      ].join("\n")],
      ["features/demo/Clean.tsx", 'function Clean() { showToast("完成"); return <div />; }'],
    ]);
    const violations = findR17Violations(sample);
    expect(evaluateSiteAllowlist(violations, [])).toEqual(
      expect.arrayContaining([
        expect.stringContaining("new site features/demo/Demo.tsx:"),
      ]),
    );
    expect(violations.some((v) => v.snippet.includes('showToast("失败", "alert")'))).toBe(true);
    expect(violations.some((v) => v.snippet.includes('publishFeedback("失败", "alert")'))).toBe(true);
    expect(violations.some((v) => v.snippet.includes("<Toast"))).toBe(true);
    expect(violations.some((v) => v.snippet.includes("const [toast, setToast]"))).toBe(true);
    expect(violations.some((v) => v.file === "features/demo/Clean.tsx")).toBe(false);
  });

  it("r17_allowlist_matches_exactly_and_rejects_stale_entries", () => {
    const violations: SiteViolation[] = [{ file: "features/demo/Demo.tsx", snippet: "showToast(\"失败\", \"alert\");" }];
    const entry = { file: "features/demo/Demo.tsx", snippet: "showToast(\"失败\", \"alert\");", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist(violations, [entry])).toEqual([]);
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      'stale allowlist entry features/demo/Demo.tsx: showToast("失败", "alert");',
    ]);
  });

  it("r17_feedback_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR17Violations(), loadSiteAllowlistDir(R17_ALLOWLIST))).toEqual([]);
    expect(evaluateSiteAllowlist(stockR17NoticeCssViolations(), loadSiteAllowlistDir(R17_ALLOWLIST))).toEqual([]);
  });

  it("r17_notice_card_surface_overrides_outside_noticecard_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", ".mp-inline-notice { background: var(--surface-notice-base-bg); border-color: red; border-radius: 4px; color: blue; }"],
      ["components/feedback/feedback.css", ".mp-inline-notice--success { background: linear-gradient(red, red), white; }"],
      ["components/styles/components/content.css", ".mp-notice-card { box-shadow: none; }"],
      ["components/styles/components/notice-card.css", ".mp-notice-card { border-radius: var(--radius-14); }"],
      ["features/demo/clean.css", ".mp-demo-row { color: inherit; }"],
    ]);
    const violations = findR17NoticeCssViolations(sample);
    expect(violations.map((v) => v.file)).toEqual([
      "components/feedback/feedback.css",
      "components/styles/components/content.css",
      "features/demo/demo.css",
      "features/demo/demo.css",
      "features/demo/demo.css",
    ]);
    expect(violations.some((v) => v.snippet.includes("color: blue"))).toBe(false);
    expect(violations.some((v) => v.file.endsWith("notice-card.css"))).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(5);
  });
});
