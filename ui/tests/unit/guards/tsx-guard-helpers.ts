import ts from "typescript";

// Shared TypeScript AST helpers for the TSX guards (raw-controls, r31-scrim-markup,
// r17-feedback role scan, r21/r29 inline style scan, styles-ownership). Pure over
// source strings so self-tests can feed synthetic trees.

export function parseTsx(file: string, source: string): ts.SourceFile {
  const kind = file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  return ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, kind);
}

export function unwrapExpression(expr: ts.Expression): ts.Expression {
  let current = expr;
  while (
    ts.isParenthesizedExpression(current)
    || ts.isAsExpression(current)
    || ts.isSatisfiesExpression(current)
    || ts.isNonNullExpression(current)
    || ts.isTypeAssertionExpression(current)
  ) {
    current = current.expression;
  }
  return current;
}

export function findJsxAttribute(
  node: ts.JsxOpeningLikeElement,
  name: string,
): ts.JsxAttribute | undefined {
  for (const attribute of node.attributes.properties) {
    if (ts.isJsxAttribute(attribute) && attribute.name.getText() === name) return attribute;
  }
  return undefined;
}

export function jsxAttributeExpression(attribute: ts.JsxAttribute): ts.Expression | undefined {
  const initializer = attribute.initializer;
  if (!initializer) return undefined;
  if (ts.isJsxExpression(initializer)) return initializer.expression;
  if (ts.isStringLiteral(initializer)) return initializer;
  return undefined;
}

export function jsxAttributeLiteral(node: ts.JsxOpeningLikeElement, name: string): string | undefined {
  const attribute = findJsxAttribute(node, name);
  if (!attribute) return undefined;
  const expression = jsxAttributeExpression(attribute);
  if (!expression) return undefined;
  const value = unwrapExpression(expression);
  if (ts.isStringLiteralLike(value)) return value.text;
  return undefined;
}

/** Every static string fragment in an expression (template heads/tails, branches, arrays, calls). */
export function staticStringFragments(expr: ts.Expression): string[] {
  const node = unwrapExpression(expr);
  if (ts.isStringLiteralLike(node)) return [node.text];
  if (ts.isTemplateExpression(node)) {
    const out = [node.head.text];
    for (const span of node.templateSpans) {
      out.push(span.literal.text);
      out.push(...staticStringFragments(span.expression));
    }
    return out;
  }
  if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.PlusToken) {
    return [...staticStringFragments(node.left), ...staticStringFragments(node.right)];
  }
  if (ts.isConditionalExpression(node)) {
    return [...staticStringFragments(node.whenTrue), ...staticStringFragments(node.whenFalse)];
  }
  if (ts.isArrayLiteralExpression(node)) {
    return node.elements.flatMap((element) => (ts.isExpression(element) ? staticStringFragments(element) : []));
  }
  if (ts.isCallExpression(node)) {
    return [
      ...staticStringFragments(node.expression),
      ...node.arguments.flatMap((argument) => staticStringFragments(argument)),
    ];
  }
  if (ts.isPropertyAccessExpression(node)) return staticStringFragments(node.expression);
  if (ts.isElementAccessExpression(node)) return staticStringFragments(node.expression);
  return [];
}

/** Static class tokens from a JSX className expression (template holes may leave BEM prefixes). */
export function classNameTokensFromExpression(expr: ts.Expression | undefined): string[] {
  if (!expr) return [];
  const tokens = new Set<string>();
  for (const fragment of staticStringFragments(expr)) {
    for (const token of fragment.split(/\s+/)) {
      if (/^[A-Za-z_][\w-]*$/.test(token)) tokens.add(token);
    }
  }
  return [...tokens].sort();
}

export function classNameTokensOfJsx(node: ts.JsxOpeningLikeElement): string[] {
  const attr = findJsxAttribute(node, "className") ?? findJsxAttribute(node, "class");
  return attr ? classNameTokensFromExpression(jsxAttributeExpression(attr)) : [];
}

export function elementSnippet(
  tagName: string,
  classTokens: readonly string[],
  suffix?: string,
): string {
  const classes = [...new Set(classTokens)]
    .filter((token) => token.startsWith("mp-") && !token.endsWith("-"))
    .sort()
    .map((token) => `.${token}`)
    .join("");
  return `<${tagName}${classes}>${suffix ? ` ${suffix}` : ""}`;
}

export function expressionContainsStringLiteral(expr: ts.Expression, text: string): boolean {
  const node = unwrapExpression(expr);
  if (ts.isStringLiteralLike(node)) return node.text === text;
  if (ts.isConditionalExpression(node)) {
    return expressionContainsStringLiteral(node.whenTrue, text)
      || expressionContainsStringLiteral(node.whenFalse, text);
  }
  if (ts.isBinaryExpression(node)) {
    return expressionContainsStringLiteral(node.left, text)
      || expressionContainsStringLiteral(node.right, text);
  }
  return false;
}

export interface StyleLiteralEntry {
  property: string;
  kind: "string" | "number" | "other";
  value: string;
  text: string;
  line: number;
}

