import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles } from "./guard-helpers";
import { findJsxAttribute, jsxAttributeExpression, parseTsx } from "./tsx-guard-helpers";

// KBD-2 (live-check round 015): the shared Dialog finds its confirming action by `data-dialog-confirm`.
// With the mark it opens on the field or on that button and never on ✕ or 取消, and Enter means yes.
// So every primary button at the foot of a dialog carries the mark, and a dialog without any mark
// is one of the few that have nothing to confirm.

/** Dialogs that only inform, or whose actions are of equal rank. */
const NOTHING_TO_CONFIRM = new Set([
  "features/account/AccountDialog.tsx",
  "features/files/DriveDetails.tsx",
  "features/library/components/LibraryManageDialog.tsx",
  "features/settings/SettingsModal.tsx",
]);

const CONFIRMING_VARIANTS = new Set(["primary"]);

function literalAttribute(node: ts.JsxOpeningLikeElement, name: string): string | undefined {
  const attribute = findJsxAttribute(node, name);
  const expression = attribute && jsxAttributeExpression(attribute);
  return expression && ts.isStringLiteralLike(expression) ? expression.text : undefined;
}

export function findUnmarkedDialogs(file: string, source: string): string[] {
  const ast = parseTsx(file, source);
  const violations: string[] = [];
  let dialogs = 0;
  let marks = 0;

  const visit = (node: ts.Node, atFoot: boolean): void => {
    let foot = atFoot;
    if (ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = ts.isJsxElement(node) ? node.openingElement : node;
      const name = tag.tagName.getText(ast);
      if (name === "Dialog") dialogs += 1;
      if (name === "ConfirmDialog") marks += 1;
      if (name === "footer" || /\bmp-(?:dialog-footer|clipboard-dialog-actions)\b/.test(literalAttribute(tag, "className") ?? "")) foot = true;
      const marked = Boolean(findJsxAttribute(tag, "data-dialog-confirm"));
      if (marked) marks += 1;
      if (foot && name === "Button" && !marked && CONFIRMING_VARIANTS.has(literalAttribute(tag, "variant") ?? "")) {
        const line = ast.getLineAndCharacterOfPosition(tag.getStart(ast)).line + 1;
        violations.push(`${file}:${line} primary button at the foot of a dialog without data-dialog-confirm`);
      }
      if (marked && (findJsxAttribute(tag, "data-dialog-cancel") || literalAttribute(tag, "className")?.includes("mp-detail-close"))) {
        violations.push(`${file} marks 取消 or ✕ as the confirming button`);
      }
    }
    if (ts.isJsxAttribute(node) && node.name.getText(ast) === "footer") foot = true;
    ts.forEachChild(node, (child) => visit(child, foot));
  };
  visit(ast, false);

  if (dialogs === 0 && marks === 0) return [];
  if (dialogs > 0 && marks === 0 && !NOTHING_TO_CONFIRM.has(file)) violations.push(`${file} renders a Dialog that names no confirming button`);
  if (marks > 0 && NOTHING_TO_CONFIRM.has(file)) violations.push(`${file} confirms something: take it off NOTHING_TO_CONFIRM`);
  return dialogs > 0 || marks > 0 ? violations : [];
}

// Q1 (review U7-1): the dialog takes every Enter it sees as its own yes, so a field that uses Enter
// itself has to prevent the default in that very branch. A component cannot know whether it stands
// below a dialog; therefore the rule holds for every field.
const FIELD_TAGS = new Set(["FormField", "Input", "input", "textarea"]);

const isEnter = (node: ts.Expression) => ts.isStringLiteralLike(node) && node.text === "Enter";

