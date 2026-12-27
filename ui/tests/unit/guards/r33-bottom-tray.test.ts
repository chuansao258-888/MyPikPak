import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  loadJsonArrayDir,
  normalizeSnippet,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SourceMap,
} from "./guard-helpers";
import { classNameTokensOfJsx, findJsxAttribute, jsxAttributeExpression, jsxAttributeLiteral, parseTsx } from "./tsx-guard-helpers";

// UIF-R33 (user report 2026-12-19 「托盘怎么是这样的」): one shared bottom tray entry point
// (`ActionTray`, reusing the selection tray geometry/surface/motion). Feature CSS may not
// pair `position: fixed` with a bottom anchor (`bottom` / `inset` / `inset-block` /
// `inset-block-end`). Stock sites live in allowlists/r33-bottom-tray/<folder>.json as
// { file, selector, reason } and may only shrink; selectors are recorded without line numbers.

export const R33_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r33-bottom-tray");

export interface FeatureCssAllowEntry {
  file: string;
  selector: string;
  reason: string;
}

export interface FeatureCssViolation {
  file: string;
  selector: string;
  property: string;
  value: string;
  line?: number;
}

function splitCssValues(value: string): string[] {
  const parts: string[] = [];
  let current = "";
  let depth = 0;
  for (const ch of value.trim()) {
    if (ch === "(") depth += 1;
    else if (ch === ")") depth = Math.max(0, depth - 1);
    if (/\s/.test(ch) && depth === 0) {
      if (current) { parts.push(current); current = ""; }
    } else {
      current += ch;
    }
  }
  if (current) parts.push(current);
  return parts;
}

function bottomComponent(property: string, value: string): string | null {
  const parts = splitCssValues(value);
  if (parts.length === 0) return null;
  if (property === "bottom" || property === "inset-block-end") return parts[0] ?? null;
  if (property === "inset-block") return parts.length >= 2 ? parts[1]! : parts[0]!;
  if (property === "inset") {
    if (parts.length === 1) return parts[0]!;
    if (parts.length === 2) return parts[0]!;
    return parts[2] ?? null;
  }
  return null;
}

const BOTTOM_PROPERTIES = new Set(["bottom", "inset", "inset-block", "inset-block-end"]);

export function findR33Violations(sources: SourceMap): FeatureCssViolation[] {
  const cssSources: SourceMap = new Map();
  for (const [file, raw] of sources) {
    if (file.endsWith(".css") && file.startsWith("features/")) cssSources.set(file, raw);
  }
  const violations: FeatureCssViolation[] = [];
  for (const { file, root } of parseCssTrees(cssSources)) {
    root.walkRules((rule) => {
      const selector = normalizeSnippet(rule.selectors.join(", "));
      let fixed = false;
      const anchors: { property: string; value: string; line?: number }[] = [];
      rule.walkDecls((decl) => {
        const property = decl.prop.toLowerCase();
        const value = decl.value.trim();
        if (property === "position" && value.toLowerCase() === "fixed") {
          fixed = true;
          return;
        }
        if (!BOTTOM_PROPERTIES.has(property)) return;
        const bottom = bottomComponent(property, value);
        if (!bottom || bottom.toLowerCase() === "auto") return;
        anchors.push({ property, value, line: decl.source?.start?.line });
      });
      const anchor = anchors[0];
      if (!fixed || !anchor) return;
      violations.push({ file, selector, property: anchor.property, value: anchor.value, line: anchor.line });
    });
  }
  return violations.sort((a, b) => `${a.file}|${a.selector}`.localeCompare(`${b.file}|${b.selector}`));
}

export function stockR33Violations(): FeatureCssViolation[] {
  return findR33Violations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
}

