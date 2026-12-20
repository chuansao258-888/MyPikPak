import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";
import { isGeometryProperty, isGeometryToken, nestedSelectors, ownDeclarations, selectorSubject } from "./cons-r16-selectors";
import { COMPONENT_SHEETS, COMPOSITE_DEFS, parseModules, propertyNameText, SHARED_CONTROLS, unwrapExpression, type ParsedModules } from "./cons-r16-registry";
import { classOwners, deriveSurfaces, isAssignment, isPageFile, parseSheet, STATE_CLASS, surfaceOwners, UTILITY_CLASSES, type ComponentSurfaces } from "./cons-r16-surfaces";

// CONS-R16 for every shared component (composites included). The control guard covers the
// registered primitives; this one covers whatever components/ renders, read from the code:
//  1. a page sheet may lay a shared component out, never change its geometry or surface;
//  2. inside components/, a component's geometry stays in the sheets registered for it;
//  3. page code may not write geometry onto a DOM node's style.
// There is no allowlist: a new look is a component prop or a rule in the component sheet.

interface SurfaceViolation {
  file: string;
  selector: string;
  property: string;
  owners: string[];
}

/** `*`, `[data-x]`, `:hover`: a subject that names no element and no class can be any component. */
const ANONYMOUS_SUBJECT = /^(?:\*|[[:](?!root|first|last|nth|only|empty|:))/;

/** A role is the component's business: `div[role="option"]` is a file row, a card or a picker row. */
const ROLE_SUBJECT = /\[\s*role\b/;

export function findPageSurfaceOverrides(css: SourceMap, surfaces: ComponentSurfaces): SurfaceViolation[] {
  const known = [...surfaces.rendered.keys(), ...surfaces.received.keys()];
  return scanRules(css, isPageFile, (selector) => {
    const { compound, tokens } = selectorSubject(selector, known);
    // `li.is-active` names an element: whose it is shows only in the browser (component-surface.ts).
    if (/^[a-z]/i.test(compound) && tokens.length > 0 && tokens.every((token) => STATE_CLASS.test(token))) return [];
    const owners = tokens.length > 0 ? surfaceOwners(surfaces, tokens) : [];
    if (/\.|\[\s*class/.test(compound) || owners.length > 0) return owners;
    if (ROLE_SUBJECT.test(compound)) return ["whatever carries that role (name the class)"];
    if (ANONYMOUS_SUBJECT.test(compound)) return ["any element (name the class)"];
    // `small { … }` in a page sheet is app-wide; only the document itself has no class to name.
    const appWide = tokens.length === 0 && !/^(?:html|body|#root|:root|from|to|[\d.]+%)/.test(compound);
    return appWide ? [`every <${compound}> in the app (name the class)`] : [];
  });
}

export function findForeignSheetOverrides(
  css: SourceMap,
  surfaces: ComponentSurfaces,
  homes: ReadonlyMap<string, ReadonlySet<string>> = HOME_SHEETS,
): SurfaceViolation[] {
  return scanRules(css, (file) => !isPageFile(file), (selector, file) => {
    const foreign = new Set<string>();
    const { compound, tokens } = selectorSubject(selector, surfaces.rendered.keys());
    // The app-wide scrollbar look (UI-R64) is one rule over every scroller.
    if (/::-webkit-scrollbar/.test(compound)) return [];
    for (const token of tokens) {
      if (UTILITY_CLASSES.has(token) || RIDER_SHEETS.get(token)?.includes(file)) continue;
      const owners = [...classOwners(surfaces.rendered, token), ...classOwners(surfaces.received, token)]
        .filter((owner) => surfaces.withSurface.has(owner));
      if (owners.some((owner) => homes.get(owner)?.has(file))) continue;
      for (const owner of owners) foreign.add(owner);
    }
    return [...foreign].sort();
  });
}

/** Classes that ride a control through className and have sheets of their own (ToolbarAction). */
const RIDER_SHEETS: ReadonlyMap<string, readonly string[]> = new Map(
  SHARED_CONTROLS.filter((def) => def.kind === "class-owner").flatMap((def) => def.classes.map((name) => [name, def.ownSheets] as const)),
);

/** Component module -> sheets registered for its geometry. */
const HOME_SHEETS: ReadonlyMap<string, ReadonlySet<string>> = new Map(
  [...new Set([...SHARED_CONTROLS.flatMap((def) => def.file ?? []), ...Object.keys(COMPONENT_SHEETS)])].map((file) => [file, new Set([
    ...SHARED_CONTROLS.filter((def) => def.file === file).flatMap((def) => def.ownSheets),
    ...(COMPONENT_SHEETS[file] ?? []),
  ])]),
);

function scanRules(
  css: SourceMap,
  inScope: (file: string) => boolean,
  ownersOf: (selector: string, file: string) => string[],
): SurfaceViolation[] {
  const violations: SurfaceViolation[] = [];
  for (const [file, source] of css) {
    if (!inScope(file)) continue;
    const root = parseSheet(file, source);
    if (typeof root === "string") {
      violations.push({ file, selector: "<parse-error>", property: root, owners: [] });
      continue;
    }
    root.walkRules((rule) => {
      const geometry = ownDeclarations(rule).filter((declaration) => isGeometryProperty(declaration.prop));
      if (geometry.length === 0) return;
      for (const selector of nestedSelectors(rule)) {
        const owners = ownersOf(selector, file);
        if (owners.length === 0) continue;
        for (const declaration of geometry) violations.push({ file, selector: selector.replace(/\s+/g, " "), property: declaration.prop, owners });
      }
    });
  }
  return violations;
}

/** Custom properties a page may not set: size and surface tokens anywhere, and on a shared
 *  component whatever its own sheets read. */
export function findPageTokenOverrides(css: SourceMap, surfaces: ComponentSurfaces): string[] {
  const read = new Set([...css].filter(([file]) => !isPageFile(file))
    .flatMap(([, source]) => [...source.matchAll(/var\(\s*(--[\w-]+)/g)].map((match) => match[1] as string)));
  const known = [...surfaces.rendered.keys(), ...surfaces.received.keys()];
  return [...css].filter(([file]) => isPageFile(file)).flatMap(([file, source]) => {
    const root = parseSheet(file, source);
    const found: string[] = [];
    if (typeof root !== "string") root.walkRules((rule) => {
      for (const { prop } of ownDeclarations(rule).filter((declaration) => declaration.prop.startsWith("--"))) {
        const onComponent = nestedSelectors(rule).some((selector) => surfaceOwners(surfaces, selectorSubject(selector, known).tokens).length > 0);
        if (isGeometryToken(prop) || (onComponent && read.has(prop))) found.push(`${file}: ${rule.selector.replace(/\s+/g, " ")} { ${prop} }`);
      }
    });
    return found;
  });
}

/** The one writer of the user's appearance settings (glass strength) onto the root element. */
const APPEARANCE_OWNER = "app/hooks/usePreferences.ts";

const kebab = (name: string): string => name.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);

/** Geometry written straight onto a node: `node.style.height = …`, `setProperty`, `cssText`, `Object.assign(node.style, …)`. */
export function findPageStyleWrites(modules: ParsedModules): string[] {
  const writes: string[] = [];
  for (const info of modules.values()) {
    if (!isPageFile(info.file)) continue;
    const destructured = new Set<string>();
    const collect = (node: ts.Node): void => {
      if (ts.isBindingElement(node) && ts.isIdentifier(node.name) && (node.propertyName ?? node.name).getText(info.sourceFile) === "style") destructured.add(node.name.text);
      ts.forEachChild(node, collect);
    };
    collect(info.sourceFile);
    const isStyle = (node: ts.Expression): boolean => {
      const value = unwrapExpression(node);
      if (ts.isIdentifier(value) && destructured.has(value.text)) return true;
      if (ts.isPropertyAccessExpression(value)) return value.name.text === "style";
      if (ts.isElementAccessExpression(value)) return ts.isStringLiteralLike(value.argumentExpression) && value.argumentExpression.text === "style";
      const initializer = ts.isIdentifier(value) ? info.variables.get(value.text)?.at(-1)?.initializer : undefined;
      return initializer !== undefined && !ts.isIdentifier(unwrapExpression(initializer)) && isStyle(initializer);
    };
    const report = (node: ts.Node, property: string): void => {
      const line = info.sourceFile.getLineAndCharacterOfPosition(node.getStart(info.sourceFile)).line + 1;
      writes.push(`${info.file}:${line} ${property}`);
    };
    const visit = (node: ts.Node): void => {
      if (ts.isBinaryExpression(node) && isAssignment(node.operatorToken.kind)) {
        const left = unwrapExpression(node.left);
        if ((ts.isPropertyAccessExpression(left) || ts.isElementAccessExpression(left)) && isStyle(left.expression)) {
          const name = ts.isPropertyAccessExpression(left) ? left.name.text
            : ts.isStringLiteralLike(left.argumentExpression) ? left.argumentExpression.text : "<computed>";
          if (name === "<computed>" || name === "cssText" || isGeometryProperty(kebab(name))) report(node, name);
        }
      }
      if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression)) {
        const { name, expression } = node.expression;
        const [first, ...sources] = node.arguments;
        const text = first && ts.isStringLiteralLike(first) ? first.text : undefined;
        const setsOne = (name.text === "setProperty" && isStyle(expression))
          || (name.text === "set" && ts.isPropertyAccessExpression(expression) && expression.name.text === "attributeStyleMap");
        if (setsOne && (text === undefined || isGeometryProperty(text) || (isGeometryToken(text) && info.file !== APPEARANCE_OWNER))) report(node, text ?? "<computed>");
        if (name.text === "setAttribute" && text === "style") report(node, "style attribute");
        for (const source of name.text === "assign" && first && isStyle(first) ? sources : []) {
          const value = unwrapExpression(source);
          if (!ts.isObjectLiteralExpression(value)) report(node, "<object>");
          else for (const property of value.properties) {
            const key = property.name ? propertyNameText(property.name) : "<spread>";
            if (key === undefined || key === "<spread>" || isGeometryProperty(kebab(key))) report(node, key ?? "<computed>");
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(info.sourceFile);
  }
  return writes.sort();
}

/** Every component with a surface names the sheets that really hold its geometry, and no others. */
export function findStaleHomeSheets(
  css: SourceMap,
  surfaces: ComponentSurfaces,
  homes: ReadonlyMap<string, ReadonlySet<string>> = HOME_SHEETS,
): string[] {
  const held = new Map<string, Set<string>>();
  for (const [file, source] of css) {
    const root = isPageFile(file) ? "" : parseSheet(file, source);
    if (typeof root === "string") continue;
    root.walkRules((rule) => {
      if (!ownDeclarations(rule).some((declaration) => isGeometryProperty(declaration.prop))) return;
      for (const selector of nestedSelectors(rule)) {
        for (const token of selectorSubject(selector, surfaces.rendered.keys()).tokens) {
          if (UTILITY_CLASSES.has(token)) continue;
          for (const owner of [...classOwners(surfaces.rendered, token), ...classOwners(surfaces.received, token)]) held.set(owner, (held.get(owner) ?? new Set()).add(file));
        }
      }
    });
  }
  const missing = [...surfaces.withSurface].filter((file) => !homes.get(file)?.size)
    .map((file) => `${file}: register its sheet in cons-r16-registry.ts (it holds ${[...(held.get(file) ?? [])].join(", ")})`);
  const stale = [...homes].flatMap(([file, sheets]) => [...sheets].filter((sheet) => !held.get(file)?.has(sheet)).map((sheet) => `${file}: ${sheet} holds none of its geometry`));
  return [...missing, ...stale].sort();
}

const describeViolation = (violation: SurfaceViolation): string =>
  `${violation.file}: ${violation.selector} { ${violation.property} } restyles ${violation.owners.join(", ")}`;

// ---------------------------------------------------------------------------

const DEMO_TSX: Array<[string, string]> = [
  ["components/Card.tsx", 'export function Card({ className, headClassName, children }) { return <article role="option" className={`mp-card ${className}`}><h3 className={`mp-card-head ${headClassName}`}><Icon />{children}</h3><i className={`mp-card-tone-${children}`} /></article>; }'],
  ["components/Frame.tsx", 'export function Frame({ className }) { return <span className={`mp-frame is-loaded ${className}`} />; }'],
  ["components/Note.tsx", 'import { Card } from "./Card"; export function Note({ className = "" }) { return <Card className={`mp-note${className}`} />; }'],
  ["components/index.ts", 'export { Card } from "./Card"; export { Frame } from "./Frame"; export { Note } from "./Note";'],
];
const DEMO_CSS: Array<[string, string]> = [
  ["components/styles/card.css", ".mp-card { height: 40px; } .mp-card-head { padding: 4px; }"],
  ["components/styles/frame.css", ".mp-frame { display: block; } .mp-card .mp-frame { height: 10px; } .mp-card.mp-note { padding: 9px; }"],
];

function demo(page: string, css: string, extra: Array<[string, string]> = []): string[] {
  const sheets: SourceMap = new Map([...DEMO_CSS, ["features/demo/demo.css", css]]);
  const modules = parseModules(new Map([...DEMO_TSX, ["features/demo/Demo.tsx", page], ...extra]));
  return findPageSurfaceOverrides(sheets, deriveSurfaces(modules, sheets)).map((violation) => `${violation.selector}|${violation.property}`);
}

const IMPORT = 'import { Card, Frame, Note } from "../../components";';

function realTree() {
  const modules = parseModules(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"])));
  const css = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
  return { modules, css, surfaces: deriveSurfaces(modules, css) };
}

describe("cons_r16_component_surface", () => {
  it("cons_r16_surface_page_rules_on_rendered_classes_fail_and_layout_passes", () => {
    for (const css of [
      ".mp-card { height: 50px; }",
      ".mp-page .mp-card-head { font-size: 10px; }",
      ".mp-page .mp-card:hover { background: red; }",
      ".mp-card::before { border: 0; }",
      ".mp-card--wide { padding: 0; }",
      ".mp-card-tone-blue { background: blue; }",
      ".mp-card > svg { height: 10px; }",
      ".mp-page :is(.mp-card, .mp-x) { border: 0; }",
      '.mp-page [class~="mp-card"] { border: 0; }',
      '.mp-page [class*="card-head"] { border: 0; }',
      ".mp-page { .mp-card { border: 0; } }",
      ".mp-card { &.is-on { border: 0; } }",
      "@scope (.mp-card) { :scope { border: 0; } }",
      "@media (max-width: 900px) { .mp-card { font: 700 12px serif; } }",
      ".mp-card { block-size: 10px; }",
      ".mp-card { all: unset; }",
      ".mp-card { -webkit-box-shadow: none; }",
      ".mp-glass { background: red; }",
      '.mp-page [role="switch"] { height: 10px; }',
      ".mp-page * { height: 10px; }",
      ".mp-page [data-entry-id] { height: 10px; }",
      ".mp-card { zoom: 0.5; }",
      '.mp-page div[role="option"] { height: 10px; }',
      'div[role="option"] { height: 10px; }',
      "small { font-size: 10px; }",
      ".mp-page .is-loaded { height: 10px; }",
      ".mp-note { padding: 0; }",
      ".mp-card { text-shadow: none; }",
    ]) expect(demo("", css), css).toHaveLength(1);
    for (const css of [
      ".mp-card { margin: 4px; width: 50%; display: flex; gap: 4px; }",
      ".mp-page:has(.mp-card) { height: 50px; }",
      ".mp-page:not(.mp-card) { height: 50px; }",
      ".mp-card .mp-page-note { font-size: 10px; }",
      ".mp-login.mp-glass { background: red; }",
      ".mp-frame { height: 50px; }",
      ".mp-page p { font-size: 10px; }",
      ".mp-page > :first-child { padding: 0; }",
      ".mp-page-tile.is-loaded { height: 10px; }",
      ".mp-page .is-own { height: 10px; }",
      "html:has(.mp-card) body { background: red; }",
      "@keyframes demo { from { height: 0; } 50% { height: 1px; } to { height: 2px; } }",
    ]) expect(demo("", css), css).toEqual([]);
  });

  it("cons_r16_surface_custom_properties_do_not_reach_into_a_component", () => {
    const sheets: SourceMap = new Map([
      ["components/styles/card.css", ".mp-card { --row-height: 40px; height: var(--row-height); } .mp-card-head { background: var(--page-glow); }"],
      ["features/demo/demo.css", ".mp-page { --radius-card: 0; --page-glow: red; --demo-gap: 3px; } .mp-card { --row-height: 9px; --demo-gap: 3px; }"],
    ]);
    expect(findPageTokenOverrides(sheets, deriveSurfaces(parseModules(new Map(DEMO_TSX)), sheets))).toEqual([
      "features/demo/demo.css: .mp-page { --radius-card }", "features/demo/demo.css: .mp-card { --row-height }",
    ]);
  });

  it("cons_r16_surface_follows_classes_handed_to_a_component", () => {
    const rule = ".mp-demo { padding: 0; }";
    for (const jsx of [
      '<Card className="mp-demo" />',
      '<Card headClassName="mp-demo" />',
      '<Card className={on ? "mp-demo" : ""} />',
      '<Card {...{ className: "mp-demo" }} />',
      '<ui.Card className="mp-demo" />',
      '<Local className="mp-demo" />',
      '<Note className="mp-demo" />',
      '<Plain className="mp-demo" />',
      '<Rest className="mp-demo" />',
      '<Twice tone="mp-x" wrapClassName="mp-demo" />',
    ]) {
      const page = [IMPORT, 'import * as ui from "../../components"; import { Plain, Rest, Twice } from "./Wrap";',
        `const Local = Card; export function Demo({ on }) { return ${jsx}; }`].join("\n");
      expect(demo(page, rule, [["features/demo/Wrap.tsx", [IMPORT,
        "export function Plain({ className }) { return <div><Card className={`x ${className}`} /></div>; }",
        "export function Rest({ tone, ...rest }) { return <Card {...rest} />; }",
        "export function Twice(props) { return <Plain className={props.wrapClassName} />; }",
      ].join("\n")]]), jsx).toHaveLength(1);
    }
    for (const jsx of ['<Frame className="mp-demo" />', '<div className="mp-demo" />', '<Own className="mp-demo" />']) {
      const page = `${IMPORT}\nfunction Own({ className }) { return <div className={className}><Card /></div>; }\nexport function Demo() { return ${jsx}; }`;
      expect(demo(page, rule), jsx).toEqual([]);
    }
  });

  it("cons_r16_surface_follows_classes_through_maps_helpers_and_constants", () => {
    const wrap = (setup: string, className: string) =>
      `${IMPORT}\nimport { CLS } from "./names";\nconst TONE = { a: "mp-demo", b: "x" };\n${setup}\nexport function Demo({ on, tone }) { let cls = ""; if (on) cls = "mp-demo"; return <Card className={${className}} />; }`;
    const names: Array<[string, string]> = [["features/demo/names.ts", 'export const CLS = "mp-demo";']];
    for (const [setup, className] of [
      ["", "TONE[tone]"], ["", "TONE.a"], ["", 'cx({ "mp-demo": on })'], ["", "cls"], ["", "CLS"],
      ["const pick = (on) => (on ? 'mp-demo' : '');", "pick(on)"], ["function pick() { return 'mp-demo'; }", "pick()"],
    ] as const) expect(demo(wrap(setup, className), ".mp-demo { padding: 0; }", names), `${setup} ${className}`).toHaveLength(1);
    for (const page of [
      `${IMPORT}\nexport const demo = () => createElement(Card, { className: "mp-demo" });`,
      `${IMPORT}\nfunction Wrap(props) { const { className } = props; return <Card className={className} />; }\nexport const demo = () => <Wrap className="mp-demo" />;`,
      `${IMPORT}\nfunction Wrap({ className }) { const all = \`x \${className}\`; return <Card className={all} />; }\nexport const demo = () => <Wrap className="mp-demo" />;`,
      `${IMPORT}\nfunction Wrap(props) { return createElement(Card, props); }\nexport const demo = () => <Wrap className="mp-demo" />;`,
    ]) expect(demo(page, ".mp-demo { padding: 0; }"), page).toHaveLength(1);
    expect(demo(wrap("", "tone"), ".mp-demo { padding: 0; }", names)).toEqual([]);
  });

  it("cons_r16_surface_composite_geometry_stays_in_its_registered_sheets", () => {
    const sheets: SourceMap = new Map([
      ["components/styles/card.css", ".mp-card { height: 40px; }"],
      ["components/styles/other.css", ".mp-page .mp-card { height: 50px; } .mp-card { margin: 0; } .mp-card .mp-own { height: 1px; } .mp-demo { height: 2px; }"],
    ]);
    const page: [string, string] = ["features/demo/Demo.tsx", `${IMPORT}\nexport const demo = () => <Card className="mp-demo" />;`];
    const surfaces = deriveSurfaces(parseModules(new Map([...DEMO_TSX, page])), sheets);
    const entry = (...ownSheets: string[]) => new Map([["components/Card.tsx", new Set(ownSheets)]]);
    expect(findForeignSheetOverrides(sheets, surfaces, entry("components/styles/card.css")).map(describeViolation)).toEqual([
      "components/styles/other.css: .mp-page .mp-card { height } restyles components/Card.tsx",
      "components/styles/other.css: .mp-demo { height } restyles components/Card.tsx",
    ]);
    expect(findForeignSheetOverrides(sheets, surfaces, entry("components/styles/card.css", "components/styles/other.css"))).toEqual([]);
    expect(findStaleHomeSheets(sheets, surfaces, entry())).toEqual([expect.stringMatching(/^components\/Card\.tsx: register its sheet/)]);
    expect(findStaleHomeSheets(sheets, surfaces, entry("components/styles/card.css", "components/styles/frame.css"))).toEqual([
      "components/Card.tsx: components/styles/frame.css holds none of its geometry",
    ]);
  });

  it("cons_r16_surface_page_code_writes_no_geometry_onto_nodes", () => {
    const writes = (code: string, file = "features/demo/useDemo.ts") => findPageStyleWrites(parseModules(new Map([[file, code]])));
    for (const code of [
      'node.style.backgroundColor = "red";',
      'node.style["padding"] = "0";',
      "node.style[name] = value;",
      'node.style.cssText = "height: 1px";',
      'node.style.setProperty("font-size", "10px");',
      "node.style.setProperty(name, value);",
      'node.setAttribute("style", "height: 1px");',
      'Object.assign(node.style, { height: "1px" });',
      'Object.assign(node.style, { color: "red" }, { padding: 0 });',
      'node.style.cssText += "height: 1px";',
      'const css = node.style; css.minHeight = "1px";',
      'const { style } = node; style.height = "1px";',
      'node.style.padding += "1px";',
      'node.attributeStyleMap.set("height", 1);',
      'node.style.setProperty("--radius-card", "0");',
    ]) {
      expect(writes(code), code).toHaveLength(1);
      expect(writes(code, "components/useDemo.ts"), code).toEqual([]);
    }
    expect(writes('root.style.setProperty("--glass-alpha-scale", "1");')).toHaveLength(1);
    expect(writes('root.style.setProperty("--glass-alpha-scale", "1");', "app/hooks/usePreferences.ts")).toEqual([]);
    expect(writes('root.style.setProperty("height", "1px");', "app/hooks/usePreferences.ts")).toHaveLength(1);
    for (const code of ['node.style.setProperty("--x", "1px");', 'node.style.transform = "none";', 'node.dataset.drop = "true";', 'node.style.removeProperty("height");']) {
      expect(writes(code), code).toEqual([]);
    }
  });

  it("cons_r16_surface_unreadable_sheet_fails", () => {
    expect(demo("", ".mp-card { height: 40px;")).toEqual([expect.stringContaining("<parse-error>")]);
  });

  it("cons_r16_surface_the_current_tree_has_no_override", { timeout: 60_000 }, () => {
    const { modules, css, surfaces } = realTree();
    expect(findPageSurfaceOverrides(css, surfaces).map(describeViolation)).toEqual([]);
    expect(findForeignSheetOverrides(css, surfaces).map(describeViolation)).toEqual([]);
    expect(findStaleHomeSheets(css, surfaces)).toEqual([]);
    expect(findPageTokenOverrides(css, surfaces)).toEqual([]);
    expect(findPageStyleWrites(modules)).toEqual([]);
    // Not empty by accident: one page rule on each composite's own class is caught in this tree.
    for (const def of COMPOSITE_DEFS) {
      const own = [...surfaces.rendered].find(([token, files]) =>
        files.size === 1 && files.has(def.file as string) && !token.endsWith("-") && !UTILITY_CLASSES.has(token))?.[0];
      expect(own, `${def.name} renders a class of its own`).toBeTruthy();
      const probe: SourceMap = new Map([["features/probe/probe.css", `.mp-probe .${own} { padding: 1px; }`]]);
      expect(findPageSurfaceOverrides(probe, surfaces), `.${own} of ${def.name}`).toHaveLength(1);
    }
  });
});
