import postcss, { type Root } from "postcss";
import ts from "typescript";
import { type SourceMap } from "./guard-helpers";
import { isGeometryProperty, nestedSelectors, ownDeclarations, selectorClassTokens, selectorSubject } from "./cons-r16-selectors";
import {
  GEOMETRY_DEFS,
  localLookup,
  originOfComponentExpression,
  propertyNameText,
  resolveExportOrigin,
  unwrapExpression,
  type ModuleInfo,
  type ParsedModules,
} from "./cons-r16-registry";

// CONS-R16 component surfaces: which classes belong to a shared component. Nothing is
// listed by hand. A class belongs to the module under components/ whose code names it;
// a class that a page hands to a component through a `…className` prop belongs to the
// component that receives it. A component has a surface when its own sheet rules declare
// geometry. Pure content helpers (Truncate, Thumb) declare none, so their callers may
// size the frame around them.

/** Shared material and text helpers that pages put on their own elements. */
export const UTILITY_CLASSES: ReadonlySet<string> = new Set([
  "mp-lit", "mp-press", "mp-glass", "mp-glass-menu", "mp-glass-panel", "mp-sr-only", "mp-text-truncate", "mp-text-clamp-2",
]);

export interface ComponentSurfaces {
  /** Class (or `prefix-` from a template) -> component modules that name it. */
  rendered: ReadonlyMap<string, ReadonlySet<string>>;
  /** Class handed over by a page -> component modules that receive it. */
  received: ReadonlyMap<string, ReadonlySet<string>>;
  /** Component modules whose own classes carry geometry in a component sheet. */
  withSurface: ReadonlySet<string>;
}

const CLASS_TOKEN = /^mp-[A-Za-z][\w-]*$/;
/** State classes (`is-loaded`) say nothing about their owner unless they stand alone. */
export const STATE_CLASS = /^is-[\w-]+$/;
const CLASS_PROP = /className$/i;

export function isPageFile(file: string): boolean {
  return !file.startsWith("components/");
}

export function parseSheet(file: string, css: string): Root | string {
  try {
    return postcss.parse(css, { from: file });
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}

function addTo(map: Map<string, Set<string>>, key: string, value: string): void {
  const set = map.get(key) ?? new Set<string>();
  set.add(value);
  map.set(key, set);
}

/** Every module that owns a class: exact name, `base--modifier`, or a template prefix. */
export function classOwners(map: ReadonlyMap<string, ReadonlySet<string>>, token: string): Set<string> {
  const owners = new Set<string>(map.get(token) ?? []);
  const base = token.replace(/--.*$/, "");
  if (base !== token) for (const file of map.get(base) ?? []) owners.add(file);
  for (const [name, files] of map) {
    if (name.endsWith("-") && token.startsWith(name)) for (const file of files) owners.add(file);
  }
  return owners;
}

function renderedClasses(modules: ParsedModules): Map<string, Set<string>> {
  const rendered = new Map<string, Set<string>>();
  for (const info of modules.values()) {
    if (isPageFile(info.file)) continue;
    const visit = (node: ts.Node): void => {
      const text = ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddleOrTemplateTail(node)
        ? node.text : undefined;
      for (const token of text?.split(/\s+/) ?? []) if (CLASS_TOKEN.test(token) || STATE_CLASS.test(token)) addTo(rendered, token, info.file);
      ts.forEachChild(node, visit);
    };
    visit(info.sourceFile);
  }
  return rendered;
}

/** Where a name gets its value: every initializer, assignment or function body, through imports. */
function definitionsOf(info: ModuleInfo, name: string, modules: ParsedModules): Array<{ node: ts.Node; info: ModuleInfo }> {
  const found: Array<{ node: ts.Node; info: ModuleInfo }> = (info.variables.get(name) ?? []).map(({ initializer }) => ({ node: initializer, info }));
  const fn = info.functions.get(name);
  if (fn) found.push({ node: fn, info });
  if (found.length > 0) {
    const visit = (node: ts.Node): void => {
      if (ts.isBinaryExpression(node) && isAssignment(node.operatorToken.kind) && ts.isIdentifier(node.left) && node.left.text === name) {
        found.push({ node: node.right, info });
      }
      ts.forEachChild(node, visit);
    };
    visit(info.sourceFile);
    return found;
  }
  const imported = info.imports.get(name);
  const origin = imported && imported.imported !== "*" ? resolveExportOrigin(modules, imported.target, imported.imported) : undefined;
  return origin ? definitionsOf(origin.info, origin.local, modules) : [];
}

export function isAssignment(kind: ts.SyntaxKind): boolean {
  return kind >= ts.SyntaxKind.FirstAssignment && kind <= ts.SyntaxKind.LastAssignment;
}

/** Visits an expression and the definition of everything it names (class maps, helpers, `let`
 *  reassignments, imported constants). Markup is skipped: its classes belong to other elements. */
function walkReachable(
  root: ts.Node,
  info: ModuleInfo,
  modules: ParsedModules,
  visitNode: (node: ts.Node) => void,
  seen: Set<ts.Node> = new Set(),
): void {
  if (seen.has(root)) return;
  seen.add(root);
  const visit = (node: ts.Node): void => {
    if (ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node) || ts.isJsxFragment(node)) return;
    visitNode(node);
    const isName = ts.isIdentifier(node) && !(
      (ts.isPropertyAccessExpression(node.parent) && node.parent.name === node)
      || (ts.isPropertyAssignment(node.parent) && node.parent.name === node));
    if (isName) {
      for (const target of definitionsOf(info, node.text, modules)) walkReachable(target.node, target.info, modules, visitNode, seen);
    }
    ts.forEachChild(node, visit);
  };
  visit(root);
}

