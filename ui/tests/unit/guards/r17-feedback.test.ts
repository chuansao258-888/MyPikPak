import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  cssDeclarationSite,
  evaluateSiteAllowlist,
  lineNumberAt,
  lineSnippetAt,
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
import {
  classNameTokensOfJsx,
  elementSnippet,
  expressionContainsStringLiteral,
  findJsxAttribute,
  jsxAttributeExpression,
  jsxAttributeLiteral,
  parseTsx,
} from "./tsx-guard-helpers";

// UIF R17 / DESIGN T0-T4: one feedback entry point (`useFeedback()`), a toast is
// only rendered by the app host, errors are never a 4 s transient toast, and no
// feature owns a local toast state store. Frozen stock sites are in
// allowlists/r17-feedback/<folder>.json and may only shrink.

export const R17_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r17-feedback");

const TOAST_HOST_FILES = new Set(["components/Toast.tsx"]);
const LOCAL_TOAST_STATE_HOSTS = new Set(["app/hooks/useAppFeedback.ts"]);
const TOAST_PUBLISHER_NAMES = new Set(["publishFeedback", "showToast"]);

function isToastHost(file: string): boolean {
  return file.startsWith("app/") || TOAST_HOST_FILES.has(file);
}

interface R17Binding {
  kind: "function" | "toast" | "init";
  init?: ts.Expression;
}

interface R17File {
  sourceFile: ts.SourceFile;
  bindings: Map<string, R17Binding[]>;
}

interface R17PassSite {
  file: string;
  expr: ts.Expression;
}

function unwrapExpression(expr: ts.Expression): ts.Expression {
  let current = expr;
  while (
    ts.isParenthesizedExpression(current)
    || ts.isAsExpression(current)
    || ts.isNonNullExpression(current)
    || ts.isTypeAssertionExpression(current)
  ) {
    current = current.expression;
  }
  return current;
}

function addBinding(map: Map<string, R17Binding[]>, name: string, binding: R17Binding) {
  const list = map.get(name) ?? [];
  list.push(binding);
  map.set(name, list);
}

