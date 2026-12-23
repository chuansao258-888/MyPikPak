import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  loadJsonArrayDir,
  normalizeSnippet,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SiteAllowlistEntry,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";
import { parseTsx, unwrapExpression } from "./tsx-guard-helpers";

// UIF-R34 (user 2026-12-24 「你这个同名文件夹的提示太差了，应该在卡片的时候就提示」):
// a card submit whose try block awaits and then closes the card must keep failures in the
// card: the catch sets an inline error (directly or through a function in the same file).
// A page reporter may appear in that catch only inside an `if` branch (changed session or
// a target that no longer exists). Allowlist is shrink-only and empty after NAM-7.

export const R34_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r34-inline-hint");

const INLINE_SETTER = /^set\w*(Error|Failure|Failed|Message|Notice)$/;
const PAGE_REPORTER = /^(handleWriteError|showError|showToast|publishError)$/;
const CLOSE_CALL = /^(onClose|close|closeDialog)$/;
const CARD_SETTER = /^set\w*(Dialog|Draft|Open|Editing|Request)$/;

export interface InlineHintViolation extends SiteViolation {
  line: number;
  reasons: string[];
}

function calleeName(call: ts.CallExpression): string | null {
  const target = unwrapExpression(call.expression);
  if (ts.isIdentifier(target)) return target.text;
  if (ts.isPropertyAccessExpression(target) && ts.isIdentifier(target.name)) return target.name.text;
  return null;
}

function isFalseOrNull(expression: ts.Expression | undefined): boolean {
  if (!expression) return false;
  const value = unwrapExpression(expression);
  return value.kind === ts.SyntaxKind.NullKeyword || value.kind === ts.SyntaxKind.FalseKeyword;
}

function isCardClose(call: ts.CallExpression): boolean {
  const name = calleeName(call);
  if (!name) return false;
  if (CLOSE_CALL.test(name)) return true;
  return CARD_SETTER.test(name) && isFalseOrNull(call.arguments[0]);
}

/** Visit the try block without descending into nested functions/callbacks. */
function walkOwn(root: ts.Node, visit: (node: ts.Node) => void): void {
  const step = (node: ts.Node) => {
    if (node !== root && ts.isFunctionLike(node)) return;
    visit(node);
    ts.forEachChild(node, step);
  };
  step(root);
}

function functionBodyNode(node: ts.Node): ts.Node | null {
  if (ts.isFunctionDeclaration(node) || ts.isFunctionExpression(node) || ts.isArrowFunction(node)) return node;
  if (ts.isCallExpression(node)) {
    const name = calleeName(node);
    if ((name === "useCallback" || name === "useMemo") && node.arguments[0]) {
      return functionBodyNode(unwrapExpression(node.arguments[0]));
    }
  }
  return null;
}

