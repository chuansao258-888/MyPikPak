import ts from "typescript";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, readSources, walkFiles } from "./guard-helpers";
import { findJsxAttribute, jsxAttributeExpression, parseTsx } from "./tsx-guard-helpers";

function isSearchField(node: ts.JsxOpeningLikeElement): boolean {
  const typeExpr = findJsxAttribute(node, "type") && jsxAttributeExpression(findJsxAttribute(node, "type")!);
  if (typeExpr && ts.isStringLiteralLike(typeExpr) && typeExpr.text === "search") return true;
  const classAttr = findJsxAttribute(node, "className");
  const classExpr = classAttr && jsxAttributeExpression(classAttr);
  if (classExpr && ts.isStringLiteralLike(classExpr) && /search/i.test(classExpr.text)) return true;
  return Boolean(findJsxAttribute(node, "readOnly"));
}

function findSingleFieldDialogGaps(file: string, source: string): string[] {
  const ast = parseTsx(file, source);
  const violations: string[] = [];

  function visit(node: ts.Node) {
    if (ts.isJsxElement(node) || ts.isJsxSelfClosingElement(node)) {
      const tag = ts.isJsxElement(node) ? node.openingElement : node;
      if (tag.tagName.getText(ast) === "Dialog") {
        const inputs: ts.JsxOpeningLikeElement[] = [];
        const collectInputs = (child: ts.Node) => {
          if (ts.isJsxElement(child) || ts.isJsxSelfClosingElement(child)) {
            const innerTag = ts.isJsxElement(child) ? child.openingElement : child;
            const name = innerTag.tagName.getText(ast);
            if ((name === "FormField" || name === "Input") && !isSearchField(innerTag)) {
              inputs.push(innerTag);
            }
          }
          ts.forEachChild(child, collectInputs);
        };
        if (ts.isJsxElement(node)) node.children.forEach(collectInputs);
        if (inputs.length === 1) {
          const field = inputs[0]!;
          const onEnter = findJsxAttribute(field, "onEnter");
          const onKeyDown = findJsxAttribute(field, "onKeyDown");
          const handlesEnter = Boolean(onEnter)
            || Boolean(onKeyDown && onKeyDown.getText(ast).includes("Enter"));
          if (!handlesEnter) {
            const line = ast.getLineAndCharacterOfPosition(field.getStart(ast)).line + 1;
            violations.push(`${file}:${line} <${field.tagName.getText(ast)}> inside <Dialog> lacks Enter submit handler`);
          }
        }
        return;
      }
    }
    ts.forEachChild(node, visit);
  }

  visit(ast);
  return violations;
}

describe("LC-29 single-field dialog Enter submit guard", () => {
  it("flags a single-field Dialog without Enter handling and accepts one with Enter handling", () => {
    expect(findSingleFieldDialogGaps("BadDialog.tsx", `
      export function BadDialog() {
        return <Dialog open onClose={() => {}}><FormField label="密码" value="" onChange={() => {}} /></Dialog>;
      }
    `)).toHaveLength(1);
    expect(findSingleFieldDialogGaps("GoodDialog.tsx", `
      export function GoodDialog() {
        return <Dialog open onClose={() => {}}><FormField label="密码" value="" onChange={() => {}} onEnter={() => {}} /></Dialog>;
      }
    `)).toEqual([]);
  });

  it("every single text-field Dialog in ui/src submits on Enter", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
    const violations = [...sources.entries()].flatMap(([file, source]) => findSingleFieldDialogGaps(file, source));
    expect(violations).toEqual([]);
  });
});
