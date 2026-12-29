import path from "node:path";
import ts from "typescript";
import { type SourceMap } from "./guard-helpers";

// CONS-R16 single registry (G26-U). The CSS geometry guard, the inline style
// guard and the interactive-primitive inventory all derive their shared-control
// sets from this file; neither scan keeps a private copy.
//
// Kinds:
// - "control": shared interactive primitive; its classes/tags are geometry-guarded
//   in feature CSS and inline styles. Declares the component sheet that owns it.
// - "class-owner": geometry-guarded classes without a standalone JSX tag (they ride
//   a control through className, e.g. ToolbarAction on Button).
// - "composite": widget that renders native interactive children it owns. It names the
//   sheets that hold its geometry; which classes are its own is read from its code
//   (`cons-r16-surfaces.ts`), so the entry lists none.

export type RegistryKind = "control" | "class-owner" | "composite";

export interface SharedControlDef {
  name: string;
  kind: RegistryKind;
  /** Defining module relative to src (controls and composites only). */
  file?: string;
  classes: readonly string[];
  ownSheets: readonly string[];
  /** Classes whose runtime geometry the control computes itself (floating placement).
   *  Still CSS-guarded and still guarded for features; only the control's own
   *  defining file may set these inline. */
  placementOwned?: readonly string[];
  /** Extra export/tag names for the same component (re-export aliases). */
  aliases?: readonly string[];
  /** Composite evidence: native interactive tags it renders (sorted). */
  nativeTags?: readonly string[];
}

function composite(name: string, file: string, nativeTags: readonly string[], ownSheets: readonly string[]): SharedControlDef {
  return { name, kind: "composite", file, classes: [], nativeTags, ownSheets };
}