export function evaluateFeatureCssSites(
  violations: readonly FeatureCssViolation[],
  allowlist: readonly FeatureCssAllowEntry[],
): string[] {
  const actual = new Set(violations.map((violation) => `${violation.file}|${violation.selector}`));
  const allowed = new Set(allowlist.map((entry) => `${entry.file}|${entry.selector}`));
  const errors: string[] = [];
  for (const entry of allowlist) {
    if (!entry.reason || !entry.reason.trim()) errors.push(`allowlist entry ${entry.file}: ${entry.selector} lacks reason`);
  }
  for (const key of actual) {
    if (!allowed.has(key)) {
      const [file, selector] = key.split("|") as [string, string];
      errors.push(`new site ${file}: ${selector}`);
    }
  }
  for (const entry of allowlist) {
    const key = `${entry.file}|${entry.selector}`;
    if (!actual.has(key)) {
      errors.push(`stale allowlist entry ${entry.file}: ${entry.selector}`);
    }
  }
  return errors.sort();
}

describe("r33_bottom_tray_guard", () => {
  it("r33_seeded_feature_fixed_bottom_fails_and_clean_rules_pass", () => {
    const sample: SourceMap = new Map([
      ["features/demo/demo.css", [
        ".mp-tray { position: fixed; left: 50%; bottom: 24px; }",
        ".mp-layer { position: fixed; inset: 0; }",
        ".mp-float { position: absolute; bottom: 0; }",
        ".mp-menu { position: fixed; top: 56px; right: 16px; }",
        ".mp-reset { position: fixed; inset: 0 0 auto; }",
      ].join("\n")],
      ["components/styles/components/selection-bar.css", ".mp-selection-bar { position: fixed; bottom: 40px; }"],
    ]);
    const violations = findR33Violations(sample);
    expect(violations.map((violation) => violation.selector)).toEqual([".mp-layer", ".mp-tray"]);
    expect(evaluateFeatureCssSites(violations, [])).toEqual([
      "new site features/demo/demo.css: .mp-layer",
      "new site features/demo/demo.css: .mp-tray",
    ]);
  });

  it("r33_allowlist_matches_file_selector_and_rejects_stale_entries", () => {
    const violation: FeatureCssViolation = {
      file: "features/demo/demo.css", selector: ".mp-tray", property: "bottom", value: "24px",
    };
    const entry: FeatureCssAllowEntry = { file: "features/demo/demo.css", selector: ".mp-tray", reason: "stock-freeze 2026-12-19" };
    expect(evaluateFeatureCssSites([violation], [entry])).toEqual([]);
    expect(evaluateFeatureCssSites([], [entry])).toEqual([
      "stale allowlist entry features/demo/demo.css: .mp-tray",
    ]);
  });

  it("r33_bottom_tray_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    const allowlist = loadJsonArrayDir<FeatureCssAllowEntry>(R33_ALLOWLIST);
    expect(evaluateFeatureCssSites(stockR33Violations(), allowlist)).toEqual([]);
  });

  it("ui11_selection_action_bar_portals_to_shell_root", () => {
    const source = fs.readFileSync(path.join(SRC_ROOT, "components/SelectionActionBar.tsx"), "utf8");
    expect(source).toContain("createPortal");
    expect(source).toContain(".mp-shell");
  });
});

// LC-81 (user 2026-12-27 「1.纯图标 2.光标移上去马上有文字说明，把这个作为硬门槛」): one tray, icons only, each name
// at once and once. No allowlist: a tray that needs words needs another ruling.

const TRAY_FILE = "components/SelectionActionBar.tsx";
const TRAY_ACTION_FILE = "components/TrayAction.tsx";
const CAPTION_CLASS = "mp-tray-caption";
const TRAY_NAMES = new Set(["SelectionActionBar", "ActionTray"]);
/** What a caller may give a tray; a prop that asks for names is none of them. */
const TRAY_PROPS = new Set(["menuLabel", "open", "groups", "actions", "summary", "progress", "className", "key"]);
/** What summary and progress may be made of. A button of any kind is an action, and belongs in `actions`. */
const TRAY_TEXT_TAGS = new Set(["span", "div", "p", "strong", "Truncate", "ProgressBar", "Spinner", "Icon"]);
const DEFERRED = /^(?:setTimeout|setInterval|requestAnimationFrame|requestIdleCallback|animate|startTransition|useDeferredValue)$/;

