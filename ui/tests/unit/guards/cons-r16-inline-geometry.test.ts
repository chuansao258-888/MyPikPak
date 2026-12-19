import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// CONS-R16 closes the CSS override hole (`cons-r16-control-geometry.test.ts`),
// but a feature can still bypass the component contract with an inline `style`
// prop on a shared control. This guard walks TSX with the TypeScript AST,
// resolves local/imported style object variables and spreads, and rejects any
// geometry / type declaration on shared controls. Existing code must comply
// without growing an allowlist.

const SHARED_CONTROL_TAGS = new Set([
  "Button",
  "ActionButton",
  "MenuItem",
  "TabButton",
  "FilterChip",
  "Textarea",
  "IconButton",
  "SegmentedControl",
  "Select",
  "MenuTrigger",
  "SortMenu",
  "FilterChips",
  "HeaderActionButton",
  "Input",
  "FieldShell",
  "Checkbox",
  "Toggle",
  "Slider",
  "Dialog",
  "NoticeCard",
]);

const SHARED_CONTROL_CLASS_PREFIXES = [
  "mp-btn",
  "mp-icon-button",
  "mp-segmented",
  "mp-select-trigger",
  "mp-sort-trigger",
  "mp-menu-trigger",
  "mp-filter-chips",
  "mp-filter-chip",
  "mp-toolbar-action",
  "mp-toolbar-more",
  "mp-header-action",
  "mp-input",
  "mp-field-shell",
  "mp-checkbox",
  "mp-switch",
  "mp-slider",
  "mp-dialog",
  "mp-notice-card",
  "mp-notice-icon",
  "mp-notice-close",
];

const GUARDED_PROPERTY =
  /^(height|min-height|max-height|font|font-size|font-weight|font-family|line-height|letter-spacing|box-shadow)$|^(padding|border|background)/;

export interface InlineGeometryViolation {
  file: string;
  element: string;
  property: string;
  value: string;
  line: number;
}

interface ModuleInfo {
  file: string;
  sourceFile: ts.SourceFile;
  variables: Map<string, Array<{ pos: number; initializer: ts.Expression }>>;
  imports: Map<string, { target: string; imported: string }>;
  exportedVariables: Map<string, ts.Expression>;
  exportedLocals: Map<string, string>;
}

type ParsedModules = Map<string, ModuleInfo>;

interface PendingViolation {
  property: string;
  value: string;
  line: number;
}

function preserveNormalizer(file: string): string {
  return file.replaceAll("\\", "/").replace(/^\.\//, "");
}

function resolveModuleFile(fromFile: string, specifier: string, modules: ParsedModules): string | undefined {
  if (!specifier.startsWith(".")) return undefined;
  const base = path.posix.normalize(path.posix.join(path.posix.dirname(fromFile), specifier));
  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    `${base}/index.ts`,
    `${base}/index.tsx`,
  ];
  return candidates.find((candidate) => modules.has(candidate));
}

function parseModules(sources: SourceMap): ParsedModules {
  const modules: ParsedModules = new Map();
  const fileNames = [...sources.keys()].map(preserveNormalizer);
  const sourceByFile = new Map<string, string>();
  for (const [file, source] of sources) sourceByFile.set(preserveNormalizer(file), source);

  for (const file of fileNames) {
    const source = sourceByFile.get(file) ?? "";
    const kind = file.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
    const sourceFile = ts.createSourceFile(file, source, ts.ScriptTarget.Latest, true, kind);
    const info: ModuleInfo = {
      file,
      sourceFile,
      variables: new Map(),
      imports: new Map(),
      exportedVariables: new Map(),
      exportedLocals: new Map(),
    };
    modules.set(file, info);
  }

  for (const info of modules.values()) {
    const { sourceFile, file } = info;

    const visit = (node: ts.Node): void => {
      if (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) && node.initializer) {
        const list = info.variables.get(node.name.text) ?? [];
        list.push({ pos: node.getStart(sourceFile), initializer: node.initializer });
        info.variables.set(node.name.text, list);
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);

    for (const statement of sourceFile.statements) {
      if (ts.isImportDeclaration(statement) && ts.isStringLiteral(statement.moduleSpecifier)) {
        const targetFile = resolveModuleFile(file, statement.moduleSpecifier.text, modules);
        if (!targetFile) continue;
        const clause = statement.importClause;
        if (!clause) continue;
        if (clause.name) {
          info.imports.set(clause.name.text, { target: targetFile, imported: "default" });
        }
        if (clause.namedBindings && ts.isNamedImports(clause.namedBindings)) {
          for (const element of clause.namedBindings.elements) {
            const imported = element.propertyName ? element.propertyName.getText(sourceFile) : element.name.text;
            info.imports.set(element.name.text, { target: targetFile, imported });
          }
        }
      }
      if (ts.isVariableStatement(statement) && statement.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword)) {
        for (const declaration of statement.declarationList.declarations) {
          if (ts.isIdentifier(declaration.name) && declaration.initializer) {
            info.exportedVariables.set(declaration.name.text, declaration.initializer);
          }
        }
      }
      if (ts.isExportDeclaration(statement) && !statement.moduleSpecifier && statement.exportClause && ts.isNamedExports(statement.exportClause)) {
        for (const element of statement.exportClause.elements) {
          const local = element.propertyName ? element.propertyName.getText(sourceFile) : element.name.text;
          info.exportedLocals.set(element.name.text, local);
        }
      }
    }
  }

  return modules;
}