export interface JsxStyleSite {
  tagName: string;
  classTokens: string[];
  line: number;
  literals: StyleLiteralEntry[];
}

export function toKebabCase(property: string): string {
  if (property.startsWith("--")) return property;
  return property.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
}

function propertyNameText(name: ts.PropertyName | undefined, sourceFile: ts.SourceFile): string | undefined {
  if (!name) return undefined;
  if (ts.isIdentifier(name) || ts.isStringLiteral(name) || ts.isNumericLiteral(name) || ts.isNoSubstitutionTemplateLiteral(name)) {
    return name.text;
  }
  if (ts.isComputedPropertyName(name)) {
    const expression = unwrapExpression(name.expression);
    if (ts.isStringLiteralLike(expression)) return expression.text;
  }
  return name.getText(sourceFile);
}

function lineOf(sourceFile: ts.SourceFile, node: ts.Node): number {
  return sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
}

function compact(sourceFile: ts.SourceFile, node: ts.Node): string {
  return node.getText(sourceFile).replace(/\s+/g, " ").trim();
}

function isLogicalBinary(node: ts.BinaryExpression): boolean {
  return node.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken
    || node.operatorToken.kind === ts.SyntaxKind.BarBarToken
    || node.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken;
}

function collectPropertyValue(
  property: string,
  initializer: ts.Expression,
  sourceFile: ts.SourceFile,
  out: StyleLiteralEntry[],
): void {
  const node = unwrapExpression(initializer);
  const line = lineOf(sourceFile, node);
  if (ts.isStringLiteralLike(node)) {
    out.push({ property, kind: "string", value: node.text, text: compact(sourceFile, node), line });
    return;
  }
  if (ts.isNumericLiteral(node)) {
    out.push({ property, kind: "number", value: node.text, text: compact(sourceFile, node), line });
    return;
  }
  if (
    ts.isPrefixUnaryExpression(node)
    && node.operator === ts.SyntaxKind.MinusToken
    && ts.isNumericLiteral(unwrapExpression(node.operand))
  ) {
    const operand = unwrapExpression(node.operand) as ts.NumericLiteral;
    out.push({ property, kind: "number", value: `-${operand.text}`, text: compact(sourceFile, node), line });
    return;
  }
  if (ts.isConditionalExpression(node)) {
    collectPropertyValue(property, node.whenTrue, sourceFile, out);
    collectPropertyValue(property, node.whenFalse, sourceFile, out);
    return;
  }
  if (ts.isBinaryExpression(node) && isLogicalBinary(node)) {
    if (node.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken) {
      collectPropertyValue(property, node.right, sourceFile, out);
    } else {
      collectPropertyValue(property, node.left, sourceFile, out);
      collectPropertyValue(property, node.right, sourceFile, out);
    }
    return;
  }
  if (node.kind === ts.SyntaxKind.NullKeyword) return;
  out.push({ property, kind: "other", value: compact(sourceFile, node), text: compact(sourceFile, node), line });
}

function collectStyleExpression(
  expression: ts.Expression,
  sourceFile: ts.SourceFile,
  out: StyleLiteralEntry[],
): void {
  const node = unwrapExpression(expression);
  if (ts.isObjectLiteralExpression(node)) {
    for (const property of node.properties) {
      if (ts.isPropertyAssignment(property)) {
        const name = propertyNameText(property.name, sourceFile);
        if (!name) continue;
        collectPropertyValue(toKebabCase(name), property.initializer, sourceFile, out);
      } else if (ts.isShorthandPropertyAssignment(property)) {
        const name = toKebabCase(property.name.text);
        out.push({ property: name, kind: "other", value: name, text: name, line: lineOf(sourceFile, property) });
      } else if (ts.isSpreadAssignment(property)) {
        collectStyleExpression(property.expression, sourceFile, out);
      }
    }
    return;
  }
  if (ts.isConditionalExpression(node)) {
    collectStyleExpression(node.whenTrue, sourceFile, out);
    collectStyleExpression(node.whenFalse, sourceFile, out);
    return;
  }
  if (ts.isBinaryExpression(node) && isLogicalBinary(node)) {
    if (node.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken) {
      collectStyleExpression(node.right, sourceFile, out);
    } else {
      collectStyleExpression(node.left, sourceFile, out);
      collectStyleExpression(node.right, sourceFile, out);
    }
  }
}

export function collectJsxStyleSites(sourceFile: ts.SourceFile): JsxStyleSite[] {
  const sites: JsxStyleSite[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const styleAttr = findJsxAttribute(node, "style");
      if (styleAttr) {
        const expression = jsxAttributeExpression(styleAttr);
        if (expression) {
          const literals: StyleLiteralEntry[] = [];
          collectStyleExpression(expression, sourceFile, literals);
          if (literals.length > 0) {
            sites.push({
              tagName: node.tagName.getText(sourceFile),
              classTokens: classNameTokensOfJsx(node),
              line: lineOf(sourceFile, node),
              literals,
            });
          }
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return sites;
}