function collectR17Bindings(sourceFile: ts.SourceFile): Map<string, R17Binding[]> {
  const bindings = new Map<string, R17Binding[]>();
  const visit = (node: ts.Node) => {
    if (ts.isFunctionDeclaration(node) && node.name) {
      addBinding(bindings, node.name.text, { kind: "function" });
    } else if (ts.isVariableDeclaration(node) && node.initializer) {
      if (ts.isIdentifier(node.name)) {
        addBinding(bindings, node.name.text, { kind: "init", init: node.initializer });
      } else if (ts.isObjectBindingPattern(node.name)) {
        for (const element of node.name.elements) {
          if (!ts.isIdentifier(element.name)) continue;
          if (element.propertyName && ts.isIdentifier(element.propertyName) && element.propertyName.text === "publishFeedback") {
            addBinding(bindings, element.name.text, { kind: "toast" });
          } else if (!element.propertyName && element.name.text === "publishFeedback") {
            addBinding(bindings, element.name.text, { kind: "toast" });
          } else if (element.propertyName && ts.isIdentifier(element.propertyName) && !TOAST_PUBLISHER_NAMES.has(element.propertyName.text)) {
            addBinding(bindings, element.name.text, { kind: "init", init: element.initializer ?? element.propertyName });
          }
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return bindings;
}

function propertyNameText(name: ts.PropertyName): string | null {
  if (ts.isIdentifier(name) || ts.isStringLiteral(name) || ts.isNumericLiteral(name)) return name.text;
  return null;
}

function collectR17PassSites(files: Map<string, R17File>): Map<string, R17PassSite[]> {
  const sites = new Map<string, R17PassSite[]>();
  const add = (name: string, file: string, expr: ts.Expression) => {
    const list = sites.get(name) ?? [];
    list.push({ file, expr });
    sites.set(name, list);
  };
  for (const [file, { sourceFile }] of files) {
    const visit = (node: ts.Node) => {
      if (ts.isPropertyAssignment(node)) {
        const name = propertyNameText(node.name);
        if (name) add(name, file, node.initializer);
      } else if (ts.isShorthandPropertyAssignment(node)) {
        add(node.name.text, file, node.name);
      } else if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name)) {
        const init = node.initializer;
        if (init && ts.isJsxExpression(init) && init.expression) add(node.name.text, file, init.expression);
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return sites;
}

function isToastPublisherExpression(
  expr: ts.Expression,
  file: string,
  files: Map<string, R17File>,
  passSites: Map<string, R17PassSite[]>,
  seen: Set<string>,
  depth = 0,
): boolean {
  if (depth > 12) return false;
  const node = unwrapExpression(expr);
  if (ts.isPropertyAccessExpression(node)) return TOAST_PUBLISHER_NAMES.has(node.name.text);
  if (ts.isCallExpression(node) || ts.isArrowFunction(node) || ts.isFunctionExpression(node)) return false;
  if (!ts.isIdentifier(node)) return false;
  const name = node.text;
  const local = files.get(file)?.bindings.get(name);
  if (local && local.length > 0) {
    return local.some((binding) => {
      if (binding.kind === "toast") return true;
      if (binding.kind === "function" || !binding.init) return false;
      return isToastPublisherExpression(binding.init, file, files, passSites, new Set(seen), depth + 1);
    });
  }
  if (TOAST_PUBLISHER_NAMES.has(name)) return true;
  const key = `prop:${name}`;
  if (seen.has(key)) return false;
  const nextSeen = new Set(seen);
  nextSeen.add(key);
  return (passSites.get(name) ?? []).some((site) =>
    isToastPublisherExpression(site.expr, site.file, files, passSites, nextSeen, depth + 1));
}

function isAlertIconArgument(args: readonly ts.Expression[]): boolean {
  const arg = args[1];
  if (!arg) return false;
  const node = unwrapExpression(arg);
  return (ts.isStringLiteral(node) || ts.isNoSubstitutionTemplateLiteral(node)) && node.text === "alert";
}

/** AST-based call scan: optional calls, aliases and props bound to a toast publisher. */
export function findR17CallViolations(sources: SourceMap): SiteViolation[] {
  const files = new Map<string, R17File>();
  for (const [file, raw] of sources) {
    if (!file.endsWith(".ts") && !file.endsWith(".tsx")) continue;
    const sourceFile = ts.createSourceFile(
      file,
      raw,
      ts.ScriptTarget.Latest,
      true,
      file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
    );
    files.set(file, { sourceFile, bindings: collectR17Bindings(sourceFile) });
  }
  const passSites = collectR17PassSites(files);
  const violations: SiteViolation[] = [];
  for (const [file, { sourceFile }] of files) {
    if (LOCAL_TOAST_STATE_HOSTS.has(file)) continue;
    const visit = (node: ts.Node) => {
      if (
        ts.isCallExpression(node)
        && isAlertIconArgument(node.arguments)
        && isToastPublisherExpression(node.expression, file, files, passSites, new Set())
      ) {
        violations.push({
          file,
          snippet: normalizeSnippet(node.getText(sourceFile)),
          line: sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1,
        });
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return violations;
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
  violations.push(...findR17CallViolations(sources));
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR17Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  return findR17Violations(readSources(SRC_ROOT, files));
}

// LC-121 (user 2026-12-29 「ui不对」, 「难道不是个蓝色的字体吗」): on clear glass the accent colour becomes the ink of the
// notice (UI-74), so an action that is only coloured text looks like more of the message. The short notice keeps its
// blue by a rule in toast.css (e2e lc121 looks at the colour); an action elsewhere has a ground of its own.
const KEEPS_ACCENT = "components/Toast.tsx";
const NOTICE_TAGS = new Set(["NoticeCard", "InlineNotice"]);
const GROUNDLESS_VARIANTS = new Set(["ghost", "bare"]);

export function findNoticeActionsWithoutGround(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, source] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const tree = parseTsx(file, source);
    const report = (node: ts.Node) => {
      const start = node.getStart(tree);
      violations.push({ file, snippet: lineSnippetAt(source, start), line: lineNumberAt(source, start) });
    };
    const scanAction = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tag = node.tagName.getText(tree);
        if (tag === "button" || tag === "a") report(node);
        if (tag === "Button" && file !== KEEPS_ACCENT && GROUNDLESS_VARIANTS.has(jsxAttributeLiteral(node, "variant") ?? "")) report(node);
      }
      ts.forEachChild(node, scanAction);
    };
    const visit = (node: ts.Node): void => {
      if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && NOTICE_TAGS.has(node.tagName.getText(tree))) {
        const action = findJsxAttribute(node, "action");
        if (action) scanAction(action);
      }
      ts.forEachChild(node, visit);
    };
    visit(tree);
  }
  return violations;
}

describe("LC-121 the action of a notice", () => {
  it("lc121_a_notice_action_has_a_ground_of_its_own", () => {
    expect(findNoticeActionsWithoutGround(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"])))).toEqual([]);
  });

  it("lc121_the_short_notice_keeps_its_blue", () => {
    const [ink, toast] = ["wallpaper-ink", "toast"].map((name) => [...readSources(SRC_ROOT, [`components/styles/components/${name}.css`]).values()][0]!);
    expect(toast).toMatch(/\.mp-toast \.mp-btn--ghost \{ --surface-accent: var\(--glass-accent, /);
    const shell = [...readSources(SRC_ROOT, ["components/styles/components/shell.css"]).values()][0]!;
    expect(shell.replaceAll("\r\n", "\n")).toMatch(/\.mp-btn--ghost \{\n  background: transparent;\n  color: var\(--surface-accent, /);
    expect(ink).toContain("--surface-accent: var(--glass-accent, var(--plain-accent-text));");
    expect(ink!.match(/--glass-accent: var\(--plain-accent-text\);/g)).toHaveLength(2);
    expect(ink!.match(/--glass-accent: var\(--wall-ink-light-accent\);/g)).toHaveLength(2);
  });

  // LC-122 (user 2026-12-29 「这种边上的线条太难看了」): the edge of the frame follows its glass and its ink.
  it("lc122_the_frame_edge_is_never_a_fixed_white", () => {
    const sheet = (name: string) => [...readSources(SRC_ROOT, [`components/styles/components/${name}.css`]).values()][0]!;
    for (const name of ["sidebar", "toolbar"]) {
      const edges = sheet(name).match(/inset 0 0 0 var\(--surface-border-width\) [^;]+;/g) ?? [];
      expect(edges.length, name).toBeGreaterThan(0);
      for (const edge of edges) expect(edge, name).toContain("var(--frame-edge, var(--surface-border-color))");
    }
    expect(sheet("wallpaper-ink")).toMatch(/--frame-edge: rgb\(255 255 255 \/ calc\([^;]*--glass-alpha-scale/);
    expect(sheet("wallpaper-ink")).toMatch(/--frame-edge: rgb\(255 255 255 \/ 10%\);/);
  });

  // LC-133 (user 2026-12-30 「看着很糙」): every other white edge fades with its glass as well.
  it("lc133_no_white_edge_is_fixed", () => {
    const fixedWhite = /(?:^|[;{\s])(?:border(?:-[a-z]+)*|box-shadow|outline):[^;{}]*(?:rgba?\(255[, ]+255[, ]+255(?![^;{}]*--edge-presence)|#fff(?:fff)?\b|--color-white-\d+)[^;{}]*/g;
    const found = [...readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]).filter((file) => !file.endsWith("styles/tokens.css")))]
      .flatMap(([file, css]) => (css.match(fixedWhite) ?? []).map((line) => `${file}: ${line.trim()}`));
    expect(found).toEqual([]);
    expect("a { border: 1px solid var(--color-white-85); }".match(fixedWhite)).toHaveLength(1);
    expect("a { box-shadow:\n inset 0 1px 0 rgba(255, 255, 255, 0.9); }".match(fixedWhite)).toHaveLength(1);
    const tokens = [...readSources(SRC_ROOT, ["components/styles/tokens.css"]).values()][0]!;
    for (const name of ["surface-elevated-edge", "surface-elevated-shadow", "shadow-btn-glass"]) {
      const values = tokens.match(new RegExp(`--${name}: [^;]+;`, "g")) ?? [];
      expect(values.length, name).toBeGreaterThan(0);
      for (const value of values) expect(value, name).toContain("var(--edge-presence)");
    }
    expect(tokens).toMatch(/--surface-border-color: rgb\(255 255 255 \/ calc\(0\.72 \* var\(--edge-presence\)\)\);/);
    expect(tokens).toMatch(/--surface-highlight-shadow: inset 0 1px 0 rgb\(255 255 255 \/ calc\(0\.9 \* var\(--edge-presence\)\)\);/);
  });

  it("lc121_text_only_actions_are_found", () => {
    const count = (action: string, tag = "InlineNotice") =>
      findNoticeActionsWithoutGround(new Map([["features/x.tsx", `const x = <${tag} message="m" action={ok ? ${action} : null} />;`]])).length;
    expect(count('<button className="mp-toast-action">查看</button>', "NoticeCard")).toBe(1);
    expect(count('<Button variant="ghost" size="sm">查看</Button>')).toBe(1);
    expect(count('<span><Button variant="secondary">查看</Button><Button variant="bare">x</Button></span>')).toBe(1);
    expect(count('<Button variant="secondary" size="sm">查看</Button>')).toBe(0);
    expect(count('<Button variant="ghost">查看</Button>', "PageHeader")).toBe(0);
  });
});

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

// W4-A-11 / W4-AA-1,2,4 (2026-12-19): hand-rolled notice/banner/error/blocked
// surfaces and role="alert" boxes outside the NoticeCard entry points. Stock sites
// stay in the same shrink-only r17-feedback allowlist.
const CUSTOM_NOTICE_CLASS = /(?:^|-)(?:notice|banner|error|blocked)(?:--[\w-]+)?$/;
const NOTICE_FEEDBACK_SHEETS = new Set([
  "components/styles/components/notice-card.css",
  "components/styles/components/toast.css",
]);
const NOTICE_ENTRY_FILES = new Set([
  "components/InlineNotice.tsx",
  "components/NoticeCard.tsx",
  "components/Toast.tsx",
  "components/Dialog.tsx",
]);
const NOTICE_ENTRY_TAGS = new Set(["InlineNotice", "NoticeCard", "Toast", "Dialog"]);

function isFeedbackSheet(file: string): boolean {
  return NOTICE_FEEDBACK_SHEETS.has(file) || file.startsWith("components/feedback/");
}

function isNoticeEntryFile(file: string): boolean {
  return NOTICE_ENTRY_FILES.has(file) || file.startsWith("components/feedback/");
}

export function findR17CustomNoticeCssViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".css") || isFeedbackSheet(file)) continue;
    for (const { file: cssFile, root } of parseCssTrees(new Map([[file, raw]]))) {
      root.walkRules((rule) => {
        const matched = rule.selectors.filter((selector) =>
          [...selector.matchAll(/\.([A-Za-z_][\w-]*)/g)]
            .some((match) => CUSTOM_NOTICE_CLASS.test(match[1] as string)));
        if (matched.length === 0) return;
        const selector = matched.join(", ");
        rule.walkDecls((decl) => {
          if (!NOTICE_SURFACE_PROP.test(decl.prop.toLowerCase())) return;
          violations.push({ file: cssFile, snippet: cssDeclarationSite(selector, decl), line: decl.source?.start?.line });
        });
      });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function findR17RoleAlertViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx") || isNoticeEntryFile(file)) continue;
    const sourceFile = parseTsx(file, raw);
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tagName = node.tagName.getText(sourceFile);
        if (!NOTICE_ENTRY_TAGS.has(tagName)) {
          const roleAttr = findJsxAttribute(node, "role");
          const expression = roleAttr ? jsxAttributeExpression(roleAttr) : undefined;
          if (expression && expressionContainsStringLiteral(expression, "alert")) {
            violations.push({
              file,
              snippet: elementSnippet(tagName, classNameTokensOfJsx(node), 'role="alert"'),
              line: sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1,
            });
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR17CustomNoticeCssViolations(): SiteViolation[] {
  return findR17CustomNoticeCssViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
}

export function stockR17RoleAlertViolations(): SiteViolation[] {
  return findR17RoleAlertViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"])));
}

describe("uif_r17_feedback", () => {
  it("r17_seeded_violation_new_toast_alert_and_local_state_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Demo.tsx", [
        'const [toast, setToast] = useState<{ id: number; message: string; icon: string } | null>(null);',
        'function Demo({ feedback }: { feedback: { publishFeedback: (m: string, i?: "check" | "alert") => void } }) {',
        '  const notify = feedback.publishFeedback;',
        '  showToast("失败", "alert");',
        '  publishFeedback("失败", "alert");',
        '  publishFeedback?.("x", "alert");',
        '  notify?.("x", "alert");',
        '  onEnqueuedNotice?.("x", "alert");',
        '  return <Toast message="ok" onDone={() => setToast(null)} />;',
        '}',
      ].join("\n")],
      ["app/App.tsx", [
        'const wiring = { onEnqueuedNotice: feedback.publishFeedback };',
        'wiring.onEnqueuedNotice;',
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
    expect(violations.some((v) => v.snippet.includes('publishFeedback?.("x", "alert")'))).toBe(true);
    expect(violations.some((v) => v.snippet.includes('notify?.("x", "alert")'))).toBe(true);
    expect(violations.some((v) => v.snippet.includes('onEnqueuedNotice?.("x", "alert")'))).toBe(true);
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

  it("r17_feedback_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const allowlist = loadSiteAllowlistDir(R17_ALLOWLIST);
    const violations = [
      ...stockR17Violations(),
      ...stockR17NoticeCssViolations(),
      ...stockR17CustomNoticeCssViolations(),
      ...stockR17RoleAlertViolations(),
    ];
    expect(violations).toEqual([]);
    expect(evaluateSiteAllowlist(violations, allowlist)).toEqual([]);
  });

  it("r17_custom_notice_surfaces_and_role_alert_outside_entry_points_fail_and_pass_when_removed", () => {
    const sources: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".mp-library-error { background: var(--color-danger-tint); color: blue; }",
        ".mp-demo-banner { border-radius: 4px; }",
        ".mp-duplicate-notice-actions { margin: 0; }",
        ".mp-history-dialog-notice { margin-top: 10px; }",
      ].join("\n")],
      ["components/styles/components/notice-card.css", ".mp-notice-card { background: var(--surface-elevated-bg); }"],
      ["components/feedback/feedback.css", ".mp-inline-notice--error { background: var(--color-danger-tint); }"],
      ["features/demo/Demo.tsx", [
        "export function Demo({ err }: { err: boolean }) {",
        '  return <div>',
        '    <p className="mp-library-error" role="alert">x</p>',
        '    <div role={err ? "alert" : "status"} />',
        '    <NoticeCard role="alert" message="x" />',
        '    <span role="status">ok</span>',
        "  </div>;",
        "}",
      ].join("\n")],
      ["components/NoticeCard.tsx", 'export function NoticeCard() { return <div role="alert" />; }'],
      ["components/feedback/FeedbackRegion.tsx", 'export function Region() { return <div role="alert" />; }'],
    ]);
    const cssViolations = findR17CustomNoticeCssViolations(sources);
    expect(cssViolations.map((violation) => violation.snippet)).toEqual([
      ".mp-demo-banner { border-radius: 4px; }",
      ".mp-library-error { background: var(--color-danger-tint); }",
    ]);
    const roleViolations = findR17RoleAlertViolations(sources);
    expect(roleViolations.map((violation) => `${violation.file}:${violation.snippet}`)).toEqual([
      'features/demo/Demo.tsx:<div> role="alert"',
      'features/demo/Demo.tsx:<p.mp-library-error> role="alert"',
    ]);
    expect(evaluateSiteAllowlist(cssViolations, [])).toHaveLength(2);
    expect(evaluateSiteAllowlist(roleViolations, [])).toHaveLength(2);

    const clean: SourceMap = new Map([
      ["features/demo/demo.css", ".mp-demo-row { color: inherit; }"],
      ["features/demo/Demo.tsx", 'export function Demo() { return <NoticeCard role="alert" message="x" />; }'],
    ]);
    expect(findR17CustomNoticeCssViolations(clean)).toEqual([]);
    expect(findR17RoleAlertViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist([], [])).toEqual([]);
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
