import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, UI_ROOT, walkFiles, type SourceMap } from "./guard-helpers";
import { findJsxAttribute, jsxAttributeExpression, parseTsx, unwrapExpression } from "./tsx-guard-helpers";
import { UX01_CONFIRM_REGISTER, type Ux01ConfirmElement, type Ux01ConfirmEntry } from "./ux01-confirm-register";

// UX-01 / LC-126 G1 & G2 guard:
// - G1: every `data-dialog-confirm` button, `<ConfirmDialog>` and `*ConfirmPanel`
//   in `ui/src/{features,app}` is registered exactly once in `ux01-confirm-register.ts`.
// - G2: only `shows-answer` (and temporary `to-repair` entries) may carry
//   `pending`, `closeDisabled`, `dismissOnMask={!…}`, or a `disabled` that
//   depends on a running request on the dialog or confirm button (tracked across
//   local variable aliases, destructuring, passed props, and footer variables).

export interface ConfirmSite {
  file: string;
  component: string;
  element: Ux01ConfirmElement;
  index: number;
  line: number;
  node: ts.JsxOpeningLikeElement;
  enclosingDialog: ts.JsxOpeningLikeElement | null;
  ast: ts.SourceFile;
}

const SCAN_ROOTS = ["features/", "app/"];
const WAITING_IDENT_RE = /(?:busy|pending|submitting|saving|unlocking|starting|loading|checking|inflight|rereading|clearing|running|deleting|removing|moving|uploading|packing|extracting|renaming)/i;
const VALID_REPAIR_RULES = new Set(["LC-124", "LC-125", "LC-128"]);

function siteKey(entry: { file: string; component: string; element: Ux01ConfirmElement; index: number }): string {
  return `${entry.file}#${entry.component}#${entry.element}#${entry.index}`;
}

function enclosingFnName(node: ts.Node): string {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isFunctionDeclaration(current) && current.name) return current.name.text;
    if (ts.isVariableDeclaration(current) && ts.isIdentifier(current.name) && /^[A-Z]/.test(current.name.text)) {
      return current.name.text;
    }
    current = current.parent;
  }
  return "(module)";
}

function isInFooterVariable(node: ts.Node): ts.Identifier | null {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isVariableDeclaration(current) && ts.isIdentifier(current.name)) {
      if (current.name.text.toLowerCase().includes("footer")) return current.name;
    }
    current = current.parent;
  }
  return null;
}

function findEnclosingDialog(ast: ts.SourceFile, node: ts.Node): ts.JsxOpeningLikeElement | null {
  let current: ts.Node | undefined = node.parent;
  while (current) {
    if (ts.isJsxElement(current)) {
      const name = current.openingElement.tagName.getText(ast);
      if (name === "Dialog" || name === "ConfirmDialog") return current.openingElement;
    }
    current = current.parent;
  }
  // Follow `const footer = <Button data-dialog-confirm ... />; return <Dialog footer={footer} />`.
  const footerVar = isInFooterVariable(node);
  if (footerVar) {
    let found: ts.JsxOpeningLikeElement | null = null;
    const search = (cur: ts.Node): void => {
      if (found) return;
      if (ts.isJsxOpeningElement(cur) || ts.isJsxSelfClosingElement(cur)) {
        const name = cur.tagName.getText(ast);
        if (name === "Dialog" || name === "ConfirmDialog") {
          const footerAttr = findJsxAttribute(cur, "footer");
          const expr = footerAttr && jsxAttributeExpression(footerAttr);
          if (expr && ts.isIdentifier(unwrapExpression(expr)) && unwrapExpression(expr).getText(ast) === footerVar.text) {
            found = cur;
            return;
          }
        }
      }
      ts.forEachChild(cur, search);
    };
    search(ast);
    return found;
  }
  return null;
}

