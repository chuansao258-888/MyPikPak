import type { Rule } from "postcss";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  classTokensOfCompound,
  lastCompound,
  parseCssTrees,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SourceMap,
} from "./guard-helpers";
import { classNameTokensOfJsx, findJsxAttribute, jsxAttributeLiteral, parseTsx } from "./tsx-guard-helpers";

// UI-46 (live-check round 015): the loading, empty and error state of a page have one place, the shared
// container `.mp-empty-region` (components/states/PageState), which LoadingState, EmptyState and
// ErrorState bring along. A page renders none of the state classes, neither moves nor lays out one of
// them, and puts a state into a flex column that grows with the page at every width (G5); in any other
// box the state stands at the top or in a place of its own. UI-47: an error with a button is ErrorState, whose button is called 重试.

const STATE_CLASSES = new Set(["mp-empty-region", "mp-empty-state", "mp-loading-state", "mp-error-state"]);
const STATE_COMPONENTS = new Set(["LoadingState", "EmptyState", "ErrorState"]);
const PLACE = /^(?:position|inset.*|top|right|bottom|left|margin.*|padding.*|transform|translate|height|min-height|display|flex.*|align-.*|justify-.*|place-.*)$/;
/** The files of the shared look; everything else is a user of it. */
const OWNERS = /^components\/(?:states\/|EmptyState\.tsx$|styles\/components\/(?:content|states)\.css$)/;
/** Parts of a dialog, a bubble or an overlay; their states are not page-level. */
const NOT_A_PAGE = /(?:Dialog|Overlay|BubblePanel|RuleList)\.tsx$/;

interface ClassRule { classes: string[]; values: Map<string, string> }

/** The rules for nothing but classes of one element. Those in @media and the like are left out: they do not always hold. */
function classRules(sources: SourceMap): ClassRule[] {
  const rules: ClassRule[] = [];
  for (const { root } of parseCssTrees(new Map([...sources].filter(([file]) => file.endsWith(".css"))))) {
    root.each((rule) => {
      if (rule.type !== "rule") return;
      const values = new Map(rule.nodes.flatMap((node) => (node.type === "decl" ? [[node.prop, node.value] as const] : [])));
      for (const selector of rule.selectors) {
        if (/^(?:\.[\w-]+)+$/.test(selector.trim())) rules.push({ classes: classTokensOfCompound(selector.trim()), values });
      }
    });
  }
  return rules;
}

/** A flex column that takes the rest of its parent. All rules have to agree: which one wins is not known here. */
function growsWithPage(classes: readonly string[], rules: readonly ClassRule[]): boolean {
  const own = rules.filter((rule) => rule.classes.every((name) => classes.includes(name)));
  const all = (props: string[], wanted: RegExp) => {
    const values = own.flatMap((rule) => props.flatMap((prop) => rule.values.get(prop) ?? []));
    return values.length > 0 && values.every((value) => wanted.test(value));
  };
  return all(["display"], /^flex$/) && all(["flex-direction"], /^column$/) && all(["flex", "flex-grow"], /^[1-9]/);
}

/** The element a state stands in; undefined when it is what the component returns or passes on. */
function holderOf(node: ts.Node): ts.JsxElement | undefined {
  let current = node.parent;
  while (current) {
    if (ts.isJsxElement(current)) return current;
    if (!(ts.isParenthesizedExpression(current) || ts.isConditionalExpression(current) || ts.isBinaryExpression(current)
      || ts.isJsxExpression(current) || ts.isJsxFragment(current))) return undefined;
    current = current.parent;
  }
  return undefined;
}

const isFlag = (node: ts.JsxOpeningLikeElement, name: string) => findJsxAttribute(node, name) !== undefined;
/** Rows stay beside these; they are no page-level state. */
const standsBesideRows = (node: ts.JsxOpeningLikeElement) => isFlag(node, "inline")
  || ["inline", "skeleton"].includes(jsxAttributeLiteral(node, "variant") ?? "");