/** Over-approximation: every class the expression can name. */
function expressionClasses(expression: ts.Expression, info: ModuleInfo, modules: ParsedModules): string[] {
  const classes = new Set<string>();
  walkReachable(expression, info, modules, (node) => {
    const text = ts.isStringLiteralLike(node) || ts.isTemplateHead(node) || ts.isTemplateMiddleOrTemplateTail(node) ? node.text : "";
    for (const token of text.split(/\s+/)) if (CLASS_TOKEN.test(token)) classes.add(token);
  });
  return [...classes];
}

function attributeExpression(attribute: ts.JsxAttribute): ts.Expression | undefined {
  const initializer = attribute.initializer;
  if (!initializer) return undefined;
  if (ts.isStringLiteral(initializer)) return initializer;
  return ts.isJsxExpression(initializer) ? initializer.expression : undefined;
}

export interface ComponentUse {
  origin: ComponentOrigin;
  /** `…className` values, written as attributes or inside an object. */
  props: Array<{ prop: string; expression: ts.Expression }>;
  /** Objects passed on as a whole: `{...rest}`, `createElement(X, props)`. */
  spreads: ts.Expression[];
}

/** A shared or page component rendered at this node, as JSX or through `createElement`. */
function componentUse(node: ts.Node, info: ModuleInfo, modules: ParsedModules): ComponentUse | undefined {
  const props: ComponentUse["props"] = [];
  const spreads: ts.Expression[] = [];
  const readObject = (expression: ts.Expression, depth: number): void => {
    const value = unwrapExpression(expression);
    if (ts.isObjectLiteralExpression(value)) {
      for (const property of value.properties) {
        if (ts.isSpreadAssignment(property)) readObject(property.expression, depth);
        const name = property.name && propertyNameText(property.name);
        if (!name || !CLASS_PROP.test(name)) continue;
        if (ts.isPropertyAssignment(property)) props.push({ prop: name, expression: property.initializer });
        if (ts.isShorthandPropertyAssignment(property)) props.push({ prop: name, expression: property.name });
      }
      return;
    }
    if (ts.isConditionalExpression(value)) {
      readObject(value.whenTrue, depth);
      readObject(value.whenFalse, depth);
      return;
    }
    if (ts.isBinaryExpression(value)) {
      readObject(value.right, depth);
      return;
    }
    const target = ts.isIdentifier(value) && depth < 4 ? localLookup(info, value.getStart(info.sourceFile))(value.text) : undefined;
    if (target) readObject(target, depth + 1);
    else spreads.push(value);
  };
  if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
    const origin = tagOrigin(node.tagName, info, modules);
    if (!origin) return undefined;
    for (const attribute of node.attributes.properties) {
      if (ts.isJsxSpreadAttribute(attribute)) {
        readObject(attribute.expression, 0);
        continue;
      }
      const name = attribute.name.getText(info.sourceFile);
      const expression = CLASS_PROP.test(name) ? attributeExpression(attribute) : undefined;
      if (expression) props.push({ prop: name, expression });
    }
    return { origin, props, spreads };
  }
  if (ts.isCallExpression(node) && /(?:^|\.)createElement$/.test(node.expression.getText(info.sourceFile))) {
    const [type, object] = node.arguments;
    const origin = type && (ts.isIdentifier(type) || ts.isPropertyAccessExpression(type))
      ? tagOrigin(type as ts.JsxTagNameExpression, info, modules) : undefined;
    if (!origin) return undefined;
    if (object) readObject(object, 0);
    return { origin, props, spreads };
  }
  return undefined;
}