/** `yes`: the test holds for Enter; `no`: it holds for every other key; null: no test for Enter. */
function enterTest(node: ts.Node): "yes" | "no" | null {
  if (ts.isBinaryExpression(node) && (isEnter(node.left) || isEnter(node.right))) {
    const operator = node.operatorToken.kind;
    if (operator === ts.SyntaxKind.EqualsEqualsEqualsToken || operator === ts.SyntaxKind.EqualsEqualsToken) return "yes";
    return operator === ts.SyntaxKind.ExclamationEqualsEqualsToken || operator === ts.SyntaxKind.ExclamationEqualsToken ? "no" : null;
  }
  if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression) && node.expression.name.text === "includes"
    && ts.isArrayLiteralExpression(node.expression.expression) && node.expression.expression.elements.some(isEnter)) return "yes";
  return ts.isCaseClause(node) && isEnter(node.expression) ? "yes" : null;
}

/** The code that runs for Enter behind the test at `node`. */
function enterBranch(node: ts.Node, holds: boolean): readonly ts.Node[] {
  if (ts.isCaseClause(node)) return node.statements;
  let child = node;
  let parent = node.parent;
  while (ts.isBinaryExpression(parent) || ts.isParenthesizedExpression(parent)) {
    // `key === "Enter" && run()`: what follows the test is the branch, unless an if or ?: asks for the whole.
    if (ts.isBinaryExpression(parent) && parent.left === child && ts.isExpressionStatement(parent.parent)) return [parent.right];
    child = parent;
    parent = parent.parent;
  }
  if (ts.isConditionalExpression(parent) && parent.condition === child) return [holds ? parent.whenTrue : parent.whenFalse];
  if (ts.isIfStatement(parent) && parent.expression === child) {
    if (holds) return [parent.thenStatement];
    const block = parent.parent;
    return [...(parent.elseStatement ? [parent.elseStatement] : []), ...(ts.isBlock(block) ? block.statements.slice(block.statements.indexOf(parent) + 1) : [])];
  }
  return [parent];
}

function preventsDefault(node: ts.Node): boolean {
  if (ts.isCallExpression(node) && ts.isPropertyAccessExpression(node.expression) && node.expression.name.text === "preventDefault") return true;
  return Boolean(ts.forEachChild(node, (child) => preventsDefault(child) || undefined));
}

/** The function behind `onKeyDown`, written in place or declared in the same file. */
function handlerBody(ast: ts.SourceFile, handler: ts.Expression): ts.Node | undefined {
  if (ts.isArrowFunction(handler) || ts.isFunctionExpression(handler)) return handler.body;
  if (!ts.isIdentifier(handler)) return undefined;
  const find = (node: ts.Node): ts.Node | undefined => {
    if (ts.isFunctionDeclaration(node) && node.name?.text === handler.text) return node.body;
    if (ts.isVariableDeclaration(node) && node.name.getText(ast) === handler.text) return node.initializer;
    return ts.forEachChild(node, find);
  };
  return find(ast);
}

export function findLeakedEnters(file: string, source: string): string[] {
  const ast = parseTsx(file, source);
  const violations: string[] = [];
  const at = (node: ts.Node) => `${file}:${ast.getLineAndCharacterOfPosition(node.getStart(ast)).line + 1}`;
  const visit = (node: ts.Node): void => {
    if ((ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) && FIELD_TAGS.has(node.tagName.getText(ast))) {
      const attribute = findJsxAttribute(node, "onKeyDown");
      const handler = attribute && jsxAttributeExpression(attribute);
      const body = handler && handlerBody(ast, handler);
      if (handler && !body) violations.push(`${at(node)} the onKeyDown of a field is not readable here`);
      const read = (inner: ts.Node): void => {
        const test = enterTest(inner);
        if (test && !enterBranch(inner, test === "yes").some(preventsDefault)) violations.push(`${at(inner)} a field uses Enter without preventDefault`);
        ts.forEachChild(inner, read);
      };
      if (body) read(body);
    }
    ts.forEachChild(node, visit);
  };
  visit(ast);
  return violations;
}