function walk(node: ts.Node, visit: (node: ts.Node) => void): void {
  visit(node);
  ts.forEachChild(node, (child) => walk(child, visit));
}

const isOpening = (node: ts.Node): node is ts.JsxOpeningLikeElement => ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node);
const tagOf = (node: ts.JsxOpeningLikeElement) => node.tagName.getText();

/** Local name -> imported name, so an alias hides nothing. */
function importedNames(file: ts.SourceFile): Map<string, string> {
  const names = new Map<string, string>();
  walk(file, (node) => { if (ts.isImportSpecifier(node)) names.set(node.name.text, (node.propertyName ?? node.name).text); });
  return names;
}

/** The nearest element around `node`, also when `node` is an opening tag of its own element. */
function elementAround(node: ts.Node): ts.JsxElement | undefined {
  let parent = node.parent;
  while (parent && !ts.isJsxElement(parent)) parent = parent.parent;
  return parent;
}

/** Words that can be seen in a tray, and every way to ask for them. */
export function findTrayWords(sources: SourceMap): string[] {
  const found: string[] = [];
  for (const [file, code] of sources) {
    if (!/\.tsx?$/.test(file)) continue;
    if (/\bshowLabels\b/.test(code)) found.push(`${file}: showLabels`);
    if (!file.endsWith(".tsx")) continue;
    const source = parseTsx(file, code);
    const imported = importedNames(source);
    const original = (tag: string) => imported.get(tag) ?? tag;
    const inTray = file === TRAY_FILE || file === TRAY_ACTION_FILE;
    walk(source, (node) => {
      if (isOpening(node)) {
        const tag = original(tagOf(node));
        if (TRAY_NAMES.has(tag)) {
          for (const attribute of node.attributes.properties) {
            const name = attribute.name?.getText() ?? "{...}";
            if (!TRAY_PROPS.has(name)) found.push(`${file}: <${tag} ${name}>`);
          }
        }
        if (inTray && tag !== "IconButton" && /button$/i.test(tag)) found.push(`${file}: <${tag}>`);
        if (inTray && tag === "IconButton" && findJsxAttribute(node, "children")) found.push(`${file}: <IconButton children>`);
        return;
      }
      if (!inTray || !(ts.isJsxText(node) ? node.text.trim() : ts.isJsxExpression(node) && !ts.isJsxAttribute(node.parent))) return;
      // A name may be read in the menu and in the caption, nowhere else.
      const owner = elementAround(node)?.openingElement;
      if (owner && (original(tagOf(owner)) === "MenuItem" || classNameTokensOfJsx(owner).includes(CAPTION_CLASS))) return;
      let words = ts.isJsxText(node);
      const read = (part: ts.Node): void => {
        // An element inside the expression answers for its own children.
        if (isOpening(part) || ts.isJsxElement(part) || ts.isJsxFragment(part)) return;
        // A condition is asked, not shown.
        if (ts.isConditionalExpression(part)) return [part.whenTrue, part.whenFalse].forEach(read);
        if (ts.isBinaryExpression(part) && part.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken) return read(part.right);
        if (ts.isStringLiteralLike(part) || (ts.isIdentifier(part) && part.text === "label")) words = true;
        ts.forEachChild(part, read);
      };
      if (ts.isJsxExpression(node) && node.expression) read(node.expression);
      if (words) found.push(`${file}: words in a tray: ${normalizeSnippet(node.getText())}`);
    });
  }
  return found;
}

/** The classes of the tray, given to an element (also through a variable) outside its own file. A selector has a dot. */
export function findSecondTrays(sources: SourceMap): string[] {
  const found: string[] = [];
  for (const [file, code] of sources) {
    if (file === TRAY_FILE || !/\.tsx?$/.test(file)) continue;
    walk(parseTsx(file, code), (node) => {
      const text = ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddle(node) || ts.isTemplateTail(node) ? node.text : "";
      const match = /(?:^|\s)(mp-selection-bar|mp-action-tray)(?=\s|$)/.exec(text);
      if (match) found.push(`${file}: ${match[1]}`);
    });
  }
  return found;
}