export interface ComponentOrigin {
  file: string;
  local: string;
}

/** Module and local name behind a JSX tag, through aliases, barrels, namespaces and wrappers. */
export function tagOrigin(tag: ts.JsxTagNameExpression, info: ModuleInfo, modules: ParsedModules): ComponentOrigin | undefined {
  if (ts.isPropertyAccessExpression(tag)) {
    if (!ts.isIdentifier(tag.expression)) return undefined;
    const imported = info.imports.get(tag.expression.text);
    if (!imported) return undefined;
    // `ui.Button` (namespace) or `Truncate.Part` (a part of the imported component).
    const origin = resolveExportOrigin(modules, imported.target, imported.imported === "*" ? tag.name.text : imported.imported);
    return origin && { file: origin.info.file, local: origin.local };
  }
  if (!ts.isIdentifier(tag) || !/^[A-Z]/.test(tag.text)) return undefined;
  const imported = info.imports.get(tag.text);
  if (imported) {
    const origin = resolveExportOrigin(modules, imported.target, imported.imported);
    return origin && { file: origin.info.file, local: origin.local };
  }
  const alias = info.functions.has(tag.text) ? undefined : info.variables.get(tag.text)?.[0]?.initializer;
  const origin = alias ? originOfComponentExpression(unwrapExpression(alias), info, modules, new Set()) : undefined;
  return origin?.local ? { file: origin.info.file, local: origin.local } : { file: info.file, local: tag.text };
}

/** Parameter names of a component: prop -> local identifier, plus the rest / whole-props name. */
function componentParameters(fn: ts.SignatureDeclaration, info: ModuleInfo): { named: Map<string, string>; rest?: string } {
  const named = new Map<string, string>();
  const name = fn.parameters[0]?.name;
  if (!name) return { named };
  let rest: string | undefined;
  const read = (pattern: ts.BindingName): void => {
    for (const element of ts.isObjectBindingPattern(pattern) ? pattern.elements : []) {
      if (!ts.isIdentifier(element.name)) continue;
      if (element.dotDotDotToken) rest = element.name.text;
      else named.set(element.propertyName?.getText(info.sourceFile) ?? element.name.text, element.name.text);
    }
  };
  read(name);
  if (!ts.isIdentifier(name)) return { named, rest };
  // `function X(props) { const { className } = props; … }`
  const visit = (node: ts.Node): void => {
    if (ts.isVariableDeclaration(node) && node.initializer && ts.isIdentifier(node.initializer) && node.initializer.text === name.text) read(node.name);
    ts.forEachChild(node, visit);
  };
  visit(fn);
  return { named, rest: rest ?? name.text };
}

function mentions(root: ts.Node, info: ModuleInfo, modules: ParsedModules, test: (node: ts.Node) => boolean): boolean {
  let found = false;
  walkReachable(root, info, modules, (node) => { found ||= test(node); });
  return found;
}

/** Shared modules that end up with the class a component got in `prop`: the component itself
 *  when it is shared, and every component it hands the prop on to. */