describe("KBD-2 dialog confirm guard", () => {
  it("kbd2_flags_a_field_that_leaks_its_enter", () => {
    const field = (body: string, tag = "Input") => findLeakedEnters("features/a.tsx", `export const F = () => <${tag} onKeyDown={(event) => ${body}} />;`);
    for (const tag of FIELD_TAGS) expect(field('{ if (event.key === "Enter") commit(); }', tag), tag).toHaveLength(1);
    // The preventDefault of another branch does not count.
    expect(field('{ if (event.key === "Enter") commit(); else if (event.key === "Escape") { event.preventDefault(); } }')).toHaveLength(1);
    expect(field('{ if (event.key === "Enter" && name.trim()) commit(); }')).toHaveLength(1);
    expect(field('{ event.key === "Enter" && commit(); }')).toHaveLength(1);
    expect(field('{ if (event.key !== "Enter") return; commit(); }')).toHaveLength(1);
    expect(field('{ switch (event.key) { case "Enter": commit(); break; case "Escape": event.preventDefault(); } }')).toHaveLength(1);
    expect(field('{ if (["Enter", "Tab"].includes(event.key)) commit(); }')).toHaveLength(1);
    const named = (body: string) => findLeakedEnters("features/a.tsx", `const keys = (event) => ${body}; export const F = () => <Input onKeyDown={keys} />;`);
    expect(named('{ if (event.key === "Enter") commit(); }')).toHaveLength(1);
    expect(findLeakedEnters("features/a.tsx", "export const F = ({ keys }) => <Input onKeyDown={keys} />;")).toHaveLength(1);

    expect(field('{ if (event.key === "Enter") { event.preventDefault(); commit(); } }')).toEqual([]);
    expect(field('{ if (event.key === "Enter" && !busy) { event.preventDefault(); commit(); } }')).toEqual([]);
    expect(field('{ if (event.key !== "Enter" || busy) return; event.preventDefault(); commit(); }')).toEqual([]);
    expect(field('{ switch (event.key) { case "Enter": event.preventDefault(); commit(); } }')).toEqual([]);
    expect(field('{ if (event.key === "Escape") close(); }')).toEqual([]);
    expect(named('{ if (event.key === "Enter") { event.preventDefault(); commit(); } }')).toEqual([]);
    expect(findLeakedEnters("features/a.tsx", 'export const F = () => <li onKeyDown={(event) => { if (event.key === "Enter") open(); }} />;')).toEqual([]);
  });

  it("kbd2_every_field_keeps_the_enter_it_uses", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
    expect([...sources].flatMap(([file, source]) => findLeakedEnters(file, source))).toEqual([]);
  });

  it("kbd2_flags_unmarked_dialogs", () => {
    const dialog = (foot: string) => `export const D = () => <Dialog open onClose={close}>${foot}</Dialog>;`;
    expect(findUnmarkedDialogs("features/a.tsx", dialog('<footer><Button variant="primary">好</Button></footer>'))).toHaveLength(2);
    expect(findUnmarkedDialogs("features/a.tsx", dialog('<footer><Button variant="primary" data-dialog-confirm>好</Button></footer>'))).toEqual([]);
    expect(findUnmarkedDialogs("features/a.tsx", 'export const D = () => <Dialog footer={<><Button variant="primary">好</Button></>} />;')).toHaveLength(2);
    expect(findUnmarkedDialogs("features/a.tsx", dialog("<p>text</p>"))).toHaveLength(1);
    expect(findUnmarkedDialogs("features/a.tsx", dialog("<footer><Button data-dialog-cancel data-dialog-confirm>取消</Button></footer>"))).toHaveLength(1);
    expect(findUnmarkedDialogs("features/account/AccountDialog.tsx", dialog("<p>text</p>"))).toEqual([]);
  });

  it("kbd2_every_dialog_names_its_confirming_button", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
    expect([...sources].flatMap(([file, source]) => findUnmarkedDialogs(file, source))).toEqual([]);
    expect([...NOTHING_TO_CONFIRM].filter((file) => !sources.has(file))).toEqual([]);
  });
});
