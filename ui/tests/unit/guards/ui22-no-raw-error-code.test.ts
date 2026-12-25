import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

const RESOLVED_ERROR = /(?:resolveMessage|errorText|errorKey|shareError)\s*\(/;

/** JSX text expressions that render an errorCode/lastError value directly (attributes are allowed). */
export function findRawErrorText(source: string): string[] {
  const file = ts.createSourceFile("sample.tsx", source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
  const lines = source.split(/\r?\n/);
  const hits: string[] = [];
  const visit = (node: ts.Node) => {
    if (ts.isJsxExpression(node) && node.expression) {
      const parent = node.parent;
      const isChildText = ts.isJsxElement(parent) || ts.isJsxFragment(parent);
      const text = node.expression.getText(file);
      if (isChildText && /\b(?:errorCode|lastError)\b/.test(text) && !RESOLVED_ERROR.test(text)) {
        const line = file.getLineAndCharacterOfPosition(node.getStart(file)).line;
        hits.push((lines[line] ?? "").trim());
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
  return hits;
}

describe("UI-22 no raw error code rendered as text", () => {
  it("flags an errorCode or lastError JSX text expression but not an attribute", () => {
    expect(findRawErrorText('<span>{task.errorCode}</span>')).toEqual(["<span>{task.errorCode}</span>"]);
    expect(findRawErrorText('<span>{status.lastError ?? "x"}</span>')).toEqual(['<span>{status.lastError ?? "x"}</span>']);
    expect(findRawErrorText('<X errorCode={task.errorCode} />')).toEqual([]);
    expect(findRawErrorText('<span>{resolveMessage(code)}</span>')).toEqual([]);
    expect(findRawErrorText('<span>{resolveMessage(task.errorCode)}</span>')).toEqual([]);
    expect(findRawErrorText('<span>{labels.errorText(task.errorCode)}</span>')).toEqual([]);
  });

  it("no tsx file renders a raw errorCode or lastError", () => {
    const files = walkFiles(SRC_ROOT, [".tsx"]);
    const hits = files.flatMap((rel) => {
      const source = fs.readFileSync(path.join(SRC_ROOT, rel), "utf8");
      return findRawErrorText(source).map((line) => `${rel}: ${line}`);
    });
    expect(hits).toEqual([]);
  });
});