function collectLocalFunctions(sourceFile: ts.SourceFile): Map<string, ts.Node[]> {
  const helpers = new Map<string, ts.Node[]>();
  const add = (name: string, body: ts.Node) => {
    const list = helpers.get(name) ?? [];
    list.push(body);
    helpers.set(name, list);
  };
  const visit = (node: ts.Node) => {
    if (ts.isFunctionDeclaration(node) && node.name) add(node.name.text, node);
    else if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) {
      const body = functionBodyNode(node.initializer);
      if (body) add(node.name.text, body);
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return helpers;
}

function analyzeCatch(
  catchClause: ts.CatchClause,
  helpers: Map<string, ts.Node[]>,
): { inline: boolean; bareReporters: string[] } {
  let inline = false;
  const bare = new Set<string>();
  const visitedHelpers = new Set<ts.Node>();
  const visit = (node: ts.Node, insideIf: boolean, stack: Set<ts.Node>) => {
    if (ts.isCallExpression(node)) {
      const name = calleeName(node);
      if (name) {
        if (INLINE_SETTER.test(name)) inline = true;
        else if (PAGE_REPORTER.test(name)) {
          if (!insideIf) bare.add(name);
        } else {
          for (const helper of helpers.get(name) ?? []) {
            if (stack.has(helper) || visitedHelpers.has(helper)) continue;
            stack.add(helper);
            inspectHelper(helper, stack);
            stack.delete(helper);
          }
        }
      }
    }
    if (ts.isIfStatement(node)) {
      visit(node.expression, insideIf, stack);
      visit(node.thenStatement, true, stack);
      if (node.elseStatement) visit(node.elseStatement, insideIf, stack);
      return;
    }
    ts.forEachChild(node, (child) => visit(child, insideIf, stack));
  };
  const inspectHelper = (helper: ts.Node, stack: Set<ts.Node>) => {
    visitedHelpers.add(helper);
    visit(helper, false, stack);
  };
  visit(catchClause.block, false, new Set());
  return { inline, bareReporters: [...bare].sort() };
}

export function findR34Violations(sources: SourceMap): InlineHintViolation[] {
  const violations: InlineHintViolation[] = [];
  for (const [file, source] of sources) {
    const sourceFile = parseTsx(file, source);
    const helpers = collectLocalFunctions(sourceFile);
    const visit = (node: ts.Node) => {
      if (ts.isTryStatement(node)) {
        let firstAwait = -1;
        const closes: ts.CallExpression[] = [];
        walkOwn(node.tryBlock, (child) => {
          if (ts.isAwaitExpression(child)) {
            const start = child.getStart(sourceFile);
            if (firstAwait < 0 || start < firstAwait) firstAwait = start;
          }
          if (ts.isCallExpression(child) && isCardClose(child)) closes.push(child);
        });
        const close = firstAwait >= 0
          ? closes.find((call) => call.getStart(sourceFile) > firstAwait) ?? null
          : null;
        if (close) {
          const reasons: string[] = [];
          if (!node.catchClause) {
            reasons.push("NO_CATCH");
          } else {
            const analyzed = analyzeCatch(node.catchClause, helpers);
            if (!analyzed.inline) reasons.push("NO_INLINE");
            for (const reporter of analyzed.bareReporters) reasons.push(`PAGE:${reporter}`);
          }
          if (reasons.length > 0) {
            const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
            violations.push({
              file,
              snippet: normalizeSnippet(close.getText(sourceFile)),
              line,
              reasons,
            });
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return violations.sort((left, right) => `${left.file}|${left.line}`.localeCompare(`${right.file}|${right.line}`));
}

export function stockR34Violations(): InlineHintViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]).filter((file) => !file.split("/").includes("generated"));
  return findR34Violations(readSources(SRC_ROOT, files));
}

function asSiteViolations(violations: readonly InlineHintViolation[]): SiteViolation[] {
  return violations.map(({ file, snippet, line }) => ({ file, snippet, line }));
}

describe("r34_inline_hint_guard", () => {
  it("r34_seeded_card_submit_without_inline_catch_fails_and_good_samples_pass", () => {
    const sources: SourceMap = new Map([
      ["features/demo/badNoCatch.ts", [
        "async function submit() {",
        "  try {",
        "    await save();",
        "    onClose();",
        "  } finally { setBusy(false); }",
        "}",
      ].join("\n")],
      ["features/demo/badPageOnly.ts", [
        "async function submit() {",
        "  try {",
        "    await save();",
        "    setEditDialog(null);",
        "  } catch (error) {",
        "    showError(error);",
        "  }",
        "}",
      ].join("\n")],
      ["features/demo/badPageInElse.ts", [
        "async function submit() {",
        "  try {",
        "    await save();",
        "    setEditDraft(null);",
        "  } catch (error) {",
        "    if (error.code === 'session_changed') handleSessionChanged(error);",
        "    else handleWriteError(error);",
        "  }",
        "}",
      ].join("\n")],
      ["features/demo/goodInline.ts", [
        "async function submit() {",
        "  try {",
        "    await save();",
        "    onClose();",
        "  } catch (error) {",
        "    setSubmitError(message(error));",
        "  }",
        "}",
      ].join("\n")],
      ["features/demo/goodHelper.ts", [
        "const report = useCallback((error) => {",
        "  if (error.code === 'session_changed') handleSession();",
        "  else setUploadError(error);",
        "}, []);",
        "async function submit() {",
        "  try {",
        "    await save();",
        "    setUploadDraft(null);",
        "  } catch (error) {",
        "    report(error);",
        "  }",
        "}",
      ].join("\n")],
      ["features/demo/goodSessionBranch.ts", [
        "async function submit() {",
        "  try {",
        "    await save();",
        "    closeDialog();",
        "  } catch (error) {",
        "    setWriteError(message(error));",
        "    if (error.code === 'session_changed') handleWriteError(error);",
        "  }",
        "}",
      ].join("\n")],
    ]);
    const violations = findR34Violations(sources);
    expect(violations.map((item) => `${item.file}:${item.line}:${item.reasons.join(",")}`)).toEqual([
      "features/demo/badNoCatch.ts:2:NO_CATCH",
      "features/demo/badPageInElse.ts:2:NO_INLINE,PAGE:handleWriteError",
      "features/demo/badPageOnly.ts:2:NO_INLINE,PAGE:showError",
    ]);
    expect(violations.map((item) => item.snippet)).toEqual([
      "onClose()",
      "setEditDraft(null)",
      "setEditDialog(null)",
    ]);
  });

  it("r34_allowlist_matches_file_and_snippet_and_rejects_stale_entries", () => {
    const violation = { file: "features/demo/bad.ts", snippet: "onClose()", line: 4, reasons: ["NO_CATCH"] };
    const entry: SiteAllowlistEntry = { file: "features/demo/bad.ts", snippet: "onClose()", reason: "stock-freeze 2026-12-24" };
    expect(evaluateSiteAllowlist(asSiteViolations([violation]), [entry])).toEqual([]);
    expect(evaluateSiteAllowlist([], [entry])).toEqual([
      "stale allowlist entry features/demo/bad.ts: onClose()",
    ]);
    expect(evaluateSiteAllowlist(asSiteViolations([violation]), [])).toEqual([
      "new site features/demo/bad.ts: onClose()",
    ]);
  });

  it("r34_inline_hint_guard_passes_stock_tree_with_empty_allowlist", () => {
    const allowlist = loadJsonArrayDir<SiteAllowlistEntry>(R34_ALLOWLIST);
    expect(allowlist).toEqual([]);
    expect(evaluateSiteAllowlist(asSiteViolations(stockR34Violations()), allowlist)).toEqual([]);
  });
});