function chooseVariable(info: ModuleInfo, name: string, pos: number): ts.Expression | undefined {
  const list = info.variables.get(name);
  if (!list || list.length === 0) return undefined;
  const before = list.filter((entry) => entry.pos <= pos);
  const chosen = before.length > 0 ? before[before.length - 1] : list[0];
  return chosen?.initializer;
}

type ResolvedExpression = { expression: ts.Expression; module: ModuleInfo; seen: Set<string> };

function resolveIdentifier(
  info: ModuleInfo,
  name: string,
  pos: number,
  modules: ParsedModules,
  seen: ReadonlySet<string>,
): ResolvedExpression | undefined {
  const key = `${info.file}#${name}`;
  if (seen.has(key)) return undefined;
  const nextSeen = new Set(seen);
  nextSeen.add(key);

  const local = chooseVariable(info, name, pos);
  if (local) return { expression: local, module: info, seen: nextSeen };

  const imported = info.imports.get(name);
  if (imported) {
    const target = modules.get(imported.target);
    if (!target) return undefined;
    const exported = target.exportedVariables.get(imported.imported);
    if (exported) return { expression: exported, module: target, seen: nextSeen };
    const localName = target.exportedLocals.get(imported.imported) ?? (imported.imported === "default" ? "default" : imported.imported);
    return resolveIdentifier(target, localName, Number.MAX_SAFE_INTEGER, modules, nextSeen);
  }
  return undefined;
}