/** Elements in `summary` or `progress` of a tray that are no plain text, bar or icon; a local constant or component counts as written there. */
export function findTrayButtonsOutsideActions(sources: SourceMap): string[] {
  const found: string[] = [];
  for (const [file, code] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const source = parseTsx(file, code);
    const imported = importedNames(source);
    const locals = new Map<string, ts.Node>();
    walk(source, (node) => {
      if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) locals.set(node.name.text, node.initializer);
      if (ts.isFunctionDeclaration(node) && node.name && node.body) locals.set(node.name.text, node.body);
    });
    const scan = (part: ts.Node, where: string, seen: ReadonlySet<ts.Node>): void => walk(part, (node) => {
      const follow = (name: string): boolean => {
        const target = locals.get(name);
        if (!target) return false;
        if (!seen.has(target)) scan(target, where, new Set([...seen, target]));
        return true;
      };
      if (isOpening(node)) {
        const tag = tagOf(node);
        const active = findJsxAttribute(node, "onClick") || jsxAttributeLiteral(node, "role") === "button";
        if (active || (!TRAY_TEXT_TAGS.has(imported.get(tag) ?? tag) && !follow(tag))) found.push(`${file}: <${tag}> in ${where}`);
      } else if (ts.isIdentifier(node) && !isOpening(node.parent) && !ts.isJsxClosingElement(node.parent) && !ts.isJsxAttribute(node.parent)
        && !(ts.isPropertyAccessExpression(node.parent) && node.parent.name === node)) {
        follow(node.text);
      }
    });
    walk(source, (node) => {
      if (!isOpening(node) || !TRAY_NAMES.has(imported.get(tagOf(node)) ?? tagOf(node))) return;
      for (const name of ["summary", "progress"]) {
        const value = findJsxAttribute(node, name)?.initializer;
        if (value) scan(value, name, new Set());
      }
    });
  }
  return found;
}

/** What makes a name late (time in CSS or in code) or lets it stand there twice (a native title). */
export function findLateNames(sources: SourceMap): string[] {
  const found: string[] = [];
  const css: SourceMap = new Map([...sources].filter(([file]) => file.endsWith(".css")));
  for (const { file, root } of parseCssTrees(css)) {
    root.walkDecls(/^(?:-webkit-)?(?:transition|animation)/i, (decl) => {
      const rule = decl.parent;
      if (rule?.type !== "rule" || decl.value.trim().toLowerCase() === "none") return;
      const { selector } = rule as unknown as { selector: string };
      if (selector.includes(`.${CAPTION_CLASS}`)) found.push(`${file}: ${normalizeSnippet(selector)} { ${decl.prop} }`);
    });
  }
  for (const file of [TRAY_FILE, TRAY_ACTION_FILE]) {
    walk(parseTsx(file, sources.get(file) ?? ""), (node) => {
      if (ts.isIdentifier(node) && DEFERRED.test(node.text)) found.push(`${file}: ${node.text}`);
      if (!isOpening(node)) return;
      if (findJsxAttribute(node, "title")) found.push(`${file}: <${tagOf(node)} title>`);
      if (tagOf(node) !== "IconButton") return;
      if (node.attributes.properties.some(ts.isJsxSpreadAttribute)) found.push(`${file}: <IconButton {...}>`);
      const native = findJsxAttribute(node, "nativeTitle");
      const value = native && jsxAttributeExpression(native);
      if (value?.kind !== ts.SyntaxKind.FalseKeyword) found.push(`${file}: <IconButton> with its native title`);
    });
  }
  return found;
}