function collectBindings(ast: ts.SourceFile): Map<string, ts.Expression[]> {
  const bindings = new Map<string, ts.Expression[]>();
  const add = (name: string, expr: ts.Expression) => {
    const list = bindings.get(name) ?? [];
    list.push(expr);
    bindings.set(name, list);
  };
  const visit = (node: ts.Node): void => {
    if (ts.isVariableDeclaration(node) && node.initializer) {
      if (ts.isIdentifier(node.name)) {
        add(node.name.text, node.initializer);
      } else if (ts.isObjectBindingPattern(node.name)) {
        for (const el of node.name.elements) {
          if (!ts.isIdentifier(el.name)) continue;
          const propName = el.propertyName && ts.isIdentifier(el.propertyName) ? el.propertyName.text : el.name.text;
          if (WAITING_IDENT_RE.test(propName)) {
            add(el.name.text, el.propertyName && ts.isIdentifier(el.propertyName) ? el.propertyName : el.name);
          }
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(ast);
  return bindings;
}

function collectPropPassSites(asts: Map<string, ts.SourceFile>): Map<string, { file: string; expr: ts.Expression }[]> {
  const sites = new Map<string, { file: string; expr: ts.Expression }[]>();
  for (const [file, ast] of asts) {
    const visit = (node: ts.Node): void => {
      if (ts.isJsxAttribute(node) && ts.isIdentifier(node.name) && node.initializer && ts.isJsxExpression(node.initializer) && node.initializer.expression) {
        const key = node.name.text;
        const list = sites.get(key) ?? [];
        list.push({ file, expr: node.initializer.expression });
        sites.set(key, list);
      }
      ts.forEachChild(node, visit);
    };
    visit(ast);
  }
  return sites;
}

function exprDependsOnWaiting(
  expr: ts.Expression,
  file: string,
  bindingsByFile: Map<string, Map<string, ts.Expression[]>>,
  propSites: Map<string, { file: string; expr: ts.Expression }[]>,
  seen: Set<string>,
  depth = 0,
): boolean {
  if (depth > 10) return false;
  const node = unwrapExpression(expr);
  if (node.kind === ts.SyntaxKind.FalseKeyword || node.kind === ts.SyntaxKind.NullKeyword || node.kind === ts.SyntaxKind.UndefinedKeyword) {
    return false;
  }
  if (node.kind === ts.SyntaxKind.TrueKeyword) return true;
  if (ts.isPrefixUnaryExpression(node)) {
    return exprDependsOnWaiting(node.operand, file, bindingsByFile, propSites, seen, depth + 1);
  }
  if (ts.isBinaryExpression(node)) {
    return exprDependsOnWaiting(node.left, file, bindingsByFile, propSites, seen, depth + 1)
      || exprDependsOnWaiting(node.right, file, bindingsByFile, propSites, seen, depth + 1);
  }
  if (ts.isConditionalExpression(node)) {
    return exprDependsOnWaiting(node.condition, file, bindingsByFile, propSites, seen, depth + 1)
      || exprDependsOnWaiting(node.whenTrue, file, bindingsByFile, propSites, seen, depth + 1)
      || exprDependsOnWaiting(node.whenFalse, file, bindingsByFile, propSites, seen, depth + 1);
  }
  if (ts.isPropertyAccessExpression(node)) {
    if (WAITING_IDENT_RE.test(node.name.text)) return true;
    return exprDependsOnWaiting(node.expression, file, bindingsByFile, propSites, seen, depth + 1);
  }
  if (ts.isIdentifier(node)) {
    const name = node.text;
    const key = `${file}:${name}`;
    if (seen.has(key)) return false;
    seen.add(key);
    if (WAITING_IDENT_RE.test(name)) return true;
    const locals = bindingsByFile.get(file)?.get(name);
    if (locals && locals.length > 0) {
      return locals.some((init) => exprDependsOnWaiting(init, file, bindingsByFile, propSites, new Set(seen), depth + 1));
    }
    const propKey = `prop:${name}`;
    if (seen.has(propKey)) return false;
    seen.add(propKey);
    return (propSites.get(name) ?? []).some((site) =>
      exprDependsOnWaiting(site.expr, site.file, bindingsByFile, propSites, new Set(seen), depth + 1));
  }
  return false;
}

function isFalseLiteral(attr: ts.JsxAttribute): boolean {
  const expr = jsxAttributeExpression(attr);
  if (!expr) return false;
  return unwrapExpression(expr).kind === ts.SyntaxKind.FalseKeyword;
}

function isNegatedExpr(attr: ts.JsxAttribute): boolean {
  const expr = jsxAttributeExpression(attr);
  if (!expr) return false;
  const node = unwrapExpression(expr);
  return ts.isPrefixUnaryExpression(node) && node.operator === ts.SyntaxKind.ExclamationToken;
}

function findWaitingMarksOnElement(
  tag: ts.JsxOpeningLikeElement,
  file: string,
  bindingsByFile: Map<string, Map<string, ts.Expression[]>>,
  propSites: Map<string, { file: string; expr: ts.Expression }[]>,
): string[] {
  const marks: string[] = [];
  for (const attrName of ["pending", "closeDisabled"]) {
    const attr = findJsxAttribute(tag, attrName);
    if (attr && !isFalseLiteral(attr)) {
      marks.push(attrName);
    }
  }
  const dismissOnMask = findJsxAttribute(tag, "dismissOnMask");
  if (dismissOnMask && isNegatedExpr(dismissOnMask)) {
    marks.push("dismissOnMask={!...}");
  }
  const disabled = findJsxAttribute(tag, "disabled");
  if (disabled) {
    const expr = jsxAttributeExpression(disabled);
    if (expr && exprDependsOnWaiting(expr, file, bindingsByFile, propSites, new Set())) {
      marks.push("disabled(waiting)");
    }
  }
  const confirmDisabled = findJsxAttribute(tag, "confirmDisabled");
  if (confirmDisabled) {
    const expr = jsxAttributeExpression(confirmDisabled);
    if (expr && exprDependsOnWaiting(expr, file, bindingsByFile, propSites, new Set())) {
      marks.push("confirmDisabled(waiting)");
    }
  }
  return marks;
}

export function scanConfirmSites(sources: SourceMap): {
  sites: ConfirmSite[];
  asts: Map<string, ts.SourceFile>;
} {
  const sites: ConfirmSite[] = [];
  const asts = new Map<string, ts.SourceFile>();

  for (const [file, raw] of sources) {
    if (!file.endsWith(".tsx")) continue;
    if (!SCAN_ROOTS.some((prefix) => file.startsWith(prefix))) continue;
    const ast = parseTsx(file, raw);
    asts.set(file, ast);

    const counters = new Map<string, number>();
    const nextIndex = (component: string, element: Ux01ConfirmElement): number => {
      const k = `${component}#${element}`;
      const n = (counters.get(k) ?? 0) + 1;
      counters.set(k, n);
      return n;
    };

    const visit = (node: ts.Node): void => {
      if (ts.isFunctionDeclaration(node) && node.name && /ConfirmPanel$/.test(node.name.text) && node.body) {
        // Record the confirm panel's primary button (or root element) once per panel declaration.
        let panelTarget: ts.JsxOpeningLikeElement | null = null;
        let fallbackRoot: ts.JsxOpeningLikeElement | null = null;
        const findPanelTarget = (inner: ts.Node): void => {
          if (ts.isJsxOpeningElement(inner) || ts.isJsxSelfClosingElement(inner)) {
            if (!fallbackRoot) fallbackRoot = inner;
            const tagName = inner.tagName.getText(ast);
            const variantAttr = findJsxAttribute(inner, "variant");
            const variantExpr = variantAttr && jsxAttributeExpression(variantAttr);
            const unwrappedVariant = variantExpr && unwrapExpression(variantExpr);
            if (tagName === "Button" && unwrappedVariant && ts.isStringLiteralLike(unwrappedVariant) && unwrappedVariant.text === "primary") {
              panelTarget = inner;
            }
          }
          ts.forEachChild(inner, findPanelTarget);
        };
        findPanelTarget(node.body);
        const target = panelTarget ?? fallbackRoot;
        if (target) {
          const component = node.name.text;
          const line = ast.getLineAndCharacterOfPosition((target as ts.JsxOpeningLikeElement).getStart(ast)).line + 1;
          sites.push({
            file,
            component,
            element: "confirm-panel",
            index: nextIndex(component, "confirm-panel"),
            line,
            node: target,
            enclosingDialog: null,
            ast,
          });
        }
        return;
      }

      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const tagName = node.tagName.getText(ast);
        const component = enclosingFnName(node);
        if (tagName === "ConfirmDialog") {
          const line = ast.getLineAndCharacterOfPosition(node.getStart(ast)).line + 1;
          sites.push({
            file,
            component,
            element: "ConfirmDialog",
            index: nextIndex(component, "ConfirmDialog"),
            line,
            node,
            enclosingDialog: node,
            ast,
          });
        } else if (findJsxAttribute(node, "data-dialog-confirm")) {
          const line = ast.getLineAndCharacterOfPosition(node.getStart(ast)).line + 1;
          sites.push({
            file,
            component,
            element: "data-dialog-confirm",
            index: nextIndex(component, "data-dialog-confirm"),
            line,
            node,
            enclosingDialog: findEnclosingDialog(ast, node),
            ast,
          });
        }
      }
      ts.forEachChild(node, visit);
    };

    visit(ast);
  }

  return { sites, asts };
}

function isAsyncModifier(node: ts.Node): boolean {
  if (!ts.canHaveModifiers(node)) return false;
  return (ts.getModifiers(node) ?? []).some((m) => m.kind === ts.SyntaxKind.AsyncKeyword);
}

function fileImportsStepsAside(ast: ts.SourceFile): boolean {
  for (const stmt of ast.statements) {
    if (ts.isImportDeclaration(stmt) && ts.isStringLiteralLike(stmt.moduleSpecifier)) {
      if (/helpers\/stepsAside(?:\.[tj]sx?)?$/.test(stmt.moduleSpecifier.text)) {
        return true;
      }
    }
  }
  return false;
}

function nodeCallsExpectStepsAside(node: ts.Node): boolean {
  let found = false;
  const visit = (cur: ts.Node): void => {
    if (found) return;
    if (ts.isCallExpression(cur) && ts.isIdentifier(cur.expression) && cur.expression.text === "expectStepsAside") {
      found = true;
      return;
    }
    ts.forEachChild(cur, visit);
  };
  visit(node);
  return found;
}

function findOwnerImportFromSrc(ast: ts.SourceFile, owner: string): string | null {
  for (const stmt of ast.statements) {
    if (!ts.isImportDeclaration(stmt) || !ts.isStringLiteralLike(stmt.moduleSpecifier)) continue;
    const spec = stmt.moduleSpecifier.text;
    if (!/(?:^|\/)src(?:\/|$)/.test(spec)) continue;
    const clause = stmt.importClause;
    if (!clause || clause.isTypeOnly) continue;
    if (clause.name && clause.name.text === owner) return clause.name.text;
    if (clause.namedBindings && ts.isNamedImports(clause.namedBindings)) {
      for (const el of clause.namedBindings.elements) {
        if (el.isTypeOnly) continue;
        const imported = el.propertyName ? el.propertyName.text : el.name.text;
        if (imported === owner) return el.name.text;
      }
    }
  }
  return null;
}

function componentReceivesConfirmProp(ast: ts.SourceFile | undefined, componentName: string): boolean {
  if (!ast) return false;
  const confirmProps = new Set(["onConfirm", "onSubmit", "onMove"]);
  let found = false;
  const inspectParams = (params: ts.NodeArray<ts.ParameterDeclaration>): boolean => {
    const first = params[0];
    if (!first || !ts.isObjectBindingPattern(first.name)) return false;
    return first.name.elements.some((el) => {
      const prop = el.propertyName && ts.isIdentifier(el.propertyName)
        ? el.propertyName.text
        : ts.isIdentifier(el.name) ? el.name.text : "";
      return confirmProps.has(prop);
    });
  };
  const visit = (cur: ts.Node): void => {
    if (found) return;
    if (ts.isFunctionDeclaration(cur) && cur.name?.text === componentName) {
      if (inspectParams(cur.parameters)) found = true;
      return;
    }
    if (ts.isVariableDeclaration(cur) && ts.isIdentifier(cur.name) && cur.name.text === componentName && cur.initializer) {
      const init = unwrapExpression(cur.initializer);
      if ((ts.isArrowFunction(init) || ts.isFunctionExpression(init)) && inspectParams(init.parameters)) {
        found = true;
        return;
      }
    }
    ts.forEachChild(cur, visit);
  };
  visit(ast);
  return found;
}

function nodeUsesIdentifier(
  node: ts.Node,
  targetName: string,
  localFns: Map<string, ts.Node>,
  seen: Set<string>,
): boolean {
  let found = false;
  const visit = (cur: ts.Node): void => {
    if (found) return;
    if (ts.isTypeNode(cur)) return;
    if (ts.isIdentifier(cur)) {
      const parent = cur.parent;
      if (parent && ts.isPropertyAccessExpression(parent) && parent.name === cur) return;
      if (parent && ts.isPropertyAssignment(parent) && parent.name === cur) return;
      if (cur.text === targetName) {
        found = true;
        return;
      }
      if (!seen.has(cur.text)) {
        const helper = localFns.get(cur.text);
        if (helper) {
          seen.add(cur.text);
          if (nodeUsesIdentifier(helper, targetName, localFns, seen)) {
            found = true;
            return;
          }
        }
      }
    }
    ts.forEachChild(cur, visit);
  };
  visit(node);
  return found;
}

function findActiveStepsAsideTest(ast: ts.SourceFile, testName: string): { found: boolean; callsHelper: boolean; body: ts.Node | null } {
  let found = false;
  let callsHelper = false;
  let body: ts.Node | null = null;
  const visit = (cur: ts.Node): void => {
    if (found && callsHelper) return;
    if (ts.isCallExpression(cur) && ts.isIdentifier(cur.expression)) {
      const callee = cur.expression.text;
      if ((callee === "it" || callee === "test") && cur.arguments.length >= 2) {
        const arg0 = cur.arguments[0];
        const arg1 = cur.arguments[1];
        if (arg0 && arg1 && ts.isStringLiteralLike(arg0) && arg0.text === testName) {
          if (ts.isFunctionExpression(arg1) || ts.isArrowFunction(arg1)) {
            found = true;
            body = arg1.body;
            if (nodeCallsExpectStepsAside(arg1.body)) {
              callsHelper = true;
            }
          }
        }
      }
    }
    ts.forEachChild(cur, visit);
  };
  visit(ast);
  return { found, callsHelper, body };
}

function collectLocalFunctions(ast: ts.SourceFile): Map<string, ts.Node> {
  const fns = new Map<string, ts.Node>();
  const visit = (cur: ts.Node): void => {
    if (ts.isFunctionDeclaration(cur) && cur.name) {
      fns.set(cur.name.text, cur);
    } else if (ts.isVariableDeclaration(cur) && ts.isIdentifier(cur.name) && cur.initializer) {
      const init = unwrapExpression(cur.initializer);
      if (ts.isArrowFunction(init) || ts.isFunctionExpression(init)) {
        fns.set(cur.name.text, init);
      }
    }
    ts.forEachChild(cur, visit);
  };
  visit(ast);
  return fns;
}

function collectSameFilePropExprs(ast: ts.SourceFile): Map<string, ts.Expression[]> {
  const props = new Map<string, ts.Expression[]>();
  const visit = (cur: ts.Node): void => {
    if (ts.isJsxAttribute(cur) && ts.isIdentifier(cur.name) && cur.initializer && ts.isJsxExpression(cur.initializer) && cur.initializer.expression) {
      const name = cur.name.text;
      const list = props.get(name) ?? [];
      list.push(cur.initializer.expression);
      props.set(name, list);
    }
    ts.forEachChild(cur, visit);
  };
  visit(ast);
  return props;
}

function findAsyncWaitInNode(
  node: ts.Node,
  localFns: Map<string, ts.Node>,
  sameFileProps: Map<string, ts.Expression[]>,
  followStep: boolean,
): string | null {
  const target = ts.isExpression(node) ? unwrapExpression(node) : node;

  if (ts.isIdentifier(target)) {
    if (!followStep) return null;
    const local = localFns.get(target.text);
    if (local) {
      const hit = findAsyncWaitInNode(local, localFns, sameFileProps, false);
      if (hit) return hit;
    }
    for (const expr of sameFileProps.get(target.text) ?? []) {
      const hit = findAsyncWaitInNode(expr, localFns, sameFileProps, false);
      if (hit) return hit;
    }
    return null;
  }

  if (
    (ts.isArrowFunction(target) || ts.isFunctionExpression(target) || ts.isFunctionDeclaration(target))
    && isAsyncModifier(target)
  ) {
    return "async";
  }

  let hit: string | null = null;
  const walk = (cur: ts.Node): void => {
    if (hit) return;
    if (ts.isAwaitExpression(cur)) {
      hit = "await";
      return;
    }
    if (ts.isCallExpression(cur)) {
      if (ts.isPropertyAccessExpression(cur.expression) && cur.expression.name.text === "then") {
        hit = ".then(";
        return;
      }
      if (followStep && ts.isIdentifier(cur.expression)) {
        const name = cur.expression.text;
        const local = localFns.get(name);
        if (local) {
          hit = findAsyncWaitInNode(local, localFns, sameFileProps, false);
          if (hit) return;
        }
        for (const expr of sameFileProps.get(name) ?? []) {
          hit = findAsyncWaitInNode(expr, localFns, sameFileProps, false);
          if (hit) return;
        }
      }
    }
    ts.forEachChild(cur, walk);
  };

  if (ts.isArrowFunction(target) || ts.isFunctionExpression(target) || ts.isFunctionDeclaration(target)) {
    if (target.body) walk(target.body);
  } else {
    walk(target);
  }
  return hit;
}

function findLocalAsyncHandlerMark(site: ConfirmSite): string | null {
  const handlerAttrName = site.element === "ConfirmDialog" ? "onConfirm" : "onClick";
  const attr = findJsxAttribute(site.node, handlerAttrName)
    ?? (site.element === "ConfirmDialog" ? findJsxAttribute(site.node, "onSubmit") : undefined);
  if (!attr) return null;
  const expr = jsxAttributeExpression(attr);
  if (!expr) return null;
  const localFns = collectLocalFunctions(site.ast);
  const sameFileProps = collectSameFilePropExprs(site.ast);
  return findAsyncWaitInNode(expr, localFns, sameFileProps, true);
}

export function evaluateUx01ConfirmGuard(
  sources: SourceMap,
  register: readonly Ux01ConfirmEntry[],
  readTestFile: (relPath: string) => string | null = (rel) => {
    const full = path.join(UI_ROOT, rel);
    return fs.existsSync(full) ? fs.readFileSync(full, "utf8") : null;
  },
): string[] {
  const { sites, asts } = scanConfirmSites(sources);
  const bindingsByFile = new Map<string, Map<string, ts.Expression[]>>();
  for (const [file, ast] of asts) {
    bindingsByFile.set(file, collectBindings(ast));
  }
  const propSites = collectPropPassSites(asts);

  const errors: string[] = [];
  const registered = new Map<string, Ux01ConfirmEntry>();
  const usedStepsAsideTests = new Map<string, string>();
  const testAstCache = new Map<string, ts.SourceFile | null>();

  for (const entry of register) {
    const key = siteKey(entry);
    if (registered.has(key)) {
      errors.push(`duplicate register entry: ${key}`);
      continue;
    }
    registered.set(key, entry);

    if (entry.kind === "shows-answer" && (!entry.reason || !entry.reason.trim())) {
      errors.push(`shows-answer entry lacks reason: ${key}`);
    }
    if (entry.kind === "to-repair" && (!entry.rule || !VALID_REPAIR_RULES.has(entry.rule))) {
      errors.push(`to-repair entry lacks valid rule (LC-124|LC-125|LC-128): ${key}`);
    }
    if (entry.kind === "steps-aside") {
      if (!entry.owner || !entry.owner.trim()) {
        errors.push(`steps-aside entry lacks owner: ${key}`);
      } else if (entry.owner === entry.component && componentReceivesConfirmProp(asts.get(entry.file), entry.component)) {
        errors.push(`steps-aside owner "${entry.owner}" only receives confirmation callback prop: ${key}`);
      }
      if (!entry.test || !entry.testFile) {
        errors.push(`steps-aside entry lacks test/testFile: ${key}`);
      } else {
        const prevOwner = usedStepsAsideTests.get(entry.test);
        if (prevOwner) {
          errors.push(`duplicate steps-aside test "${entry.test}" used by ${prevOwner} and ${key}`);
        } else {
          usedStepsAsideTests.set(entry.test, key);
        }
        let testAst = testAstCache.get(entry.testFile);
        if (testAst === undefined) {
          const testContent = readTestFile(entry.testFile);
          testAst = testContent === null ? null : parseTsx(entry.testFile, testContent);
          testAstCache.set(entry.testFile, testAst);
        }
        if (testAst === null) {
          errors.push(`steps-aside test file missing (${entry.testFile}): ${key}`);
        } else {
          if (!fileImportsStepsAside(testAst)) {
            errors.push(`steps-aside test file ${entry.testFile} does not import helpers/stepsAside: ${key}`);
          }
          const { found, callsHelper, body } = findActiveStepsAsideTest(testAst, entry.test);
          if (!found) {
            errors.push(`steps-aside test "${entry.test}" not found (or skipped/todo/only) in ${entry.testFile}: ${key}`);
          } else if (!callsHelper) {
            errors.push(`steps-aside test "${entry.test}" in ${entry.testFile} does not call expectStepsAside: ${key}`);
          } else if (entry.owner && entry.owner.trim() && body) {
            const localOwner = findOwnerImportFromSrc(testAst, entry.owner);
            if (!localOwner) {
              errors.push(`steps-aside test file ${entry.testFile} does not import owner "${entry.owner}" from src/: ${key}`);
            } else {
              const localFns = collectLocalFunctions(testAst);
              if (!nodeUsesIdentifier(body, localOwner, localFns, new Set())) {
                errors.push(`steps-aside test "${entry.test}" in ${entry.testFile} does not use owner "${entry.owner}": ${key}`);
              }
            }
          }
        }
      }
    }
  }

  const detectedKeys = new Set<string>();
  for (const site of sites) {
    const key = siteKey(site);
    detectedKeys.add(key);
    const entry = registered.get(key);
    if (!entry) {
      errors.push(`unregistered confirm surface: ${key} (line ${site.line})`);
      continue;
    }
    // G2: only shows-answer (and temporary to-repair) may carry waiting marks.
    if (entry.kind === "local" || entry.kind === "steps-aside") {
      const marks = new Set<string>(findWaitingMarksOnElement(site.node, site.file, bindingsByFile, propSites));
      if (site.enclosingDialog && site.enclosingDialog !== site.node) {
        for (const mark of findWaitingMarksOnElement(site.enclosingDialog, site.file, bindingsByFile, propSites)) {
          marks.add(`dialog:${mark}`);
        }
      }
      if (marks.size > 0) {
        errors.push(`waiting mark on ${entry.kind} surface ${key}: ${[...marks].sort().join(", ")}`);
      }
    }
    // GT-5: a local entry whose handler awaits a port is not local.
    if (entry.kind === "local") {
      const asyncMark = findLocalAsyncHandlerMark(site);
      if (asyncMark) {
        errors.push(`async handler on local surface ${key}: ${asyncMark}`);
      }
    }
  }

  for (const key of registered.keys()) {
    if (!detectedKeys.has(key)) {
      errors.push(`stale register entry (gone from code): ${key}`);
    }
  }

  return errors.sort();
}

describe("ux01_no_waiting_surface", () => {
  it("g1_g2_seeded_violations_fail_for_each_kind", () => {
    const sample: SourceMap = new Map([
      ["features/demo/Unreg.tsx", 'export function Unreg() { return <Button data-dialog-confirm onClick={() => {}}>ok</Button>; }'],
      ["features/demo/Steps.tsx", 'export function Steps() { return <Dialog open onClose={() => {}}><Button data-dialog-confirm pending={saving}>ok</Button></Dialog>; }'],
      ["features/demo/Renamed.tsx", 'export function Renamed({ controller }: { controller: { submitting: boolean } }) { const wait = controller.submitting; return <Button data-dialog-confirm disabled={wait}>ok</Button>; }'],
      ["features/demo/PropChild.tsx", 'export function PropChild({ blocked }: { blocked: boolean }) { return <Button data-dialog-confirm disabled={blocked}>ok</Button>; }'],
      ["features/demo/PropParent.tsx", 'export function PropParent({ isBusy }: { isBusy: boolean }) { return <PropChild blocked={isBusy} />; }'],
      ["features/demo/FooterVar.tsx", 'export function FooterVar({ busy }: { busy: boolean }) { const footer = <Button data-dialog-confirm pending={busy}>ok</Button>; return <Dialog open footer={footer} onClose={() => {}} />; }'],
      ["features/demo/Mask.tsx", 'export function Mask({ busy }: { busy: boolean }) { return <Dialog open dismissOnMask={!busy} onClose={() => {}}><Button data-dialog-confirm>ok</Button></Dialog>; }'],
    ]);
    const register: Ux01ConfirmEntry[] = [
      { file: "features/demo/Steps.tsx", component: "Steps", element: "data-dialog-confirm", index: 1, kind: "steps-aside", owner: "Steps", test: "missing_test", testFile: "tests/unit/missing.test.tsx" },
      { file: "features/demo/Renamed.tsx", component: "Renamed", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/PropChild.tsx", component: "PropChild", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/FooterVar.tsx", component: "FooterVar", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/Mask.tsx", component: "Mask", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/Gone.tsx", component: "Gone", element: "ConfirmDialog", index: 1, kind: "local" },
      { file: "features/demo/Renamed.tsx", component: "Renamed", element: "data-dialog-confirm", index: 1, kind: "local" },
    ];
    const errors = evaluateUx01ConfirmGuard(sample, register, () => null);
    expect(errors).toEqual(expect.arrayContaining([
      expect.stringContaining("unregistered confirm surface: features/demo/Unreg.tsx#Unreg#data-dialog-confirm#1"),
      expect.stringContaining("duplicate register entry: features/demo/Renamed.tsx#Renamed#data-dialog-confirm#1"),
      expect.stringContaining("stale register entry (gone from code): features/demo/Gone.tsx#Gone#ConfirmDialog#1"),
      expect.stringContaining("steps-aside test file missing"),
      expect.stringContaining("waiting mark on steps-aside surface features/demo/Steps.tsx#Steps#data-dialog-confirm#1: pending"),
      expect.stringContaining("waiting mark on local surface features/demo/Renamed.tsx#Renamed#data-dialog-confirm#1: disabled(waiting)"),
      expect.stringContaining("waiting mark on local surface features/demo/PropChild.tsx#PropChild#data-dialog-confirm#1: disabled(waiting)"),
      expect.stringContaining("waiting mark on local surface features/demo/FooterVar.tsx#FooterVar#data-dialog-confirm#1: pending"),
      expect.stringContaining("waiting mark on local surface features/demo/Mask.tsx#Mask#data-dialog-confirm#1: dialog:dismissOnMask={!...}"),
    ]));
  });

  it("gt2_gt5_seeded_violations_for_test_ast_and_local_async_handlers", () => {
    const fakeTestFile = [
      'import { expectStepsAside } from "./helpers/stepsAside";',
      "it." + 'skip("skipped_proof", async () => { await expectStepsAside({} as never); });',
      "it." + 'todo("todo_proof");',
      "it." + 'only("only_proof", async () => { await expectStepsAside({} as never); });',
      'it("empty_proof", () => { const s = "expectStepsAside()"; void s; });',
      'it("real_proof", async () => { await expectStepsAside({} as never); });',
    ].join("\n");
    const sample: SourceMap = new Map([
      ["features/demo/A.tsx", 'export function A() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/B.tsx", 'export function B() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/Skip.tsx", 'export function Skip() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/Todo.tsx", 'export function Todo() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/Only.tsx", 'export function Only() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/Empty.tsx", 'export function Empty() { return <ConfirmDialog open onConfirm={() => {}} onClose={() => {}} />; }'],
      ["features/demo/AsyncLocal.tsx", 'export function AsyncLocal() { return <Button data-dialog-confirm onClick={async () => {}}>ok</Button>; }'],
      ["features/demo/ThenLocal.tsx", 'export function ThenLocal({ p }: { p: Promise<void> }) { return <Button data-dialog-confirm onClick={() => { void p.then(() => {}); }}>ok</Button>; }'],
      ["features/demo/HelperLocal.tsx", 'export function HelperLocal({ p }: { p: Promise<void> }) { async function go() { await p; } return <Button data-dialog-confirm onClick={() => { void go(); }}>ok</Button>; }'],
      ["features/demo/PropAsync.tsx", 'function Inner({ onConfirm }: { onConfirm: () => void }) { return <ConfirmDialog open onConfirm={onConfirm} onClose={() => {}} />; } export function Outer() { return <Inner onConfirm={async () => {}} />; }'],
    ]);
    const register: Ux01ConfirmEntry[] = [
      { file: "features/demo/A.tsx", component: "A", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "A", test: "real_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/B.tsx", component: "B", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "B", test: "real_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/Skip.tsx", component: "Skip", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "Skip", test: "skipped_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/Todo.tsx", component: "Todo", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "Todo", test: "todo_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/Only.tsx", component: "Only", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "Only", test: "only_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/Empty.tsx", component: "Empty", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "Empty", test: "empty_proof", testFile: "tests/unit/fake.test.tsx" },
      { file: "features/demo/AsyncLocal.tsx", component: "AsyncLocal", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/ThenLocal.tsx", component: "ThenLocal", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/HelperLocal.tsx", component: "HelperLocal", element: "data-dialog-confirm", index: 1, kind: "local" },
      { file: "features/demo/PropAsync.tsx", component: "Inner", element: "ConfirmDialog", index: 1, kind: "local" },
    ];
    const errors = evaluateUx01ConfirmGuard(sample, register, () => fakeTestFile);
    expect(errors).toEqual(expect.arrayContaining([
      expect.stringContaining('duplicate steps-aside test "real_proof"'),
      expect.stringContaining('steps-aside test "skipped_proof" not found (or skipped/todo/only)'),
      expect.stringContaining('steps-aside test "todo_proof" not found (or skipped/todo/only)'),
      expect.stringContaining('steps-aside test "only_proof" not found (or skipped/todo/only)'),
      expect.stringContaining('steps-aside test "empty_proof" in tests/unit/fake.test.tsx does not call expectStepsAside'),
      expect.stringContaining("async handler on local surface features/demo/AsyncLocal.tsx#AsyncLocal#data-dialog-confirm#1: async"),
      expect.stringContaining("async handler on local surface features/demo/ThenLocal.tsx#ThenLocal#data-dialog-confirm#1: .then("),
      expect.stringContaining("async handler on local surface features/demo/HelperLocal.tsx#HelperLocal#data-dialog-confirm#1: async"),
      expect.stringContaining("async handler on local surface features/demo/PropAsync.tsx#Inner#ConfirmDialog#1: async"),
    ]));
  });

  it("ot2_seeded_violations_for_steps_aside_owner_checks", () => {
    const fakeTestFile = [
      'import { expectStepsAside } from "./helpers/stepsAside";',
      'import { UsedOwner, UnusedOwner, OtherTestOwner } from "../../src/features/demo/owners";',
      'function helper() { return UsedOwner; }',
      'it("missing_owner_proof", async () => { await expectStepsAside({} as never); });',
      'it("not_imported_proof", async () => { await expectStepsAside({} as never); });',
      'it("unused_owner_proof", async () => { await expectStepsAside({} as never); });',
      'it("other_test_proof", async () => { await expectStepsAside({} as never); });',
      'it("other_test_uses_it", () => { void OtherTestOwner; });',
      'it("prop_dialog_proof", async () => { void UsedOwner; await expectStepsAside({} as never); });',
      'it("helper_owner_proof", async () => { void helper(); await expectStepsAside({} as never); });',
    ].join("\n");
    const sample: SourceMap = new Map([
      ["features/demo/M.tsx", 'export function M() { return <ConfirmDialog open onClose={() => {}} />; }'],
      ["features/demo/N.tsx", 'export function N() { return <ConfirmDialog open onClose={() => {}} />; }'],
      ["features/demo/U.tsx", 'export function U() { return <ConfirmDialog open onClose={() => {}} />; }'],
      ["features/demo/O.tsx", 'export function O() { return <ConfirmDialog open onClose={() => {}} />; }'],
      ["features/demo/P.tsx", 'export function P({ onConfirm }: { onConfirm: () => void }) { return <ConfirmDialog open onConfirm={onConfirm} onClose={() => {}} />; }'],
      ["features/demo/H.tsx", 'export function H() { return <ConfirmDialog open onClose={() => {}} />; }'],
    ]);
    const register: Ux01ConfirmEntry[] = [
      { file: "features/demo/M.tsx", component: "M", element: "ConfirmDialog", index: 1, kind: "steps-aside", test: "missing_owner_proof", testFile: "tests/unit/owners.test.tsx" },
      { file: "features/demo/N.tsx", component: "N", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "MissingImport", test: "not_imported_proof", testFile: "tests/unit/owners.test.tsx" },
      { file: "features/demo/U.tsx", component: "U", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "UnusedOwner", test: "unused_owner_proof", testFile: "tests/unit/owners.test.tsx" },
      { file: "features/demo/O.tsx", component: "O", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "OtherTestOwner", test: "other_test_proof", testFile: "tests/unit/owners.test.tsx" },
      { file: "features/demo/P.tsx", component: "P", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "P", test: "prop_dialog_proof", testFile: "tests/unit/owners.test.tsx" },
      { file: "features/demo/H.tsx", component: "H", element: "ConfirmDialog", index: 1, kind: "steps-aside", owner: "UsedOwner", test: "helper_owner_proof", testFile: "tests/unit/owners.test.tsx" },
    ];
    const errors = evaluateUx01ConfirmGuard(sample, register, () => fakeTestFile);
    expect(errors).toEqual(expect.arrayContaining([
      expect.stringContaining("steps-aside entry lacks owner: features/demo/M.tsx#M#ConfirmDialog#1"),
      expect.stringContaining('steps-aside test file tests/unit/owners.test.tsx does not import owner "MissingImport" from src/'),
      expect.stringContaining('steps-aside test "unused_owner_proof" in tests/unit/owners.test.tsx does not use owner "UnusedOwner"'),
      expect.stringContaining('steps-aside test "other_test_proof" in tests/unit/owners.test.tsx does not use owner "OtherTestOwner"'),
      expect.stringContaining('steps-aside owner "P" only receives confirmation callback prop: features/demo/P.tsx#P#ConfirmDialog#1'),
    ]));
    expect(errors.some((e) => e.includes("helper_owner_proof"))).toBe(false);
  });

  it("g1_g2_stock_tree_matches_register_with_no_waiting_marks", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
    expect(evaluateUx01ConfirmGuard(sources, UX01_CONFIRM_REGISTER)).toEqual([]);
  });
});