function unwrapExpression(expression: ts.Expression): ts.Expression {
  let current = expression;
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

function propertyNameText(name: ts.PropertyName | undefined): string | undefined {
  if (!name) return undefined;
  if (ts.isIdentifier(name) || ts.isStringLiteral(name) || ts.isNumericLiteral(name) || ts.isNoSubstitutionTemplateLiteral(name)) {
    return name.text;
  }
  if (ts.isComputedPropertyName(name)) {
    const expression = unwrapExpression(name.expression);
    if (ts.isStringLiteralLike(expression)) return expression.text;
  }
  return undefined;
}

function toKebabCase(property: string): string {
  if (property.startsWith("--")) return property;
  return property.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`);
}

function isGuardedProperty(property: string): boolean {
  const normalized = toKebabCase(property).replace(/^-(?:webkit|moz|ms|o)-/, "");
  return GUARDED_PROPERTY.test(normalized);
}

function compactValue(sourceFile: ts.SourceFile, node: ts.Node): string {
  return node.getText(sourceFile).replace(/\s+/g, " ").trim();
}

function isObjectAssignCall(expression: ts.CallExpression): boolean {
  const callee = unwrapExpression(expression.expression);
  return ts.isPropertyAccessExpression(callee)
    && ts.isIdentifier(callee.expression)
    && callee.expression.text === "Object"
    && callee.name.text === "assign";
}

function resolvePropertyAccess(
  node: ts.PropertyAccessExpression | ts.ElementAccessExpression,
  info: ModuleInfo,
  pos: number,
  modules: ParsedModules,
  seen: ReadonlySet<string>,
): ResolvedExpression | undefined {
  let propertyName: string | undefined;
  if (ts.isPropertyAccessExpression(node)) {
    propertyName = node.name.text;
  } else {
    const argument = unwrapExpression(node.argumentExpression);
    if (ts.isStringLiteralLike(argument)) propertyName = argument.text;
  }
  if (!propertyName) return undefined;
  let base: ResolvedExpression | undefined;
  const target = unwrapExpression(node.expression);
  if (ts.isIdentifier(target)) {
    base = resolveIdentifier(info, target.text, pos, modules, seen);
  } else if (ts.isPropertyAccessExpression(target) || ts.isElementAccessExpression(target)) {
    base = resolvePropertyAccess(target, info, pos, modules, seen);
  }
  if (!base) return undefined;
  const objectLiteral = unwrapExpression(base.expression);
  if (!ts.isObjectLiteralExpression(objectLiteral)) return undefined;
  for (const property of objectLiteral.properties) {
    if (ts.isPropertyAssignment(property) && propertyNameText(property.name) === propertyName) {
      return { expression: property.initializer, module: base.module, seen: base.seen };
    }
  }
  return undefined;
}

function inspectStyleExpression(
  expression: ts.Expression,
  info: ModuleInfo,
  pos: number,
  modules: ParsedModules,
  pending: PendingViolation[],
  mode: "style" | "spread",
  seen: Set<string>,
): void {
  const sourceFile = info.sourceFile;
  const node = unwrapExpression(expression);
  const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;

  if (ts.isObjectLiteralExpression(node)) {
    for (const property of node.properties) {
      if (ts.isPropertyAssignment(property)) {
        const name = propertyNameText(property.name);
        if (!name) continue;
        if (isGuardedProperty(name)) {
          pending.push({ property: toKebabCase(name), value: compactValue(sourceFile, property.initializer), line });
        }
      } else if (ts.isShorthandPropertyAssignment(property)) {
        const name = property.name.text;
        if (isGuardedProperty(name)) {
          pending.push({ property: toKebabCase(name), value: name, line });
        }
      } else if (ts.isSpreadAssignment(property)) {
        inspectStyleExpression(property.expression, info, pos, modules, pending, "spread", new Set(seen));
      }
    }
    return;
  }

  if (ts.isIdentifier(node)) {
    if (node.text === "undefined") return;
    const resolved = resolveIdentifier(info, node.text, pos, modules, seen);
    if (resolved) {
      inspectStyleExpression(resolved.expression, resolved.module, pos, modules, pending, mode, resolved.seen);
    } else {
      pending.push({
        property: mode === "spread" ? "<spread>" : "style",
        value: node.text,
        line,
      });
    }
    return;
  }

  if (ts.isPropertyAccessExpression(node) || ts.isElementAccessExpression(node)) {
    const resolved = resolvePropertyAccess(node, info, pos, modules, seen);
    if (resolved) {
      inspectStyleExpression(resolved.expression, resolved.module, pos, modules, pending, mode, resolved.seen);
    } else {
      pending.push({
        property: mode === "spread" ? "<spread>" : "style",
        value: compactValue(sourceFile, node),
        line,
      });
    }
    return;
  }

  if (ts.isConditionalExpression(node)) {
    inspectStyleExpression(node.whenTrue, info, pos, modules, pending, mode, new Set(seen));
    inspectStyleExpression(node.whenFalse, info, pos, modules, pending, mode, new Set(seen));
    return;
  }

  if (ts.isBinaryExpression(node)
    && (node.operatorToken.kind === ts.SyntaxKind.QuestionQuestionToken
      || node.operatorToken.kind === ts.SyntaxKind.BarBarToken
      || node.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken)) {
    if (node.operatorToken.kind !== ts.SyntaxKind.AmpersandAmpersandToken) {
      inspectStyleExpression(node.left, info, pos, modules, pending, mode, new Set(seen));
    }
    inspectStyleExpression(node.right, info, pos, modules, pending, mode, new Set(seen));
    return;
  }

  if (ts.isCallExpression(node) && isObjectAssignCall(node)) {
    for (const argument of node.arguments.slice(1)) {
      inspectStyleExpression(argument, info, pos, modules, pending, "spread", new Set(seen));
    }
    return;
  }

  if (ts.isArrowFunction(node)) {
    if (ts.isObjectLiteralExpression(node.body)) {
      inspectStyleExpression(node.body, info, pos, modules, pending, mode, new Set(seen));
      return;
    }
    if (ts.isBlock(node.body)) {
      for (const statement of node.body.statements) {
        if (ts.isReturnStatement(statement) && statement.expression) {
          inspectStyleExpression(statement.expression, info, pos, modules, pending, mode, new Set(seen));
        }
      }
      return;
    }
  }

  if (node.kind === ts.SyntaxKind.NullKeyword) return;

  pending.push({
    property: mode === "spread" ? "<spread>" : "style",
    value: compactValue(sourceFile, node),
    line,
  });
}

function staticStringsFromExpression(expression: ts.Expression): string[] {
  const node = unwrapExpression(expression);
  if (ts.isStringLiteralLike(node)) return [node.text];
  if (ts.isTemplateExpression(node)) {
    const parts = [node.head.text];
    for (const span of node.templateSpans) {
      parts.push(span.literal.text);
      parts.push(...staticStringsFromExpression(span.expression));
    }
    return parts;
  }
  if (ts.isBinaryExpression(node) && node.operatorToken.kind === ts.SyntaxKind.PlusToken) {
    return [...staticStringsFromExpression(node.left), ...staticStringsFromExpression(node.right)];
  }
  if (ts.isConditionalExpression(node)) {
    return [...staticStringsFromExpression(node.whenTrue), ...staticStringsFromExpression(node.whenFalse)];
  }
  return [];
}

function classNameTokens(expression: ts.Expression | undefined): string[] {
  if (!expression) return [];
  return staticStringsFromExpression(expression)
    .flatMap((value) => value.split(/\s+/))
    .map((token) => token.replace(/^[`"']|[`"']$/g, ""))
    .filter((token) => /^[A-Za-z_][\w-]*$/.test(token));
}

function isSharedControlClass(token: string): boolean {
  return SHARED_CONTROL_CLASS_PREFIXES.some((prefix) => token === prefix || token.startsWith(`${prefix}-`));
}

function findJsxAttribute(node: ts.JsxOpeningLikeElement, name: string): ts.JsxAttribute | undefined {
  for (const attribute of node.attributes.properties) {
    if (ts.isJsxAttribute(attribute) && attribute.name.getText() === name) return attribute;
  }
  return undefined;
}

function jsxAttributeExpression(attribute: ts.JsxAttribute): ts.Expression | undefined {
  const initializer = attribute.initializer;
  if (!initializer) return undefined;
  if (ts.isJsxExpression(initializer)) return initializer.expression;
  if (ts.isStringLiteral(initializer)) return initializer;
  return undefined;
}

function elementLabel(node: ts.JsxOpeningLikeElement, info: ModuleInfo): string {
  const tagName = node.tagName.getText(info.sourceFile);
  const classNameAttr = findJsxAttribute(node, "className") ?? findJsxAttribute(node, "class");
  const tokens = classNameTokens(classNameAttr ? jsxAttributeExpression(classNameAttr) : undefined);
  const shared = tokens.filter(isSharedControlClass);
  return shared.length > 0 && !SHARED_CONTROL_TAGS.has(tagName) ? `${tagName}.${shared[0] ?? ""}` : tagName;
}

function isSharedControlElement(node: ts.JsxOpeningLikeElement): boolean {
  if (ts.isIdentifier(node.tagName) && SHARED_CONTROL_TAGS.has(node.tagName.text)) return true;
  const classNameAttr = findJsxAttribute(node, "className") ?? findJsxAttribute(node, "class");
  if (!classNameAttr) return false;
  return classNameTokens(jsxAttributeExpression(classNameAttr)).some(isSharedControlClass);
}

/** Pure scan shared by the guard and its self-test. */
export function findInlineGeometryOverrides(sources: SourceMap): InlineGeometryViolation[] {
  const modules = parseModules(sources);
  const violations: InlineGeometryViolation[] = [];

  for (const info of modules.values()) {
    if (!info.file.endsWith(".tsx")) continue;
    const { sourceFile } = info;

    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        if (isSharedControlElement(node)) {
          const styleAttribute = findJsxAttribute(node, "style");
          if (styleAttribute) {
            const expression = jsxAttributeExpression(styleAttribute);
            if (expression) {
              const pending: PendingViolation[] = [];
              inspectStyleExpression(
                expression,
                info,
                styleAttribute.getStart(sourceFile),
                modules,
                pending,
                "style",
                new Set(),
              );
              const element = elementLabel(node, info);
              const fallbackLine = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
              for (const violation of pending) {
                violations.push({
                  file: info.file,
                  element,
                  property: violation.property,
                  value: violation.value,
                  line: violation.line || fallbackLine,
                });
              }
            }
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }

  return violations.sort((a, b) =>
    a.file.localeCompare(b.file)
    || a.line - b.line
    || a.element.localeCompare(b.element)
    || a.property.localeCompare(b.property)
    || a.value.localeCompare(b.value));
}

function tsxSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"]));
}

describe("cons_r16_inline_geometry", () => {
  it.each(["ActionButton", "MenuItem", "TabButton", "FilterChip", "Textarea"])(
    "guards inline geometry on %s",
    (tag) => {
      const tsx = new Map([["features/Demo.tsx", `const control = <${tag} style={{ padding: 4, width: 80 }} />;`]]);
      expect(findInlineGeometryOverrides(tsx)).toEqual([
        expect.objectContaining({ element: tag, property: "padding" }),
      ]);
    },
  );

  it("inline-geometry catches literal geometry and type limits on shared components", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'export function Demo() {',
        '  return (',
        '    <div>',
        '      <Button style={{ height: 24, fontSize: 11, paddingInline: 4, borderRadius: 2, color: "red" }}>x</Button>',
        '      <IconButton style={{ minHeight: "20px", background: "#fff", boxShadow: "none", marginLeft: 4 }}>y</IconButton>',
        '      <SegmentedControl options={[]} value="a" onChange={() => undefined} ariaLabel="x" style={{ lineHeight: 1.1, fontWeight: 700 }} />',
        '    </div>',
        '  );',
        '}',
      ].join("\n"),
    ]]);
    const violations = findInlineGeometryOverrides(sources);
    expect(violations.map((violation) => `${violation.element}:${violation.property}`)).toEqual([
      "Button:border-radius",
      "Button:font-size",
      "Button:height",
      "Button:padding-inline",
      "IconButton:background",
      "IconButton:box-shadow",
      "IconButton:min-height",
      "SegmentedControl:font-weight",
      "SegmentedControl:line-height",
    ]);
  });

  it("inline-geometry resolves object variables, shorthand and nested spreads", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'const base = { padding: 4, color: "red" };',
        'const sizes = { ...base, height: 20 };',
        'export function Demo({ height }: { height: number }) {',
        '  const style = { ...sizes, ...(height > 0 ? { fontSize: 12 } : {}), color: "blue" } as React.CSSProperties;',
        '  return <Button style={style}>x</Button>;',
        '}',
      ].join("\n"),
    ]]);
    const violations = findInlineGeometryOverrides(sources);
    expect(violations.map((violation) => `${violation.property}=${violation.value}`)).toEqual([
      "padding=4",
      "height=20",
      "font-size=12",
    ]);
  });

  it("inline-geometry resolves imported style objects", () => {
    const sources: SourceMap = new Map([
      ["features/styles.ts", 'export const compactStyle = { height: 22, paddingInlineStart: 6 };'],
      ["features/Demo.tsx", [
        'import { compactStyle } from "./styles";',
        'export function Demo() { return <FilterChips ariaLabel="x" style={{ ...compactStyle }}><span>x</span></FilterChips>; }',
      ].join("\n")],
    ]);
    const violations = findInlineGeometryOverrides(sources);
    expect(violations.map((violation) => `${violation.element}:${violation.property}`)).toEqual([
      "FilterChips:height",
      "FilterChips:padding-inline-start",
    ]);
  });

  it("inline-geometry resolves object property spreads and logical style values", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'const theme = { compact: { border: 0, background: "transparent" } };',
        'export function Demo({ enabled }: { enabled: boolean }) {',
        '  return <Select id="x" value="a" onChange={() => undefined} style={enabled && { ...theme.compact }}><option value="a">A</option></Select>;',
        '}',
      ].join("\n"),
    ]]);
    const violations = findInlineGeometryOverrides(sources);
    expect(violations.map((violation) => `${violation.element}:${violation.property}`)).toEqual([
      "Select:background",
      "Select:border",
    ]);
  });

  it("inline-geometry catches raw elements carrying shared control classes", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'export function Demo() {',
        '  return (',
        '    <div>',
        '      <button className="mp-filter-chip mp-press" style={{ padding: "2px 6px" }}>x</button>',
        '      <div className="mp-panel" style={{ height: 120, fontSize: 20 }}>not a control</div>',
        '    </div>',
        '  );',
        '}',
      ].join("\n"),
    ]]);
    expect(findInlineGeometryOverrides(sources)).toEqual([
      expect.objectContaining({ element: "button.mp-filter-chip", property: "padding", value: '"2px 6px"' }),
    ]);
  });

  it("inline-geometry ignores non-geometry inline styles and undefined branches", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'export function Demo({ active }: { active: boolean }) {',
        '  return (',
        '    <div>',
        '      <Button style={{ display: active ? "none" : "inline-flex", marginLeft: "auto", "--x": "1" } as React.CSSProperties}>x</Button>',
        '      <IconButton style={active ? undefined : { opacity: 0.5 }}>y</IconButton>',
        '      <MenuTrigger expanded={false} onClick={() => undefined} style={{ position: "relative" }}>z</MenuTrigger>',
        '    </div>',
        '  );',
        '}',
      ].join("\n"),
    ]]);
    expect(findInlineGeometryOverrides(sources)).toEqual([]);
  });

  it("inline-geometry reports unresolved style variables on shared controls", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'export function Demo({ style }: { style: React.CSSProperties }) {',
        '  return <Button style={style}>x</Button>;',
        '}',
      ].join("\n"),
    ]]);
    expect(findInlineGeometryOverrides(sources)).toEqual([
      expect.objectContaining({ element: "Button", property: "style", value: "style" }),
    ]);
  });

  it("cons_r16_inline_new_registry_catches_input_checkbox_toggle_slider_dialog_and_noticecard", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      [
        'export function Demo() {',
        '  return (',
        '    <div>',
        '      <Input style={{ height: 30, paddingInline: 6 }} />',
        '      <FieldShell style={{ minHeight: 36 }}><input /></FieldShell>',
        '      <Checkbox checked label="x" onChange={() => undefined} style={{ fontSize: 12 }} />',
        '      <Toggle checked onChange={() => undefined} style={{ height: 24 }} />',
        '      <Slider value={0} min={0} max={1} onChange={() => undefined} style={{ height: 18 }} />',
        '      <Dialog open onClose={() => undefined} style={{ border: 0 }}>x</Dialog>',
        '      <NoticeCard message="x" style={{ borderRadius: 4 }} />',
        '      <div className="mp-switch-thumb" style={{ height: 18 }} />',
        '      <div className="mp-dialog-panel" style={{ padding: 0 }} />',
        '    </div>',
        '  );',
        '}',
      ].join("\n"),
    ]]);
    const violations = findInlineGeometryOverrides(sources);
    expect(violations.map((violation) => `${violation.element}:${violation.property}`)).toEqual([
      "Input:height",
      "Input:padding-inline",
      "FieldShell:min-height",
      "Checkbox:font-size",
      "Toggle:height",
      "Slider:height",
      "Dialog:border",
      "NoticeCard:border-radius",
      "div.mp-switch-thumb:height",
      "div.mp-dialog-panel:padding",
    ]);
    expect(findInlineGeometryOverrides(new Map([["features/Clean.tsx", "export function Clean() { return <Input style={{ width: 120 }} />; }"]]))).toEqual([]);
  });

  // Scans every TSX source; under a loaded pre-commit run (all guards in parallel,
  // ~2 GB free) the default 5 s timed out without any violation (2026-12-19).
  it("inline-geometry passes the current source tree without any allowlist", { timeout: 30_000 }, () => {
    expect(findInlineGeometryOverrides(tsxSources())).toEqual([]);
  });
});
