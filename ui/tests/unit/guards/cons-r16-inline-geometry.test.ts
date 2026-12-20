import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";
import {
  INLINE_CLASS_PREFIXES,
  INLINE_TAGS,
  localLookup,
  parseModules,
  PLACEMENT_CLASSES,
  propertyNameText,
  resolveExportOrigin,
  resolveIdentifier,
  resolvePropertyAccess,
  resolveTagName,
  staticStringsFromExpression,
  unwrapExpression,
  type ModuleInfo,
  type ParsedModules,
} from "./cons-r16-registry";
import { classOwners, deriveSurfaces, isPageFile, surfaceOwners, tagOrigin, UTILITY_CLASSES, type ComponentSurfaces } from "./cons-r16-surfaces";

// CONS-R16 closes the CSS override hole (`cons-r16-control-geometry.test.ts`),
// but a feature can still bypass the component contract with an inline `style`
// prop on a shared control. This guard walks TSX with the TypeScript AST,
// resolves local/imported style object variables and spreads, and rejects any
// geometry / type declaration on shared controls. Tags are matched through
// import aliases, barrel re-exports, namespace references and `const X = Button`
// aliases. The shared-control set lives in the single registry
// (`cons-r16-registry.ts`) shared with the CSS guard; no allowlist here.

const GUARDED_PROPERTY =
  /^(height|min-height|max-height|font|font-size|font-weight|font-family|line-height|letter-spacing|box-shadow)$|^(padding|border|background)/;

export interface InlineGeometryViolation {
  file: string;
  element: string;
  property: string;
  value: string;
  line: number;
}

interface PendingViolation {
  property: string;
  value: string;
  line: number;
}

function isObjectAssignCall(expression: ts.CallExpression): boolean {
  const callee = unwrapExpression(expression.expression);
  return ts.isPropertyAccessExpression(callee)
    && ts.isIdentifier(callee.expression)
    && callee.expression.text === "Object"
    && callee.name.text === "assign";
}