export function findPageStateViolations(sources: SourceMap): string[] {
  const violations: string[] = [];
  const rules = classRules(sources);
  for (const { file, root } of parseCssTrees(new Map([...sources].filter(([name]) => name.endsWith(".css") && !OWNERS.test(name))))) {
    root.walkDecls(PLACE, (decl) => {
      if (decl.parent?.type !== "rule") return;
      for (const selector of (decl.parent as Rule).selectors) {
        if (classTokensOfCompound(lastCompound(selector)).some((token) => STATE_CLASSES.has(token))) {
          violations.push(`${file}: ${selector.trim()} moves a state (${decl.prop})`);
        }
      }
    });
  }
  for (const [file, source] of sources) {
    if (!file.endsWith(".tsx") || OWNERS.test(file)) continue;
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const name = node.tagName.getText();
        for (const token of classNameTokensOfJsx(node)) {
          if (STATE_CLASSES.has(token)) violations.push(`${file}: <${name}> draws .${token} itself`);
        }
        if (file.startsWith("features/") && name === "EmptyState" && jsxAttributeLiteral(node, "icon") === "alert" && isFlag(node, "action")) {
          violations.push(`${file}: an error with a button is <ErrorState>`);
        }
        if (file.startsWith("features/") && STATE_COMPONENTS.has(name) && !standsBesideRows(node) && !NOT_A_PAGE.test(file)) {
          const holder = holderOf(node)?.openingElement;
          const classes = holder ? classNameTokensOfJsx(holder) : [];
          if (holder && !growsWithPage(classes, rules)) {
            violations.push(`${file}: <${name}> stands in <${holder.tagName.getText()} class="${classes.join(" ")}">, which does not grow with the page`);
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(parseTsx(file, source));
  }
  return violations.sort();
}

describe("UI-46 one place for the states of a page", () => {
  it("fails for a page that places a state itself", () => {
    const css = ".mp-page { display: flex; flex-direction: column; flex: 1 1 auto; }\n.mp-demo-loading { display: flex; align-items: center; }";
    const find = (body: string, more = "") => findPageStateViolations(new Map([
      ["features/demo/demo.css", `${css}\n${more}`],
      ["features/demo/DemoPage.tsx", `const page = ${body};`],
    ]));
    expect(find('<div className="mp-page">{busy ? <LoadingState /> : <EmptyState icon="alert" title="" description="" />}</div>')).toEqual([]);
    expect(find('<div className="mp-demo-loading"><LoadingState variant="spinner" inline /></div>')).toEqual([]);
    expect(find('<div className="mp-page"><div className="mp-demo-loading"><LoadingState /></div></div>')).toEqual([
      'features/demo/DemoPage.tsx: <LoadingState> stands in <div class="mp-demo-loading">, which does not grow with the page',
    ]);
    expect(find('<div className="mp-page"><div className="mp-empty-region"><i /></div></div>')).toEqual([
      "features/demo/DemoPage.tsx: <div> draws .mp-empty-region itself",
    ]);
    expect(find('<div className="mp-page"><EmptyState icon="alert" title="" description="" action={<b />} /></div>')).toEqual([
      "features/demo/DemoPage.tsx: an error with a button is <ErrorState>",
    ]);
    expect(find("null", ".mp-page > .mp-loading-state { transform: none; }")).toEqual([
      "features/demo/demo.css: .mp-page > .mp-loading-state moves a state (transform)",
    ]);
  });

  it("G5 fails for a parent that is no growing flex column at every width", () => {
    const find = (css: string, classes = "mp-box") => findPageStateViolations(new Map([
      ["features/demo/demo.css", css],
      ["features/demo/DemoPage.tsx", `const page = <div className="${classes}"><EmptyState icon="alert" title="" description="" /></div>;`],
    ]));
    const refused = (classes = "mp-box") => [`features/demo/DemoPage.tsx: <EmptyState> stands in <div class="${classes}">, which does not grow with the page`];
    expect(find(".mp-box { display: flex; flex-direction: column; flex: 1; }")).toEqual([]);
    expect(find(".mp-box { flex: 1; }\n.mp-box { display: flex; flex-direction: column; }")).toEqual([]);
    expect(find(".mp-box { flex: 1; }")).toEqual(refused());
    expect(find(".mp-box { display: flex; flex: 1; }")).toEqual(refused());
    expect(find(".mp-box { display: grid; place-items: center; flex: 1 1 auto; }")).toEqual(refused());
    expect(find(".mp-box { display: flex; flex-direction: column; }")).toEqual(refused());
    expect(find(".mp-box { display: flex; flex-direction: column; }\n@media (max-width: 980px) { .mp-box { flex: 1; } }")).toEqual(refused());
    const both = ".mp-box { display: flex; flex-direction: column; }\n.mp-box.is-open { flex: 1; }";
    expect(find(both)).toEqual(refused());
    expect(find(both, "mp-box is-open")).toEqual([]);
  });

  it.each(["display: grid", "flex: none", "flex-grow: 0", "padding: 20px", "padding-top: 20px", "align-items: start", "justify-content: start", "place-items: center"])(
    "G5 fails for a page that sets %s on a state", (declaration) => {
      const find = (file: string) => findPageStateViolations(new Map([[file, `.mp-page .mp-empty-region { ${declaration}; }`]]));
      expect(find("features/demo/demo.css")).toEqual([`features/demo/demo.css: .mp-page .mp-empty-region moves a state (${declaration.split(":")[0]})`]);
      expect(find("components/styles/components/content.css")).toEqual([]);
    });

  it("holds for every page", () => {
    expect(findPageStateViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css", ".tsx"])))).toEqual([]);
  });

  it("UI-47 calls the button 重试 everywhere", () => {
    const locales = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts"]).filter((file) => file.includes("zh-CN")));
    expect(locales.size).toBeGreaterThan(0);
    expect([...locales].filter(([, source]) => source.includes("重试加载")).map(([file]) => file)).toEqual([]);
  });
});