export const SHARED_CONTROLS: readonly SharedControlDef[] = [
  // --- guarded controls (CSS + inline) ---
  { name: "ActionButton", kind: "control", file: "components/ActionButton.tsx", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "MenuItem", kind: "control", file: "components/MenuItem.tsx", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "TabButton", kind: "control", file: "components/TabButton.tsx", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "FilterChip", kind: "control", file: "components/FilterChips.tsx", classes: [], ownSheets: ["components/styles/components/chips.css"] },
  { name: "Textarea", kind: "control", file: "components/Input.tsx", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  {
    name: "Button",
    kind: "control",
    file: "components/Button.tsx",
    classes: ["mp-btn", "mp-btn-danger", "mp-btn-danger-solid"],
    ownSheets: ["components/styles/components/shell.css"],
  },
  {
    name: "HeaderActionButton",
    kind: "control",
    file: "components/HeaderActionButton.tsx",
    classes: ["mp-header-action"],
    ownSheets: ["components/styles/components/content.css"],
  },
  {
    name: "IconButton",
    kind: "control",
    file: "components/IconButton.tsx",
    classes: ["mp-icon-button"],
    ownSheets: ["components/styles/components/shared-controls.css"],
  },
  {
    name: "SegmentedControl",
    kind: "control",
    file: "components/SegmentedControl.tsx",
    classes: ["mp-segmented", "mp-segmented-item"],
    ownSheets: ["components/styles/components/segmented.css"],
  },
  {
    name: "Select",
    kind: "control",
    file: "components/Select.tsx",
    classes: ["mp-select-trigger", "mp-select-list", "mp-select-option"],
    ownSheets: ["components/styles/components/select.css"],
    placementOwned: ["mp-select-list"],
  },
  {
    name: "MenuTrigger",
    kind: "control",
    file: "components/MenuTrigger.tsx",
    classes: ["mp-menu-trigger", "mp-menu-trigger-value"],
    ownSheets: ["components/styles/components/chips.css"],
  },
  {
    name: "SortMenu",
    kind: "control",
    file: "components/SortMenu.tsx",
    classes: ["mp-sort-trigger"],
    ownSheets: ["components/styles/components/menu.css"],
  },
  {
    name: "FilterChips",
    kind: "control",
    file: "components/FilterChips.tsx",
    classes: ["mp-filter-chips", "mp-filter-chip", "mp-filter-chip-indicator"],
    ownSheets: ["components/styles/components/chips.css"],
  },
  { name: "ToolbarMore", kind: "class-owner", classes: ["mp-toolbar-more"], ownSheets: ["components/styles/components/chips.css", "components/styles/components/toolbar.css"] },
  { name: "ToolbarAction", kind: "class-owner", classes: ["mp-toolbar-action"], ownSheets: ["components/styles/components/toolbar.css"] },
  {
    name: "Input",
    kind: "control",
    file: "components/Input.tsx",
    classes: ["mp-input"],
    ownSheets: ["components/styles/components/shell.css", "components/styles/components/shared-controls.css"],
  },
  {
    name: "FieldShell",
    kind: "control",
    file: "components/FieldShell.tsx",
    classes: ["mp-field-shell"],
    ownSheets: ["components/styles/components/shared-controls.css"],
  },
  {
    name: "Checkbox",
    kind: "control",
    file: "components/Checkbox.tsx",
    classes: ["mp-checkbox", "mp-checkbox-box", "mp-checkbox-text", "mp-checkbox-label", "mp-checkbox-hint"],
    ownSheets: ["components/styles/components/select.css"],
  },
  {
    name: "Toggle",
    kind: "control",
    file: "components/Toggle.tsx",
    classes: ["mp-switch", "mp-switch-thumb"],
    ownSheets: ["components/styles/components/toggle.css"],
  },
  { name: "Slider", kind: "control", file: "components/Slider.tsx", classes: ["mp-slider"], ownSheets: ["components/styles/components/slider.css"] },
  {
    name: "Dialog",
    kind: "control",
    file: "components/Dialog.tsx",
    classes: ["mp-dialog", "mp-dialog-panel"],
    ownSheets: [
      "components/styles/components/dialog.css",
      "components/styles/components/details-dialog.css",
    ],
  },
  {
    name: "NoticeCard",
    kind: "control",
    file: "components/NoticeCard.tsx",
    classes: ["mp-notice-card", "mp-notice-card-text", "mp-notice-card-action", "mp-notice-icon", "mp-notice-close"],
    ownSheets: ["components/styles/components/notice-card.css"],
  },
  // --- composites: geometry guarded by cons-r16-component-surface through the classes they render ---
  composite("AccountCard", "components/AccountCard.tsx", ["button"], ["components/styles/components/sidebar.css"]),
  composite("CollectionRecentSubmenu", "components/CollectionRecentSubmenu.tsx", ["button"], ["components/styles/components/menu.css"]),
  composite("DatePickerPopover", "components/DatePickerPopover.tsx", ["button"], ["components/styles/components/date-picker.css"]),
  composite("FileCard", "components/FileCard.tsx", ["div[role=option]"], ["components/styles/components/file-grid.css", "components/styles/components/file-list.css"]),
  composite("FileRow", "components/FileRow.tsx", ["div[role=option]"], ["components/styles/components/file-list.css", "components/styles/components/file-grid.css"]),
  composite("FolderPickerDialog", "components/FolderPickerDialog.tsx", ["button"], ["components/styles/components/dialog.css"]),
  composite("SelectionCircle", "components/SelectionCircle.tsx", ["button"], ["components/styles/components/selection-circle.css"]),
  composite("Sidebar", "components/Sidebar.tsx", ["button"], ["components/styles/components/sidebar.css"]),
  composite("TaskRow", "components/TaskRow.tsx", ["div[role=option]"], ["components/styles/components/task-row.css"]),
  composite("FeedbackToastHost", "components/Toast.tsx", ["button"], ["components/styles/components/toast.css", "components/styles/components/notice-card.css"]),
  composite("Toast", "components/Toast.tsx", ["button"], ["components/styles/components/toast.css", "components/styles/components/notice-card.css"]),
  composite("ViewToggle", "components/ViewToggle.tsx", ["button"], ["components/styles/components/content.css"]),
  composite("WallpaperTile", "components/WallpaperTile.tsx", ["button"], ["components/styles/components/wallpaper-tile.css"]),
  composite("CollectionImportDialog", "components/import/CollectionImportDialog.tsx", ["button", "div[role=option]", "input"], ["components/import/collection-import.css", "components/styles/components/dialog.css", "components/styles/components/shared-controls.css"]),
  composite("ListItem", "components/ListItem.tsx", ["div[role=option]"], ["components/styles/components/dialog.css"]),
  composite("MediaStepButton", "components/MediaStepButton.tsx", ["button"], ["components/styles/components/media-step-button.css"]),
  composite("NavigationItem", "components/NavigationItem.tsx", ["button"], ["components/styles/components/sidebar.css"]),
  composite("Radio", "components/Radio.tsx", ["input"], ["components/styles/components/radio.css"]),
  composite("PosterCard", "components/works/PosterCard.tsx", ["article[role=option]", "button"], ["components/styles/components/works.css"]),
  composite("WorkPage", "components/works/WorkPage.tsx", ["button"], ["components/styles/components/work-page.css"]),
  composite("WorkReels", "components/works/WorkReels.tsx", ["button"], ["components/styles/components/works.css"]),
  composite("WorkStills", "components/works/WorkStills.tsx", ["button"], ["components/styles/components/works.css"]),
];

/** Sheets that hold the geometry of the other shared components (no native control of their
 *  own). A component whose geometry turns up in an unlisted sheet fails, and so does a sheet
 *  listed here that no longer holds any. */
export const COMPONENT_SHEETS: Readonly<Record<string, readonly string[]>> = {
  "components/AppShell.tsx": ["components/styles/components/content.css", "components/styles/components/shell.css"],
  "components/Avatar.tsx": ["components/styles/components/sidebar.css"],
  "components/BatchConfirmDialog.tsx": ["components/styles/components/dialog.css"],
  "components/BatchResultNotice.tsx": ["components/styles/components/notice-card.css"],
  "components/ConfirmDialog.tsx": ["components/styles/components/dialog.css"],
  "components/ContentHeader.tsx": ["components/styles/components/content.css", "components/styles/components/shared-controls.css"],
  // Only the native text fields inside the panel; the Dialog entry above owns the panel.
  "components/Dialog.tsx": ["components/styles/components/shared-controls.css"],
  "components/DriveMenu.tsx": ["components/styles/components/menu.css"],
  "components/FileList.tsx": ["components/styles/components/file-list.css"],
  "components/FilesBreadcrumbs.tsx": ["components/styles/components/content.css", "components/styles/components/shared-controls.css"],
  "components/FormField.tsx": ["components/styles/components/dialog.css", "components/styles/components/notice-card.css", "components/styles/components/shared-controls.css"],
  "components/InlineNotice.tsx": ["components/styles/components/notice-card.css"],
  "components/NavIndicator.tsx": ["components/styles/components/sidebar.css"],
  "components/OverlayScrim.tsx": ["components/styles/components/overlay-scrim.css"],
  "components/OrderedRuleList.tsx": ["components/styles/components/ordered-rule-list.css", "components/styles/components/shared-controls.css"],
  "components/PageHeader.tsx": ["components/styles/components/content.css"],
  "components/PinnedHeaderSlot.tsx": ["components/styles/components/content.css"],
  "components/ProgressBar.tsx": ["components/styles/components/progress.css"],
  "components/SelectionActionBar.tsx": ["components/styles/components/selection-bar.css"],
  "components/Spinner.tsx": ["components/styles/components/progress.css"],
  "components/StickyPageHeader.tsx": ["components/styles/components/sticky-page-header.css"],
  "components/TaskSummaryCard.tsx": ["components/styles/components/task-summary.css"],
  "components/Toolbar.tsx": ["components/styles/components/toolbar.css"],
  "components/TrashHeaderTools.tsx": ["components/styles/components/trash-header-tools.css"],
  "components/TrayAction.tsx": ["components/styles/components/selection-bar.css", "components/styles/components/shared-controls.css"],
  "components/states/LoadingState.tsx": ["components/styles/components/states.css"],
  "components/states/PageState.tsx": ["components/styles/components/content.css"],
  "components/usePathFolded.ts": ["components/styles/components/content.css"],
  "components/works/CoverImage.tsx": ["components/styles/components/works.css"],
  "components/works/PosterWall.tsx": ["components/styles/components/works.css"],
};

export const GEOMETRY_DEFS: readonly SharedControlDef[] = SHARED_CONTROLS.filter((def) => def.kind !== "composite");
export const CONTROL_DEFS: readonly SharedControlDef[] = SHARED_CONTROLS.filter((def) => def.kind === "control");
export const COMPOSITE_DEFS: readonly SharedControlDef[] = SHARED_CONTROLS.filter((def) => def.kind === "composite");

/** Names used as JSX tags or className owners in the CSS geometry guard. */
export const SHARED_COMPONENT_NAMES: readonly string[] = GEOMETRY_DEFS.map((def) => def.name);

/** Every tag text the inline guard must watch (controls only, as today). */
export const INLINE_TAGS: ReadonlySet<string> = new Set(
  CONTROL_DEFS.flatMap((def) => [def.name, ...(def.aliases ?? [])]),
);

function minimalPrefixBases(classes: readonly string[]): string[] {
  const sorted = [...new Set(classes)].sort();
  return sorted.filter((base) => !sorted.some((other) => other !== base && base.startsWith(`${other}-`)));
}

/** Minimal set of class bases whose `base`/`base-*` prefix match covers every
 *  registered geometry class (both controls and class owners). */
export const INLINE_CLASS_PREFIXES: readonly string[] = minimalPrefixBases(
  GEOMETRY_DEFS.flatMap((def) => def.classes),
);

/** Defining file -> class bases whose runtime placement the control owns itself. */
export const PLACEMENT_CLASSES: ReadonlyMap<string, ReadonlySet<string>> = new Map(
  CONTROL_DEFS
    .filter((def) => (def.placementOwned?.length ?? 0) > 0)
    .map((def) => [def.file as string, new Set(def.placementOwned as string[])]),
);

// ---------------------------------------------------------------------------
// TypeScript AST module graph (shared by both scans and the inventory guard).
// ---------------------------------------------------------------------------

export interface ImportOrigin {
  target: string;
  imported: string;
}

export interface ModuleInfo {
  file: string;
  sourceFile: ts.SourceFile;
  /** Local variable declarations: name -> every initializer (source order). */
  variables: Map<string, Array<{ pos: number; initializer: ts.Expression }>>;
  /** Imported local names -> origin module/export ("*" marks a namespace import). */
  imports: Map<string, ImportOrigin>;
  /** Locally exported names -> local binding text. */
  exportedLocals: Map<string, string>;
  /** `export const NAME = <expr>` initializers. */
  exportedVariables: Map<string, ts.Expression>;
  /** `export { A as B } from "./m"` / default re-exports: B -> {target, A}. */
  reexports: Map<string, ImportOrigin>;
  /** `export * from "./m"` targets. */
  starExports: string[];
  /** Top-level function declarations and classes by name. */
  functions: Map<string, ts.Node>;
}

export type ParsedModules = Map<string, ModuleInfo>;

function preserveNormalizer(file: string): string {
  return file.replaceAll("\\", "/").replace(/^\.\//, "");
}

export function resolveModuleFile(fromFile: string, specifier: string, modules: ParsedModules): string | undefined {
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

export function unwrapExpression(expression: ts.Expression): ts.Expression {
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

export function propertyNameText(name: ts.PropertyName | undefined): string | undefined {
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

/** Looks up the initializer of a local `const` so `className={cls}` is not a blind spot. */
export type IdentifierLookup = (name: string) => ts.Expression | undefined;

/** Every static string an expression can evaluate to (over-approximation for class names). */
export function staticStringsFromExpression(
  expression: ts.Expression,
  lookup: IdentifierLookup = () => undefined,
  seen: ReadonlySet<ts.Node> = new Set(),
): string[] {
  const node = unwrapExpression(expression);
  const read = (part: ts.Expression): string[] => staticStringsFromExpression(part, lookup, seen);
  if (ts.isStringLiteralLike(node)) return [node.text];
  if (ts.isIdentifier(node)) {
    const target = lookup(node.text);
    return target && !seen.has(target) ? staticStringsFromExpression(target, lookup, new Set([...seen, target])) : [];
  }
  if (ts.isTemplateExpression(node)) {
    return [node.head.text, ...node.templateSpans.flatMap((span) => [span.literal.text, ...read(span.expression)])];
  }
  // `a + b`, `on && "mp-x"`, `a ?? "mp-x"`, `a || "mp-x"`.
  if (ts.isBinaryExpression(node) && STRING_OPERATORS.has(node.operatorToken.kind)) return [...read(node.left), ...read(node.right)];
  if (ts.isConditionalExpression(node)) return [...read(node.whenTrue), ...read(node.whenFalse)];
  // `cx("mp-x", on && "mp-y")`, `["mp-x", extra].filter(Boolean).join(" ")`.
  if (ts.isArrayLiteralExpression(node)) return node.elements.flatMap(read);
  if (ts.isCallExpression(node)) return [node.expression, ...node.arguments].flatMap(read);
  if (ts.isPropertyAccessExpression(node)) return read(node.expression);
  return [];
}

const STRING_OPERATORS: ReadonlySet<ts.SyntaxKind> = new Set([
  ts.SyntaxKind.PlusToken,
  ts.SyntaxKind.AmpersandAmpersandToken,
  ts.SyntaxKind.BarBarToken,
  ts.SyntaxKind.QuestionQuestionToken,
]);

/** Lookup for the declarations visible before `pos` in one module. */
export function localLookup(info: ModuleInfo, pos: number): IdentifierLookup {
  return (name) => chooseVariable(info, name, pos);
}

export function parseModules(sources: SourceMap): ParsedModules {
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
      exportedLocals: new Map(),
      exportedVariables: new Map(),
      reexports: new Map(),
      starExports: [],
      functions: new Map(),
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
      const isExported = ts.canHaveModifiers(statement)
        && (ts.getModifiers(statement)?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword) ?? false);
      const isDefault = ts.canHaveModifiers(statement)
        && (ts.getModifiers(statement)?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword) ?? false);
      if (ts.isFunctionDeclaration(statement) && statement.name) {
        info.functions.set(statement.name.text, statement);
        if (isExported) info.exportedLocals.set(isDefault ? "default" : statement.name.text, statement.name.text);
      }
      if (ts.isClassDeclaration(statement) && statement.name) {
        info.functions.set(statement.name.text, statement);
        if (isExported) info.exportedLocals.set(isDefault ? "default" : statement.name.text, statement.name.text);
      }
      if (ts.isImportDeclaration(statement) && ts.isStringLiteral(statement.moduleSpecifier)) {
        const targetFile = resolveModuleFile(file, statement.moduleSpecifier.text, modules);
        if (!targetFile) continue;
        const clause = statement.importClause;
        if (!clause) continue;
        if (clause.name) {
          info.imports.set(clause.name.text, { target: targetFile, imported: "default" });
        }
        if (clause.namedBindings && ts.isNamespaceImport(clause.namedBindings)) {
          info.imports.set(clause.namedBindings.name.text, { target: targetFile, imported: "*" });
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
      if (ts.isExportDeclaration(statement)) {
        if (statement.moduleSpecifier && ts.isStringLiteral(statement.moduleSpecifier)) {
          const targetFile = resolveModuleFile(file, statement.moduleSpecifier.text, modules);
          if (!targetFile) continue;
          if (!statement.exportClause) {
            info.starExports.push(targetFile);
          } else if (ts.isNamedExports(statement.exportClause)) {
            for (const element of statement.exportClause.elements) {
              if (element.name.text === "type") continue;
              const imported = element.propertyName ? element.propertyName.getText(sourceFile) : element.name.text;
              info.reexports.set(element.name.text, { target: targetFile, imported });
            }
          }
        } else if (!statement.moduleSpecifier && statement.exportClause && ts.isNamedExports(statement.exportClause)) {
          for (const element of statement.exportClause.elements) {
            const local = element.propertyName ? element.propertyName.getText(sourceFile) : element.name.text;
            info.exportedLocals.set(element.name.text, local);
          }
        }
      }
      if (ts.isExportAssignment(statement)) {
        info.exportedLocals.set("default", ts.isIdentifier(statement.expression) ? statement.expression.text : "<expr>");
      }
    }
  }

  return modules;
}

/** Follow export/re-export chains to the defining module and local binding. */
export function resolveExportOrigin(
  modules: ParsedModules,
  file: string,
  exportName: string,
  seen: ReadonlySet<string> = new Set(),
): { info: ModuleInfo; local: string } | undefined {
  const key = `${file}#${exportName}`;
  if (seen.has(key)) return undefined;
  const nextSeen = new Set(seen);
  nextSeen.add(key);
  const info = modules.get(file);
  if (!info) return undefined;
  if (info.exportedVariables.has(exportName) && !info.exportedLocals.has(exportName)) {
    return { info, local: exportName };
  }
  if (info.exportedLocals.has(exportName)) {
    return { info, local: info.exportedLocals.get(exportName) as string };
  }
  if (info.reexports.has(exportName)) {
    const origin = info.reexports.get(exportName) as ImportOrigin;
    return resolveExportOrigin(modules, origin.target, origin.imported, nextSeen);
  }
  for (const star of info.starExports) {
    const found = resolveExportOrigin(modules, star, exportName, nextSeen);
    if (found) return found;
  }
  return undefined;
}

function chooseVariable(info: ModuleInfo, name: string, pos: number): ts.Expression | undefined {
  const list = info.variables.get(name);
  if (!list || list.length === 0) return undefined;
  const before = list.filter((entry) => entry.pos <= pos);
  const chosen = before.length > 0 ? before[before.length - 1] : list[0];
  return chosen?.initializer;
}

export interface ResolvedExpression {
  expression: ts.Expression;
  module: ModuleInfo;
  seen: ReadonlySet<string>;
}

export function resolveIdentifier(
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

export function resolvePropertyAccess(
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

/**
 * Canonical component name for a JSX tag: follows import aliases (`Button as Cta`),
 * namespace references (`ui.Button`), barrel re-export chains and local `const X = Button`
 * aliases. Falls back to the raw tag text when unresolvable so synthetic sources and
 * same-name local components keep today's matching behaviour.
 */
export function resolveTagName(
  node: ts.JsxOpeningLikeElement,
  info: ModuleInfo,
  modules: ParsedModules,
): string {
  const tagName = node.tagName;
  if (ts.isIdentifier(tagName)) {
    const imported = info.imports.get(tagName.text);
    if (imported && imported.imported !== "*") {
      const origin = resolveExportOrigin(modules, imported.target, imported.imported);
      if (origin) return origin.local;
    }
    if (!imported && !info.functions.has(tagName.text) && !info.variables.has(tagName.text)) {
      return tagName.text;
    }
    if (!imported) {
      // Local alias: `const Cta = Button;` (imports win above).
      const initializer = info.variables.get(tagName.text)?.[0]?.initializer;
      if (initializer && ts.isIdentifier(unwrapExpression(initializer))) {
        return resolveTagNameLikeIdentifier(unwrapExpression(initializer) as ts.Identifier, info, modules);
      }
      if (initializer) {
        const origin = originOfComponentExpression(unwrapExpression(initializer), info, modules, new Set());
        if (origin) return origin.local;
      }
    }
    return tagName.text;
  }
  if (ts.isPropertyAccessExpression(tagName)) {
    const ns = tagName.expression;
    if (ts.isIdentifier(ns)) {
      const origin = info.imports.get(ns.text);
      if (origin && origin.imported === "*") {
        const found = resolveExportOrigin(modules, origin.target, tagName.name.text);
        if (found) return found.local;
      }
      // Local namespace object: `const ui = { Button: ButtonImpl }` is rare; keep raw.
    }
    return tagName.getText(info.sourceFile);
  }
  return tagName.getText(info.sourceFile);
}

function resolveTagNameLikeIdentifier(
  identifier: ts.Identifier,
  info: ModuleInfo,
  modules: ParsedModules,
): string {
  const imported = info.imports.get(identifier.text);
  if (imported && imported.imported !== "*") {
    const origin = resolveExportOrigin(modules, imported.target, imported.imported);
    if (origin) return origin.local;
  }
  return identifier.text;
}

function isComponentWrapperCall(node: ts.CallExpression): boolean {
  const callee = node.expression;
  if (ts.isIdentifier(callee)) return callee.text === "memo" || callee.text === "forwardRef";
  if (ts.isPropertyAccessExpression(callee)) return callee.name.text === "memo" || callee.name.text === "forwardRef";
  return false;
}

/** Unwrap memo()/forwardRef()/Object.assign() to the underlying function node. */
export function originOfComponentExpression(
  node: ts.Node,
  info: ModuleInfo,
  modules: ParsedModules,
  seen: ReadonlySet<string>,
): { info: ModuleInfo; local: string; node: ts.Node } | undefined {
  if (ts.isIdentifier(node)) {
    const key = `${info.file}#${node.text}`;
    if (seen.has(key)) return undefined;
    const nextSeen = new Set(seen);
    nextSeen.add(key);
    const imported = info.imports.get(node.text);
    if (imported && imported.imported !== "*") {
      const origin = resolveExportOrigin(modules, imported.target, imported.imported);
      if (origin) {
        const declaration = origin.info.functions.get(origin.local);
        if (declaration) return { info: origin.info, local: origin.local, node: declaration };
        const initializer = origin.info.variables.get(origin.local)?.[0]?.initializer;
        if (initializer) return originOfComponentExpression(unwrapExpression(initializer), origin.info, modules, nextSeen);
      }
    }
    if (info.functions.has(node.text)) {
      return { info, local: node.text, node: info.functions.get(node.text) as ts.Node };
    }
    const initializer = info.variables.get(node.text)?.[0]?.initializer;
    if (initializer) return originOfComponentExpression(unwrapExpression(initializer), info, modules, nextSeen);
    const exportedVariable = info.exportedVariables.get(node.text);
    if (exportedVariable) return originOfComponentExpression(unwrapExpression(exportedVariable), info, modules, nextSeen);
    return undefined;
  }
  if (ts.isFunctionDeclaration(node) || ts.isArrowFunction(node) || ts.isFunctionExpression(node)) {
    return { info, local: "", node };
  }
  if (ts.isCallExpression(node)) {
    if (isComponentWrapperCall(node)) {
      const inner = node.arguments[0];
      if (inner) {
        const resolved = originOfComponentExpression(unwrapExpression(inner), info, modules, seen);
        if (resolved) return resolved;
        if (ts.isFunctionExpression(inner) || ts.isArrowFunction(inner)) return { info, local: "", node: inner };
      }
      return undefined;
    }
    const callee = node.expression;
    if (ts.isPropertyAccessExpression(callee) && ts.isIdentifier(callee.expression) && callee.expression.text === "Object" && callee.name.text === "assign") {
      const root = node.arguments[0];
      if (root) return originOfComponentExpression(unwrapExpression(root), info, modules, seen);
    }
    return undefined;
  }
  if (ts.isAsExpression(node) || ts.isSatisfiesExpression(node)) return originOfComponentExpression(node.expression, info, modules, seen);
  return undefined;
}

// ---------------------------------------------------------------------------
// Interactive-primitive discovery over components/ exports (TS AST).
// A shared component is "interactive" when its own module renders a native
// interactive element (button/input/select/textarea or a role=control element),
// directly or through a same-file local helper. Rendering only another module's
// component (e.g. HeaderActionButton inside SelectAllButton) delegates ownership
// to that actual child and is not a new primitive.
// ---------------------------------------------------------------------------

const NATIVE_INTERACTIVE = new Set(["button", "input", "select", "textarea"]);
const ROLE_INTERACTIVE = new Set(["button", "checkbox", "radio", "switch", "tab", "menuitem", "option", "slider"]);

export interface DiscoveredPrimitive {
  /** Canonical export name at the defining module. */
  name: string;
  file: string;
  /** Re-export aliases seen across components/ (barrel `A as B`, renames). */
  aliases: string[];
  /** Sorted native interactive tags rendered by this component's own module. */
  nativeTags: string[];
  /** Sorted mp-* classes attached to those native elements. */
  classes: string[];
}

function allExportNames(modules: ParsedModules, file: string, seen: Set<string>): Map<string, { info: ModuleInfo; local: string }> {
  const out = new Map<string, { info: ModuleInfo; local: string }>();
  if (seen.has(file)) return out;
  seen.add(file);
  const info = modules.get(file);
  if (!info) return out;
  for (const [name, local] of info.exportedLocals) out.set(name, { info, local });
  for (const name of info.exportedVariables.keys()) out.set(name, { info, local: name });
  for (const name of info.reexports.keys()) {
    const origin = resolveExportOrigin(modules, file, name);
    if (origin) out.set(name, origin);
  }
  for (const star of info.starExports) {
    for (const [name, origin] of allExportNames(modules, star, new Set(seen))) {
      if (!out.has(name)) out.set(name, origin);
    }
  }
  return out;
}

function classNameMpTokens(node: ts.JsxOpeningLikeElement, info: ModuleInfo): string[] {
  for (const attribute of node.attributes.properties) {
    if (!ts.isJsxAttribute(attribute)) continue;
    const attrName = attribute.name.getText(info.sourceFile);
    if (attrName !== "className" && attrName !== "class") continue;
    const initializer = attribute.initializer;
    let expression: ts.Expression | undefined;
    if (initializer && ts.isStringLiteral(initializer)) expression = initializer;
    else if (initializer && ts.isJsxExpression(initializer) && initializer.expression) expression = initializer.expression;
    if (!expression) continue;
    const tokens: string[] = [];
    for (const value of staticStringsFromExpression(expression)) {
      for (const token of value.split(/[\s]+/)) {
        if (/^mp-[A-Za-z][\w-]*$/.test(token)) tokens.push(token);
      }
    }
    return tokens;
  }
  return [];
}

function roleAttributeValue(node: ts.JsxOpeningLikeElement, info: ModuleInfo): string | undefined {
  for (const attribute of node.attributes.properties) {
    if (!ts.isJsxAttribute(attribute)) continue;
    if (attribute.name.getText(info.sourceFile) !== "role") continue;
    const initializer = attribute.initializer;
    if (initializer && ts.isStringLiteral(initializer)) return initializer.text;
    if (initializer && ts.isJsxExpression(initializer) && initializer.expression && ts.isStringLiteralLike(initializer.expression)) {
      return initializer.expression.text;
    }
    if (initializer && ts.isJsxExpression(initializer) && initializer.expression
      && ts.isConditionalExpression(initializer.expression)) {
      const { whenTrue, whenFalse } = initializer.expression;
      return [whenTrue, whenFalse]
        .filter(ts.isStringLiteralLike)
        .map((value) => value.text)
        .find((value) => ROLE_INTERACTIVE.has(value));
    }
    return undefined;
  }
  return undefined;
}

interface ScanResult {
  native: Set<string>;
  classes: Set<string>;
  delegates: Set<string>;
}

function scanComponentTree(
  modules: ParsedModules,
  info: ModuleInfo,
  root: ts.Node,
  result: ScanResult,
  visited: Set<string>,
): void {
  const visit = (node: ts.Node): void => {
    if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
      const element = node as ts.JsxOpeningLikeElement;
      const tagName = element.tagName;
      if (ts.isIdentifier(tagName)) {
        const text = tagName.text;
        if (NATIVE_INTERACTIVE.has(text)) {
          result.native.add(text);
          for (const cls of classNameMpTokens(element, info)) result.classes.add(cls);
        } else if (/^[a-z]/.test(text)) {
          const role = roleAttributeValue(element, info);
          if (role && ROLE_INTERACTIVE.has(role)) {
            result.native.add(`${text}[role=${role}]`);
            for (const cls of classNameMpTokens(element, info)) result.classes.add(cls);
          }
        } else {
          const origin = originOfComponentExpression(ts.factory.createIdentifier(text), info, modules, new Set());
          if (origin && origin.info.file === info.file && origin.node !== root) {
            const key = `${info.file}#${origin.local || text}`;
            if (!visited.has(key)) {
              visited.add(key);
              scanComponentTree(modules, origin.info, origin.node, result, visited);
              visited.delete(key);
            }
          } else if (origin && origin.info.file !== info.file) {
            result.delegates.add(origin.local || resolveTagName(element, info, modules));
          } else {
            result.delegates.add(text);
          }
        }
      } else if (ts.isPropertyAccessExpression(tagName)) {
        const canonical = resolveTagName(element, info, modules);
        if (NATIVE_INTERACTIVE.has(canonical)) {
          result.native.add(canonical);
          for (const cls of classNameMpTokens(element, info)) result.classes.add(cls);
        } else {
          result.delegates.add(canonical);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(root);
}

/** Discover every interactive component exported from modules under `components/`. */
export function discoverInteractiveComponents(sources: SourceMap, modules: ParsedModules = parseModules(sources)): DiscoveredPrimitive[] {
  const definitions = new Map<string, DiscoveredPrimitive>();
  const componentFiles = [...modules.keys()].filter((file) => file.startsWith("components/") && file.endsWith(".tsx"));

  for (const file of componentFiles) {
    const exports = allExportNames(modules, file, new Set());
    for (const [exportName, origin] of exports) {
      if (!/^[A-Z][A-Za-z0-9]*$/.test(exportName)) continue;
      const variableInit = origin.info.variables.get(origin.local)?.[0]?.initializer;
      const exportedInit = origin.info.exportedVariables.get(origin.local);
      const declaration = origin.info.functions.get(origin.local)
        ?? (exportedInit ? unwrapExpression(exportedInit) : undefined)
        ?? (variableInit ? unwrapExpression(variableInit) : undefined);
      if (!declaration) continue;
      const resolved = originOfComponentExpression(declaration, origin.info, modules, new Set());
      const fn = resolved?.node;
      if (!fn || (!ts.isFunctionDeclaration(fn) && !ts.isArrowFunction(fn) && !ts.isFunctionExpression(fn))) continue;
      const key = `${origin.info.file}#${origin.local}`;
      let entry = definitions.get(key);
      if (!entry) {
        const result: ScanResult = { native: new Set(), classes: new Set(), delegates: new Set() };
        scanComponentTree(modules, origin.info, fn, result, new Set([key]));
        entry = {
          name: origin.local,
          file: origin.info.file,
          aliases: [],
          nativeTags: [...result.native].sort(),
          classes: [...result.classes].sort(),
        };
        definitions.set(key, entry);
      }
      if (exportName !== entry.name && !entry.aliases.includes(exportName)) entry.aliases.push(exportName);
    }
  }

  // Barrel aliases declared outside the definition pass (index.ts re-exports).
  for (const file of [...modules.keys()].filter((f) => f.startsWith("components/") && f.endsWith(".ts") && !f.endsWith(".tsx"))) {
    for (const [exportName, origin] of allExportNames(modules, file, new Set())) {
      const key = `${origin.info.file}#${origin.local}`;
      const entry = definitions.get(key);
      if (entry && exportName !== entry.name && !entry.aliases.includes(exportName)) entry.aliases.push(exportName);
    }
  }

  return [...definitions.values()]
    .filter((entry) => entry.nativeTags.length > 0)
    .sort((a, b) => `${a.file}#${a.name}`.localeCompare(`${b.file}#${b.name}`));
}

/** Exported components no app module imports, so nobody notices when they fall behind.
 *  `lazy(() => import("./m").then((m) => m.Page))` counts as a use. */
export function findUnusedComponents(modules: ParsedModules): string[] {
  const used = new Set<string>();
  const use = (file: string, name: string): void => {
    const origin = resolveExportOrigin(modules, file, name);
    if (origin) used.add(`${origin.info.file}#${origin.local}`);
  };
  for (const info of modules.values()) {
    for (const { target, imported } of info.imports.values()) if (imported !== "*") use(target, imported);
    const lazyTargets: string[] = [];
    const members = new Set<string>(["default"]);
    const visit = (node: ts.Node): void => {
      if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
        const [specifier] = node.arguments;
        const target = specifier && ts.isStringLiteralLike(specifier) ? resolveModuleFile(info.file, specifier.text, modules) : undefined;
        if (target) lazyTargets.push(target);
      }
      if (ts.isPropertyAccessExpression(node)) {
        members.add(node.name.text);
        const namespace = ts.isIdentifier(node.expression) ? info.imports.get(node.expression.text) : undefined;
        if (namespace?.imported === "*") use(namespace.target, node.name.text);
      }
      if (ts.isBindingElement(node)) {
        const member = (node.propertyName ?? node.name).getText(info.sourceFile);
        members.add(member);
        // `const { Toggle } = ui;` on a namespace import.
        const source = ts.isVariableDeclaration(node.parent.parent) ? node.parent.parent.initializer : undefined;
        const namespace = source && ts.isIdentifier(source) ? info.imports.get(source.text) : undefined;
        if (namespace?.imported === "*") use(namespace.target, member);
      }
      ts.forEachChild(node, visit);
    };
    visit(info.sourceFile);
    for (const target of lazyTargets) for (const member of members) use(target, member);
  }
  const unused: string[] = [];
  for (const info of modules.values()) {
    if (!info.file.endsWith(".tsx")) continue;
    for (const [name, local] of info.exportedLocals) {
      const key = `${info.file}#${local}`;
      if (/^(?:default|[A-Z][A-Za-z0-9]*)$/.test(name) && !used.has(key)) unused.push(key);
    }
    for (const name of info.exportedVariables.keys()) {
      const key = `${info.file}#${name}`;
      if (/^[A-Z][a-zA-Z0-9]*[a-z][A-Za-z0-9]*$/.test(name) && !used.has(key)) unused.push(key);
    }
  }
  return [...new Set(unused)].sort();
}

/** Component names defined by more than one module under components/. */
export function findDuplicateComponents(modules: ParsedModules): string[] {
  const homes = new Map<string, Set<string>>();
  for (const info of modules.values()) {
    if (!info.file.startsWith("components/") || !info.file.endsWith(".tsx")) continue;
    for (const local of [...info.exportedLocals.values(), ...info.exportedVariables.keys()]) {
      if (!/^[A-Z][a-zA-Z0-9]*[a-z][A-Za-z0-9]*$/.test(local) || info.imports.has(local)) continue;
      homes.set(local, (homes.get(local) ?? new Set<string>()).add(info.file));
    }
  }
  return [...homes].filter(([, files]) => files.size > 1).map(([name, files]) => `${name}: ${[...files].sort().join(", ")}`).sort();
}

// ---------------------------------------------------------------------------
// Registry validation (inventory guard).
// ---------------------------------------------------------------------------

export interface RegistryIssue {
  kind: "unclassified" | "stale-composite" | "drift" | "sheet-missing" | "export-missing" | "duplicate" | "alias-conflict";
  entry: string;
  message: string;
}

export function validateRegistry(
  modules: ParsedModules,
  discovered: readonly DiscoveredPrimitive[],
  sheetExists: (file: string) => boolean,
): RegistryIssue[] {
  const issues: RegistryIssue[] = [];
  const seenKeys = new Set<string>();
  // One name, one component: a second Toggle would be matched as the first one.
  const guardedOwners = new Map<string, string>();
  for (const def of SHARED_CONTROLS) {
    for (const name of [def.name, ...(def.aliases ?? [])]) {
      const previous = guardedOwners.get(name);
      if (previous && previous !== def.file) {
        issues.push({ kind: "duplicate", entry: name, message: `registry name ${name} claimed by ${previous} and ${def.file ?? def.name}` });
      }
      guardedOwners.set(name, def.file ?? def.name);
    }
  }

  for (const def of SHARED_CONTROLS) {
    if (def.file === undefined && def.kind !== "class-owner") {
      issues.push({ kind: "drift", entry: def.name, message: `${def.name}: non class-owner registry entries must declare file` });
    }
    for (const sheet of def.ownSheets) {
      if (!sheetExists(sheet)) {
        issues.push({ kind: "sheet-missing", entry: def.name, message: `${def.name}: owner sheet ${sheet} does not exist` });
      }
    }
    if (def.file) {
      const origin = resolveExportOrigin(modules, def.file, def.name);
      if (!origin) {
        issues.push({ kind: "export-missing", entry: def.name, message: `${def.name}: ${def.file} no longer exports it (update or remove the entry)` });
      }
      const expectedKey = `${def.file}#${def.name}`;
      if (seenKeys.has(expectedKey)) {
        issues.push({ kind: "duplicate", entry: expectedKey, message: `duplicate registry entry ${expectedKey}` });
      }
      seenKeys.add(expectedKey);
    }
  }

  for (const entry of discovered) {
    const def = SHARED_CONTROLS.find((candidate) => candidate.file === entry.file && candidate.name === entry.name);
    if (!def) {
      issues.push({
        kind: "unclassified",
        entry: `${entry.file}#${entry.name}`,
        message: `new shared interactive primitive ${entry.name} (${entry.file}) renders ${entry.nativeTags.join(", ")} [classes: ${entry.classes.join(", ") || "none"}] - classify it as control or composite in cons-r16-registry.ts`,
      });
      continue;
    }
    if (def.kind === "composite") {
      const frozen = [...(def.nativeTags ?? [])].sort().join(",");
      const actual = [...entry.nativeTags].sort().join(",");
      if (frozen !== actual) {
        issues.push({ kind: "drift", entry: `${def.file}#${def.name}`, message: `composite ${def.name} renders [${actual}] but registry declares [${frozen}]` });
      }
      const aliasesFrozen = new Set(def.aliases ?? []);
      for (const alias of entry.aliases) {
        if (!aliasesFrozen.has(alias)) {
          issues.push({ kind: "drift", entry: `${def.file}#${def.name}`, message: `composite ${def.name} is re-exported as "${alias}" - record the alias` });
        }
      }
    }
  }

  for (const def of COMPOSITE_DEFS) {
    const stillThere = discovered.some((entry) => entry.file === def.file && entry.name === def.name);
    if (!stillThere) {
      issues.push({ kind: "stale-composite", entry: `${def.file}#${def.name}`, message: `composite ${def.name} no longer renders a native interactive element - remove or reclassify the entry` });
    }
  }

  return issues.sort((a, b) => `${a.kind}|${a.entry}`.localeCompare(`${b.kind}|${b.entry}`));
}