function inspectStyleExpression(
  expression: ts.Expression,
  info: ModuleInfo,
  pos: number,
  modules: ParsedModules,
  pending: PendingViolation[],
  mode: "style" | "spread",
  seen: ReadonlySet<string>,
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

/** `style` values reaching an element through `{...props}`. An object nobody can read
 *  counts as a violation in features; a shared component may forward its own props. */
function spreadStyles(node: ts.JsxOpeningLikeElement, info: ModuleInfo, modules: ParsedModules): {
  styles: Array<{ expression: ts.Expression; module: ModuleInfo }>;
  unreadable: ts.Expression[];
} {
  const styles: Array<{ expression: ts.Expression; module: ModuleInfo }> = [];
  const unreadable: ts.Expression[] = [];
  const read = (expression: ts.Expression, module: ModuleInfo, seen: ReadonlySet<string>): void => {
    const value = unwrapExpression(expression);
    if (ts.isObjectLiteralExpression(value)) {
      for (const property of value.properties) {
        if (ts.isSpreadAssignment(property)) read(property.expression, module, seen);
        else if (ts.isShorthandPropertyAssignment(property) && property.name.text === "style") styles.push({ expression: property.name, module });
        else if (ts.isPropertyAssignment(property) && propertyNameText(property.name) === "style") styles.push({ expression: property.initializer, module });
      }
    } else if (ts.isConditionalExpression(value)) {
      read(value.whenTrue, module, seen);
      read(value.whenFalse, module, seen);
    } else if (ts.isBinaryExpression(value) && value.operatorToken.kind === ts.SyntaxKind.AmpersandAmpersandToken) {
      read(value.right, module, seen);
    } else {
      const pos = value.getStart(module.sourceFile);
      const resolved = ts.isIdentifier(value)
        ? resolveIdentifier(module, value.text, pos, modules, seen)
        : ts.isPropertyAccessExpression(value) ? resolvePropertyAccess(value, module, pos, modules, seen) : undefined;
      if (resolved) read(resolved.expression, resolved.module, resolved.seen);
      else if (!(ts.isIdentifier(value) && value.text === "undefined")) unreadable.push(value);
    }
  };
  for (const attribute of node.attributes.properties) {
    if (ts.isJsxSpreadAttribute(attribute)) read(attribute.expression, info, new Set());
  }
  return { styles, unreadable };
}

function elementLabel(node: ts.JsxOpeningLikeElement, info: ModuleInfo): string {
  const tagName = node.tagName.getText(info.sourceFile);
  const classNameAttr = findJsxAttribute(node, "className") ?? findJsxAttribute(node, "class");
  const tokens = classNameAttr ? classNameTokens(jsxAttributeExpression(classNameAttr), info) : [];
  const shared = tokens.filter(isSharedControlClass);
  return shared.length > 0 && !INLINE_TAGS.has(tagName) ? `${tagName}.${shared[0] ?? ""}` : tagName;
}

function isSharedControlElement(
  node: ts.JsxOpeningLikeElement,
  info: ModuleInfo,
  modules: ParsedModules,
  surfaces: ComponentSurfaces | undefined,
): boolean {
  if (INLINE_TAGS.has(resolveTagName(node, info, modules))) return true;
  const classNameAttr = findJsxAttribute(node, "className") ?? findJsxAttribute(node, "class");
  // Page code: any shared component with a surface, and any element wearing its classes.
  if (surfaces && isPageFile(info.file)) {
    const style = findJsxAttribute(node, "style");
    const expression = style && jsxAttributeExpression(style);
    if (expression && isSharedHookValue(expression, info, modules)) return false;
    const origin = tagOrigin(node.tagName, info, modules);
    if (origin && surfaces.withSurface.has(origin.file)) return true;
    const tokens = classNameAttr ? classNameTokens(jsxAttributeExpression(classNameAttr), info) : [];
    if (tokens.some((token) => !UTILITY_CLASSES.has(token) && classOwners(surfaces.rendered, token).size > 0
      && surfaceOwners(surfaces, [token]).length > 0)) return true;
  }
  if (!classNameAttr) return false;
  const placement = PLACEMENT_CLASSES.get(info.file);
  return classNameTokens(jsxAttributeExpression(classNameAttr), info).some((token) =>
    isSharedControlClass(token)
    // The control may compute its own floating placement inline (registry: placementOwned).
    && !(placement && [...placement].some((base) => token === base || token.startsWith(`${base}-`))));
}

/** `floating.style` with `const floating = useFloatingPlacement(…)`: the shared hook computed it. */
function isSharedHookValue(expression: ts.Expression, info: ModuleInfo, modules: ParsedModules): boolean {
  const value = unwrapExpression(expression);
  if (!ts.isPropertyAccessExpression(value) || !ts.isIdentifier(value.expression)) return false;
  const source = info.variables.get(value.expression.text)?.map(({ initializer }) => unwrapExpression(initializer)) ?? [];
  return source.length > 0 && source.every((call) => {
    const hook = ts.isCallExpression(call) && ts.isIdentifier(call.expression) ? info.imports.get(call.expression.text) : undefined;
    const origin = hook && resolveExportOrigin(modules, hook.target, hook.imported);
    return origin !== undefined && !isPageFile(origin.info.file);
  });
}

/** Pure scan shared by the guard and its self-test. */
export function findInlineGeometryOverrides(sources: SourceMap, css?: SourceMap): InlineGeometryViolation[] {
  const modules = parseModules(sources);
  const violations: InlineGeometryViolation[] = [];
  const surfaces = css && deriveSurfaces(modules, css);

  for (const info of modules.values()) {
    if (!info.file.endsWith(".tsx")) continue;
    const { sourceFile } = info;

    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        if (isSharedControlElement(node, info, modules, surfaces)) {
          const styleAttribute = findJsxAttribute(node, "style");
          const fromSpread = spreadStyles(node, info, modules);
          const spreadPending: PendingViolation[] = [];
          for (const { expression, module } of fromSpread.styles) {
            inspectStyleExpression(expression, module, expression.getStart(module.sourceFile), modules, spreadPending, "style", new Set());
          }
          if (!info.file.startsWith("components/")) {
            for (const expression of fromSpread.unreadable) {
              spreadPending.push({ property: "<props>", value: compactValue(sourceFile, expression), line: 0 });
            }
          }
          for (const { property, value } of spreadPending) {
            const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
            violations.push({ file: info.file, element: elementLabel(node, info), property, value, line });
          }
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

function classNameTokens(expression: ts.Expression | undefined, info: ModuleInfo): string[] {
  if (!expression) return [];
  return staticStringsFromExpression(expression, localLookup(info, expression.getStart(info.sourceFile)))
    .flatMap((value) => value.split(/\s+/))
    .map((token) => token.replace(/^[`"']|[`"']$/g, ""))
    .filter((token) => /^[A-Za-z_][\w-]*$/.test(token));
}

function isSharedControlClass(token: string): boolean {
  return INLINE_CLASS_PREFIXES.some((prefix) => token === prefix || token.startsWith(`${prefix}-`));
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

  it("inline-geometry covers every shared component with a surface, not only controls", () => {
    const tsx = (page: string): SourceMap => new Map([
      ["components/place.ts", "export function usePlace() { return { style: {} }; }"],
      ["features/place.ts", "export function useOwn() { return { style: {} }; }"],
      ["components/StepButton.tsx", 'export function StepButton(props) { return <button className="mp-step" {...props} />; }'],
      ["components/Text.tsx", 'export function Text(props) { return <span className="mp-text" {...props} />; }'],
      ["features/Demo.tsx", `import { StepButton } from "../components/StepButton"; import { Text } from "../components/Text"; import { usePlace } from "../components/place"; import { useOwn } from "./place"; const place = usePlace(); const own = useOwn();\nexport const demo = () => ${page};`],
    ]);
    const css: SourceMap = new Map([["components/styles/step.css", ".mp-step { height: 42px; } .mp-text { min-width: 0; }"]]);
    for (const page of [
      "<StepButton style={{ height: 10 }} />", '<i className="mp-step" style={{ padding: 0 }} />', "<StepButton {...{ style: { borderRadius: 0 } }} />",
      '<i className="mp-step" style={own.style} />',
    ]) expect(findInlineGeometryOverrides(tsx(page), css), page).toHaveLength(1);
    for (const page of [
      "<StepButton style={{ left: 10, width: 4 }} />", "<Text style={{ height: 10 }} />", '<i className="mp-own" style={{ padding: 0 }} />',
      '<i className="mp-step" style={place.style} />',
    ]) expect(findInlineGeometryOverrides(tsx(page), css), page).toEqual([]);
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

  it("cons_r16_inline_catches_import_aliases_barrel_reexports_and_namespace_tags", () => {
    const sources: SourceMap = new Map([
      ["components/Button.tsx", 'export function Button(props: unknown) { return null; }'],
      ["components/index.ts", 'export { Button, Button as CtaButton } from "./Button";'],
      ["features/Demo.tsx", [
        'import { Button as OkButton, CtaButton } from "../components";',
        'import * as ui from "../components";',
        'const LocalAlias = OkButton;',
        'export function Demo() {',
        '  return (',
        '    <div>',
        '      <OkButton style={{ height: 22 }} />',
        '      <CtaButton style={{ padding: 2 }} />',
        '      <ui.Button style={{ fontSize: 10 }} />',
        '      <LocalAlias style={{ minHeight: 30 }} />',
        '    </div>',
        '  );',
        '}',
      ].join("\n")],
    ]);
    expect(findInlineGeometryOverrides(sources)).toEqual([
      expect.objectContaining({ element: "OkButton", property: "height" }),
      expect.objectContaining({ element: "CtaButton", property: "padding" }),
      expect.objectContaining({ element: "ui.Button", property: "font-size" }),
      expect.objectContaining({ element: "LocalAlias", property: "min-height" }),
    ]);
  });

  it("cons_r16_inline_reads_style_passed_through_spread_props", () => {
    const scan = (file: string, line: string) => findInlineGeometryOverrides(new Map([[file, [
      'const shared = { style: { padding: 2 } };',
      `export function Demo({ on, ...rest }: Props) { return ${line}; }`,
    ].join("\n")]])).map((hit) => hit.property);
    expect(scan("features/Demo.tsx", "<Button {...{ style: { height: 24 } }} />")).toEqual(["height"]);
    expect(scan("features/Demo.tsx", "<Button {...shared} />")).toEqual(["padding"]);
    expect(scan("features/Demo.tsx", "<Button {...(on ? shared : {})} />")).toEqual(["padding"]);
    expect(scan("features/Demo.tsx", "<Button {...rest} />")).toEqual(["<props>"]);
    expect(scan("features/Demo.tsx", "<Button {...{ disabled: on, style: { width: 80 } }} />")).toEqual([]);
    expect(scan("components/Demo.tsx", "<Button {...rest} />")).toEqual([]);
  });

  it("cons_r16_inline_placement_owned_still_guards_feature_files", () => {
    const sources: SourceMap = new Map([[
      "features/Demo.tsx",
      'export function Demo() { return <ul className="mp-select-list" style={{ maxHeight: 100 }} />; }',
    ]]);
    expect(findInlineGeometryOverrides(sources)).toEqual([
      expect.objectContaining({ element: "ul.mp-select-list", property: "max-height", value: "100" }),
    ]);
  });

  // Scans every TSX source; under a loaded pre-commit run (all guards in parallel,
  // ~2 GB free) the default 5 s timed out without any violation (2026-12-19).
  it("inline-geometry passes the current source tree without any allowlist", { timeout: 30_000 }, () => {
    expect(findInlineGeometryOverrides(tsxSources(), readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])))).toEqual([]);
  });
});