describe("lc81_tray_guard", () => {
  const TSX_CLEAN = `<span className="mp-tray-action"><IconButton label={action.label} nativeTitle={false}>{action.icon}</IconButton></span>`;
  const inTray = (jsx: string): SourceMap => new Map([[TRAY_ACTION_FILE, `const view = ${jsx};`]]);
  const page = (jsx: string, before = ""): SourceMap => new Map([["features/demo/Demo.tsx", `${before}\nconst view = ${jsx};`]]);
  const stock = () => readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css", ".ts", ".tsx"]));

  it("lc81_a_tray_renders_icons_only", () => {
    expect(findTrayWords(inTray(TSX_CLEAN))).toEqual([]);
    expect(findTrayWords(inTray("<MenuItem>{action.icon}{action.label}</MenuItem>"))).toEqual([]);
    expect(findTrayWords(inTray('<span className="mp-tray-caption">{label}</span>'))).toEqual([]);
    expect(findTrayWords(page("<ActionTray menuLabel={label} open summary={text} actions={actions} />"))).toEqual([]);

    expect(findTrayWords(inTray("<Button>{action.icon}</Button>"))).toEqual([`${TRAY_ACTION_FILE}: <Button>`]);
    expect(findTrayWords(inTray("<ActionButton />"))).toEqual([`${TRAY_ACTION_FILE}: <ActionButton>`]);
    expect(findTrayWords(new Map([[TRAY_ACTION_FILE, 'import { Button as Plain } from "./Button"; const view = <Plain />;']])))
      .toEqual([`${TRAY_ACTION_FILE}: <Button>`]);
    expect(findTrayWords(inTray("<IconButton label={label}>{action.icon}{action.label}</IconButton>")))
      .toEqual([`${TRAY_ACTION_FILE}: words in a tray: {action.label}`]);
    expect(findTrayWords(inTray("<IconButton label={label}>{wide ? action.label : action.icon}</IconButton>"))).toHaveLength(1);
    expect(findTrayWords(inTray("<IconButton label={label}><span>{label}</span></IconButton>"))).toHaveLength(1);
    expect(findTrayWords(inTray("<IconButton label={label}>删除</IconButton>"))).toHaveLength(1);
    expect(findTrayWords(inTray("<IconButton label={label} children={label} />"))).toEqual([`${TRAY_ACTION_FILE}: <IconButton children>`]);
    expect(findTrayWords(new Map([["features/demo/types.ts", "interface Props { showLabels?: boolean }"]]))).toEqual(["features/demo/types.ts: showLabels"]);
    expect(findTrayWords(page("<Tray open names />", 'import { ActionTray as Tray } from "../../components";'))).toEqual(["features/demo/Demo.tsx: <ActionTray names>"]);
    expect(findTrayWords(page("<SelectionActionBar {...props} />"))).toEqual(["features/demo/Demo.tsx: <SelectionActionBar {...}>"]);

    expect(findTrayWords(stock())).toEqual([]);
  });

  it("lc81_there_is_one_tray", () => {
    expect(findSecondTrays(page('<div className="mp-demo-bar" data-near=".mp-selection-bar" />'))).toEqual([]);
    expect(findSecondTrays(new Map([[TRAY_FILE, 'const view = <div className="mp-selection-bar mp-glass" />;']]))).toEqual([]);

    expect(findSecondTrays(page('<div className="mp-selection-bar mp-glass" />'))).toEqual(["features/demo/Demo.tsx: mp-selection-bar"]);
    expect(findSecondTrays(page("<div className={`mp-action-tray ${more}`} />"))).toEqual(["features/demo/Demo.tsx: mp-action-tray"]);
    expect(findSecondTrays(page("<div className={own} />", 'const own = on && "mp-glass mp-selection-bar";'))).toHaveLength(1);

    expect(findSecondTrays(stock())).toEqual([]);
  });

  it("lc81_summary_and_progress_hold_no_button", () => {
    const tray = (summary: string, before = "") => findTrayButtonsOutsideActions(page(`<ActionTray open summary={${summary}} actions={[]} />`, before));
    expect(tray('open ? <span role="status"><Truncate as="span" text={name} /></span> : undefined')).toEqual([]);
    expect(tray("t.cleanupBar(count)")).toEqual([]);
    expect(tray("<Count />", "function Count() { return <strong>{count}</strong>; }")).toEqual([]);
    expect(findTrayButtonsOutsideActions(page("<ActionTray open progress={<ProgressBar value={1} />} actions={[]} />"))).toEqual([]);

    expect(tray("<span><Button>停止</Button></span>")).toEqual(["features/demo/Demo.tsx: <Button> in summary"]);
    expect(tray("<button />")).toHaveLength(1);
    expect(tray('<span role="button" />')).toHaveLength(1);
    expect(tray("<span onClick={stop} />")).toHaveLength(1);
    expect(tray("text", "const text = <IconButton label={label} />;")).toEqual(["features/demo/Demo.tsx: <IconButton> in summary"]);
    expect(tray("<Count />", "function Count() { return <ActionButton />; }")).toEqual(["features/demo/Demo.tsx: <ActionButton> in summary"]);
    expect(findTrayButtonsOutsideActions(page("<ActionTray open progress={busy && <IconButton />} actions={[]} />"))).toEqual(["features/demo/Demo.tsx: <IconButton> in progress"]);

    expect(findTrayButtonsOutsideActions(stock())).toEqual([]);
  });

  it("lc81_the_name_comes_at_once", () => {
    const sheet = (rule: string): SourceMap => new Map([["features/demo/demo.css", rule], [TRAY_ACTION_FILE, `const view = ${TSX_CLEAN};`]]);
    expect(findLateNames(sheet(".mp-tray-caption { color: inherit; transition: none; } .mp-other { transition: opacity 1s; }"))).toEqual([]);

    expect(findLateNames(sheet(".mp-tray-caption { transition: opacity 80ms; }"))).toEqual(["features/demo/demo.css: .mp-tray-caption { transition }"]);
    expect(findLateNames(sheet(".mp-shell > .mp-tray-caption, .mp-x { animation-delay: 1s; }"))).toHaveLength(1);
    expect(findLateNames(sheet("@media (width > 1px) { .mp-tray-caption { animation: mp-in 1s; } }"))).toHaveLength(1);
    for (const late of ["setTimeout(show, 1)", "window.setInterval(show, 1)", "requestAnimationFrame(show)", "node.animate([], 80)"]) {
      expect(findLateNames(new Map([[TRAY_FILE, `${late};`]])), late).toHaveLength(1);
    }
    expect(findLateNames(inTray("<IconButton label={label}>{action.icon}</IconButton>"))).toEqual([`${TRAY_ACTION_FILE}: <IconButton> with its native title`]);
    expect(findLateNames(inTray("<IconButton label={label} nativeTitle />"))).toHaveLength(1);
    expect(findLateNames(inTray("<IconButton label={label} nativeTitle={false} {...rest} />"))).toEqual([`${TRAY_ACTION_FILE}: <IconButton {...}>`]);
    expect(findLateNames(inTray("<span title={label} />"))).toEqual([`${TRAY_ACTION_FILE}: <span title>`]);

    expect(findLateNames(stock())).toEqual([]);
  });

  it("lc81_the_gates_see_the_real_tray", () => {
    const sources = stock();
    const changed = (file: string, from: string, to: string): SourceMap => {
      expect(sources.get(file), `${file}: ${from}`).toContain(from);
      return new Map([...sources, [file, sources.get(file)!.replace(from, to)]]);
    };
    expect(findTrayWords(changed(TRAY_ACTION_FILE, "{action.icon}", "{action.icon}{action.label}"))).toHaveLength(1);
    expect(findSecondTrays(changed("components/Toast.tsx", "mp-toast", "mp-selection-bar mp-toast"))).toHaveLength(1);
    expect(findTrayButtonsOutsideActions(changed("features/batch-rename/components/ProgressView.tsx", "<ProgressBar className", "<Button className"))).toHaveLength(1);
    expect(findLateNames(changed(TRAY_ACTION_FILE, " nativeTitle={false}", ""))).toHaveLength(1);
    expect(findLateNames(changed("components/styles/components/selection-bar.css", ".mp-tray-caption {", ".mp-tray-caption { transition: opacity 1ms;"))).toHaveLength(1);
  });
});