function forwardTargets(origin: ComponentOrigin, prop: string, modules: ParsedModules, seen: ReadonlySet<string>): Set<string> {
  const key = `${origin.file}#${origin.local}#${prop}`;
  const targets = new Set<string>(isPageFile(origin.file) ? [] : [origin.file]);
  const info = modules.get(origin.file);
  if (!info || seen.has(key)) return targets;
  const declaration = originOfComponentExpression(
    info.functions.get(origin.local) ?? unwrapExpression(info.variables.get(origin.local)?.[0]?.initializer ?? ts.factory.createNull()),
    info, modules, new Set(),
  )?.node;
  if (!declaration || !ts.isFunctionLike(declaration)) return targets;
  const { named, rest } = componentParameters(declaration, info);
  const local = named.get(prop);
  const carriesProp = (node: ts.Node): boolean =>
    (local !== undefined && ts.isIdentifier(node) && node.text === local)
    || (rest !== undefined && ts.isPropertyAccessExpression(node) && node.name.text === prop
      && ts.isIdentifier(node.expression) && node.expression.text === rest);
  const visit = (node: ts.Node): void => {
    const use = componentUse(node, info, modules);
    if (use) {
      const props = new Set(use.props.filter(({ expression }) => mentions(expression, info, modules, carriesProp)).map((entry) => entry.prop));
      if (local === undefined && rest !== undefined && use.spreads.some((spread) =>
        mentions(spread, info, modules, (part) => ts.isIdentifier(part) && part.text === rest))) props.add(prop);
      for (const name of props) {
        for (const file of forwardTargets(use.origin, name, modules, new Set([...seen, key]))) targets.add(file);
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(declaration);
  return targets;
}

function receivedClasses(modules: ParsedModules): Map<string, Set<string>> {
  const received = new Map<string, Set<string>>();
  for (const info of modules.values()) {
    if (!isPageFile(info.file) || !info.file.endsWith(".tsx")) continue;
    const visit = (node: ts.Node): void => {
      const use = componentUse(node, info, modules);
      for (const { prop, expression } of use?.props ?? []) {
        const tokens = expressionClasses(expression, info, modules);
        if (tokens.length === 0) continue;
        for (const file of forwardTargets((use as ComponentUse).origin, prop, modules, new Set())) {
          for (const token of tokens) addTo(received, token, file);
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(info.sourceFile);
  }
  return received;
}

function modulesWithSurface(rendered: ReadonlyMap<string, ReadonlySet<string>>, modules: ParsedModules, css: SourceMap): Set<string> {
  // Registered controls always count: some are styled by role or intent instead of a class.
  const out = new Set<string>(GEOMETRY_DEFS.flatMap((def) => (def.file && modules.has(def.file) ? def.file : [])));
  for (const [file, source] of css) {
    const root = isPageFile(file) ? "" : parseSheet(file, source);
    if (typeof root === "string") continue;
    root.walkRules((rule) => {
      if (!ownDeclarations(rule).some((declaration) => isGeometryProperty(declaration.prop))) return;
      for (const selector of nestedSelectors(rule)) {
        const { tokens } = selectorSubject(selector, rendered.keys());
        // `.mp-card .mp-part { … }` is the card's layout unless the part's module names both;
        // `.mp-card.mp-note { … }` is one element, so it is the look of both modules.
        const around = selectorClassTokens(selector).filter((name) => !tokens.includes(name));
        for (const token of tokens.filter((name) => !UTILITY_CLASSES.has(name) && !STATE_CLASS.test(name))) {
          for (const owner of classOwners(rendered, token)) {
            if (around.every((name) => classOwners(rendered, name).has(owner))) out.add(owner);
          }
        }
      }
    });
  }
  return out;
}

export function deriveSurfaces(modules: ParsedModules, css: SourceMap): ComponentSurfaces {
  const rendered = renderedClasses(modules);
  return { rendered, received: receivedClasses(modules), withSurface: modulesWithSurface(rendered, modules, css) };
}

/** Shared modules whose surface an element with these classes shows. */
export function surfaceOwners(surfaces: ComponentSurfaces, tokens: readonly string[]): string[] {
  const own = tokens.filter((token) => !UTILITY_CLASSES.has(token) && !STATE_CLASS.test(token));
  if (own.length === 0) return tokens.filter((token) => UTILITY_CLASSES.has(token) || surfaces.rendered.has(token)).map((token) => `.${token}`);
  const owners = new Set<string>();
  for (const token of own) {
    for (const map of [surfaces.rendered, surfaces.received]) {
      for (const file of classOwners(map, token)) if (surfaces.withSurface.has(file)) owners.add(file);
    }
  }
  return [...owners].sort();
}
