import fs from "node:fs";
import path from "node:path";
import postcss, { type Declaration, type Root, type Rule } from "postcss";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { lastCompound, loadJsonArrayDir, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";
import {
  GEOMETRY_DEFS,
  localLookup,
  parseModules,
  resolveTagName,
  staticStringsFromExpression,
  type ModuleInfo,
  type SharedControlDef,
} from "./cons-r16-registry";

// CONS-R16: shared control geometry belongs to the components. Page/feature
// stylesheets may only change layout (margin, gap, flex, alignment, container
// width, display); the guarded properties must live in the component sheets.
// The control registry is shared with the inline guard in `cons-r16-registry.ts`
// (single source of truth, G26-U). Exceptions live in allowlists/cons-r16/
// <folder>.json with a reason and the user's agreement date.

const ALLOWLIST_DIR = path.join(import.meta.dirname, "allowlists", "cons-r16");

const GUARDED_PROPERTY = /^(height|min-height|max-height|font-size|font-weight|box-shadow)$|^(padding|border|background)/;

const SHARED_CONTROLS: readonly SharedControlDef[] = GEOMETRY_DEFS;
const SHARED_COMPONENTS: readonly string[] = SHARED_CONTROLS.map((def) => def.name);

const UTILITY_CLASSES = new Set(["mp-lit", "mp-press", "mp-glass"]);
const RAW_FORM_ELEMENTS = new Set(["input", "select", "textarea"]);

export interface GeometryAllowlistEntry {
  file: string;
  selector: string;
  property: string;
  reason: string;
  ruling: string;
}

export interface GeometryViolation {
  file: string;
  selector: string;
  property: string;
  value: string;
}

/** Every mp-* className passed to one of the shared control components. */
export function collectSharedComponentClassNames(tsxSources: SourceMap): Set<string> {
  return new Set(collectSharedComponentClassOwners(tsxSources).keys());
}

/** className token -> shared control components that receive it (used to find the owning sheet).
 *  AST-based: covers import aliases (`Button as Cta`), namespace tags (`ui.Button`), barrel
 *  re-export chains and local `const X = Button` aliases; raw tag text is the fallback. */
export function collectSharedComponentClassOwners(tsxSources: SourceMap): Map<string, Set<string>> {
  const owners = new Map<string, Set<string>>();
  const modules = parseModules(tsxSources);
  const names = new Set(SHARED_COMPONENTS);
  const add = (token: string, component: string): void => {
    if (UTILITY_CLASSES.has(token)) return;
    const set = owners.get(token) ?? new Set<string>();
    set.add(component);
    owners.set(token, set);
  };
  const classValueTokens = (expression: ts.Expression, info: ModuleInfo): string[] => {
    const out: string[] = [];
    for (const value of staticStringsFromExpression(expression, localLookup(info, expression.getStart(info.sourceFile)))) {
      for (const token of value.split(/\s+/)) {
        if (/^mp-[A-Za-z][\w-]*$/.test(token)) out.push(token);
      }
    }
    return out;
  };
  for (const info of modules.values()) {
    if (!info.file.endsWith(".tsx")) continue;
    const { sourceFile } = info;
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        const canonical = resolveTagName(node, info, modules);
        if (names.has(canonical)) {
          for (const attribute of node.attributes.properties) {
            if (!ts.isJsxAttribute(attribute)) continue;
            const attrName = attribute.name.getText(sourceFile);
            if (attrName !== "className") continue;
            const initializer = attribute.initializer;
            let expression: ts.Expression | undefined;
            if (initializer && ts.isStringLiteral(initializer)) expression = initializer;
            else if (initializer && ts.isJsxExpression(initializer) && initializer.expression) expression = initializer.expression;
            if (expression) for (const token of classValueTokens(expression, info)) add(token, canonical);
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return owners;
}

/** Class tokens a selector can match, including `[class~="x"]`. A partial matcher
 *  (`*=`, `^=`, `$=`, `|=`) yields every known class its value can hit. */
function selectorClassTokens(selector: string, known: Iterable<string> = []): string[] {
  const plain = selector.replace(/\\([^0-9a-fA-F])/g, "$1");
  const tokens = [...plain.matchAll(/\.([A-Za-z_][\w-]*)/g)].map((match) => match[1] as string);
  // `:not([class*="mp-btn"])` leaves the control out, it does not reach it.
  for (const match of plain.replace(/:not\([^)]*\)/g, "").matchAll(/\[\s*class\s*([~|^$*]?)=\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]+))/g)) {
    const value = match[2] ?? match[3] ?? match[4] ?? "";
    if (match[1] === "" || match[1] === "~") tokens.push(...value.split(/\s+/).filter(Boolean));
    else if (value) tokens.push(...[...known].filter((name) => name.includes(value) || value.includes(name)));
  }
  return tokens;
}

const CONTROL_CLASSES: readonly string[] = SHARED_CONTROLS.flatMap((control) => control.classes);

/** Own selectors prefixed by the enclosing rules, so `.mp-btn { &.x {} }` keeps its owner. */
function nestedSelectors(rule: Rule): string[] {
  let prefix = "";
  for (let parent = rule.parent; parent && parent.type === "rule"; parent = parent.parent) {
    prefix = `${(parent as Rule).selector} ${prefix}`;
  }
  return rule.selectors.map((selector) => `${prefix}${selector}`);
}

function tokenMatchesClass(token: string, base: string): boolean {
  return token === base || token.startsWith(`${base}--`);
}

function lastCompoundElement(selector: string): string | null {
  const compound = lastCompound(selector);
  const match = /^([A-Za-z][\w-]*)/.exec(compound);
  return match ? (match[1] as string).toLowerCase() : null;
}

function controlsForSelector(
  selector: string,
  ownerMap: ReadonlyMap<string, ReadonlySet<string>>,
): Set<string> {
  const controls = new Set<string>();
  for (const token of selectorClassTokens(selector, [...CONTROL_CLASSES, ...ownerMap.keys()])) {
    let matchedBase = false;
    for (const control of SHARED_CONTROLS) {
      if (control.classes.some((base) => tokenMatchesClass(token, base))) {
        controls.add(control.name);
        matchedBase = true;
      }
    }
    if (!matchedBase) {
      for (const owner of ownerMap.get(token) ?? []) controls.add(owner);
    }
  }
  // The panel scopes native text fields. Its own geometry and other controls stay guarded.
  const target = lastCompound(selector);
  const panelField = /\.mp-dialog-panel(?:\s+|\s*>\s*)$/.test(selector.slice(0, -target.length))
    && /^(?:textarea|input\[type=["']text["']\])(?::|$)/.test(target);
  if (panelField && controls.delete("Dialog")) controls.add("Input");
  if (controls.size === 0 && RAW_FORM_ELEMENTS.has(lastCompoundElement(selector) ?? "")) {
    controls.add("Input");
  }
  return controls;
}

function isOwnSheetFor(file: string, controls: ReadonlySet<string>): boolean {
  return [...controls].every((control) =>
    SHARED_CONTROLS.find((def) => def.name === control)?.ownSheets.includes(file) ?? false);
}

function declaresGeometry(declaration: Declaration): boolean {
  return GUARDED_PROPERTY.test(declaration.prop.toLowerCase());
}

/** Pure scan shared by the guard and its self-test. */
export function findGeometryOverrides(
  sources: SourceMap,
  sharedComponentClassOwners: ReadonlyMap<string, ReadonlySet<string>> = new Map(),
): GeometryViolation[] {
  const violations: GeometryViolation[] = [];
  for (const [file, css] of sources) {
    let root: Root;
    try {
      root = postcss.parse(css, { from: file });
    } catch (error) {
      violations.push({
        file,
        selector: "<parse-error>",
        property: "parse-error",
        value: error instanceof Error ? error.message : String(error),
      });
      continue;
    }
    root.walkRules((rule: Rule) => {
      const selectors = nestedSelectors(rule).filter((selector) => {
        const controls = controlsForSelector(selector, sharedComponentClassOwners);
        // Pages may not render a raw <button> (raw-controls guard), so a `button`
        // selector there always restyles a shared control.
        if (controls.size === 0 && /^(?:features|app)\//.test(file) && lastCompoundElement(selector) === "button") {
          controls.add("ActionButton");
        }
        return controls.size > 0 && !isOwnSheetFor(file, controls);
      });
      if (selectors.length === 0) return;
      rule.walkDecls((declaration) => {
        if (!declaresGeometry(declaration)) return;
        for (const selector of selectors) {
          violations.push({ file, selector, property: declaration.prop, value: declaration.value });
        }
      });
    });
  }
  return violations.sort((a, b) =>
    `${a.file}|${a.selector}|${a.property}`.localeCompare(`${b.file}|${b.selector}|${b.property}`));
}

function loadAllowlist(): GeometryAllowlistEntry[] {
  const entries = loadJsonArrayDir<GeometryAllowlistEntry>(ALLOWLIST_DIR);
  const errors: string[] = [];
  for (const entry of entries) {
    if (!entry.reason || !entry.ruling) errors.push(`allowlist entry ${entry.file} ${entry.selector} ${entry.property} lacks reason/ruling`);
  }
  if (errors.length) throw new Error(errors.join("\n"));
  return entries;
}

function allCssSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
}

function tsxSources(): SourceMap {
  // .ts barrel files join so import aliases and re-export chains resolve.
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"]));
}

export function evaluateGeometry(violations: readonly GeometryViolation[], allowlist: readonly GeometryAllowlistEntry[]): string[] {
  const allowed = new Set(allowlist.map((entry) => `${entry.file}|${entry.selector}|${entry.property}`));
  const errors = violations
    .filter((violation) => !allowed.has(`${violation.file}|${violation.selector}|${violation.property}`))
    .map((violation) => `${violation.file}: ${violation.selector} overrides ${violation.property}: ${violation.value}`);
  for (const entry of allowlist) {
    const key = `${entry.file}|${entry.selector}|${entry.property}`;
    if (!violations.some((violation) => `${violation.file}|${violation.selector}|${violation.property}` === key)) {
      errors.push(`stale allowlist entry ${entry.file}: ${entry.selector} ${entry.property}`);
    }
  }
  return errors.sort();
}

describe("cons_r16_control_geometry", () => {
  it.each(["ActionButton", "MenuItem", "TabButton", "FilterChip", "Textarea"])(
    "guards custom %s classes outside their owning sheet",
    (tag) => {
      const tsx = new Map([["features/Demo.tsx", `<${tag} className="mp-demo" />`]]);
      const css = new Map([["features/demo.css", ".mp-demo { padding: 4px; width: 50%; }"]]);
      expect(findGeometryOverrides(css, collectSharedComponentClassOwners(tsx))).toEqual([
        expect.objectContaining({ selector: ".mp-demo", property: "padding" }),
      ]);
    },
  );

  it("detects a shared-control geometry override and ignores layout-only rules", () => {
    const sample: SourceMap = new Map([[
      "features/demo.css",
      [
        ".mp-btn { height: 40px; }",
        ".mp-filter-chip { padding-inline: 12px; }",
        ".mp-segmented-item { font-size: 13px; }",
        ".mp-library-list { margin: 0; display: flex; gap: 8px; }",
        ".mp-btn { margin-left: auto; width: 100%; }",
      ].join("\n"),
    ]]);
    const violations = findGeometryOverrides(sample);
    expect(violations).toEqual([
      { file: "features/demo.css", selector: ".mp-btn", property: "height", value: "40px" },
      { file: "features/demo.css", selector: ".mp-filter-chip", property: "padding-inline", value: "12px" },
      { file: "features/demo.css", selector: ".mp-segmented-item", property: "font-size", value: "13px" },
    ]);
  });

  it("lets a documented allowlist entry suppress exactly its own violation", () => {
    const sample: SourceMap = new Map([["features/demo.css", ".mp-btn { height: 40px; }"]]);
    const violations = findGeometryOverrides(sample);
    const allowlist: GeometryAllowlistEntry[] = [{
      file: "features/demo.css", selector: ".mp-btn", property: "height",
      reason: "self-test", ruling: "CONS-R16 self-test",
    }];
    expect(evaluateGeometry(violations, allowlist)).toEqual([]);
    expect(evaluateGeometry(violations, [])).toHaveLength(1);
    expect(evaluateGeometry([], allowlist)).toEqual(["stale allowlist entry features/demo.css: .mp-btn height"]);
  });

  it("cons_r16_geometry_guard_catches_custom_class_on_shared_component", () => {
    const css: SourceMap = new Map([[
      "features/demo.css",
      [
        ".mp-x { height: 24px; }",
        ".mp-collection-icon-btn { width: 24px; height: 24px; border-radius: 6px; }",
        ".mp-collection-menu-trigger { height: 26px; font-size: 18px; }",
        ".mp-batch-item-remove { height: 26px; }",
      ].join("\n"),
    ]]);
    const tsx: SourceMap = new Map([["features/Demo.tsx", [
      '<IconButton size="sm" className="mp-x">x</IconButton>',
      '<IconButton size="sm" className="mp-collection-icon-btn">x</IconButton>',
      '<IconButton className="mp-collection-menu-trigger">x</IconButton>',
      '<IconButton size="sm" className="mp-batch-item-remove">x</IconButton>',
    ].join("\n")]]);
    const violations = findGeometryOverrides(css, collectSharedComponentClassOwners(tsx));
    expect(violations).toEqual(expect.arrayContaining([
      expect.objectContaining({ selector: ".mp-x", property: "height", value: "24px" }),
      expect.objectContaining({ selector: ".mp-collection-icon-btn", property: "height", value: "24px" }),
      expect.objectContaining({ selector: ".mp-collection-menu-trigger", property: "height", value: "26px" }),
      expect.objectContaining({ selector: ".mp-batch-item-remove", property: "height", value: "26px" }),
    ]));
  });

  it("cons_r16_css_attribute_selectors_and_nesting_reach_shared_controls", () => {
    const owners = new Map([["mp-demo-cta", new Set(["Button"])]]);
    const hits = (css: string) => findGeometryOverrides(new Map([["features/demo.css", css]]), owners).length;
    for (const css of [
      '.mp-page [class~="mp-btn"] { height: 40px; }',
      ".mp-page [class*='mp-btn'] { padding: 2px; }",
      ".mp-page [class^=mp-demo-c] { border: 0; }",
      '[class="mp-demo-cta"] { font-size: 10px; }',
      ".mp\\-btn { height: 40px; }",
      ".mp-page { .mp-btn { height: 40px; } }",
      ".mp-page { .mp-demo-cta { background: red; } }",
      ".mp-page nav button:hover { background: red; }",
      '.mp-page button:not([class*="mp-btn"]) { border: 0; }',
    ]) expect(hits(css), css).toBe(1);
    expect(hits(".mp-demo-cta { &.is-on { background: red; } }")).toBeGreaterThan(0);
    expect(findGeometryOverrides(new Map([["components/styles/components/menu.css", ".mp-drive-menu button { height: 32px; }"]]), owners)).toEqual([]);
    expect(hits('.mp-page [class*="mp-zebra"] { height: 40px; }')).toBe(0);
    expect(hits('.mp-page [class~="mp-btn"] { margin: 4px; }')).toBe(0);
  });

  it("cons_r16_owner_scan_reads_conditional_array_and_helper_class_names", () => {
    const owners = collectSharedComponentClassOwners(new Map([["features/Demo.tsx", [
      "export function Demo({ on, extra }: Props) {",
      '  const cls = on ? "mp-demo-const-a" : "mp-demo-const-b";',
      "  return <>",
      '    <Button className={on && "mp-demo-and"} />',
      '    <Button className={extra ?? "mp-demo-fallback"} />',
      '    <Button className={cx("mp-demo-call", on && "mp-demo-call-and")} />',
      '    <Button className={["mp-demo-array", extra].filter(Boolean).join(" ")} />',
      '    <Button className={`mp-demo-base ${on ? "mp-demo-hole" : ""}`} />',
      "    <Button className={`${cls} mp-demo-tail`} />",
      "  </>;",
      "}",
    ].join("\n")]]));
    expect([...owners.keys()].sort()).toEqual([
      "mp-demo-and", "mp-demo-array", "mp-demo-base", "mp-demo-call", "mp-demo-call-and",
      "mp-demo-const-a", "mp-demo-const-b", "mp-demo-fallback", "mp-demo-hole", "mp-demo-tail",
    ]);
  });

  it("cons_r16_guard_catches_custom_button_geometry", () => {
    const css: SourceMap = new Map([[
      "features/demo.css",
      ".mp-duplicate-skipped-toggle { padding: 4px 8px; border-radius: 8px; }",
    ]]);
    const tsx: SourceMap = new Map([[
      "features/Demo.tsx",
      '<Button variant="ghost" size="sm" className="mp-duplicate-skipped-toggle">查看</Button>',
    ]]);
    const violations = findGeometryOverrides(css, collectSharedComponentClassOwners(tsx));
    expect(violations.map((violation) => violation.property).sort()).toEqual(["border-radius", "padding"]);
  });

  it("cons_r16_guard_reports_unparseable_feature_css", () => {
    const css: SourceMap = new Map([["features/broken.css", ".mp-btn { height: 40px;"]]);
    const violations = findGeometryOverrides(css);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toMatchObject({ file: "features/broken.css", selector: "<parse-error>", property: "parse-error" });
    expect(evaluateGeometry(violations, [])[0]).toContain("features/broken.css: <parse-error> overrides parse-error:");
  });

  it("cons_r16_new_registry_catches_descendants_and_skips_the_control_own_sheet", () => {
    const css: SourceMap = new Map([
      ["features/login/LoginPage.css", [
        ".mp-login-pw .mp-input { padding-right: 40px; }",
        ".mp-library-facet-search input { height: 30px; }",
        ".mp-share-toggle { width: 40px; height: 24px; background: white; }",
        ".mp-collection-picker-search { min-height: 36px; }",
      ].join("\n")],
      ["components/styles/components/dialog.css", [
        ".mp-picker-search-input { flex: 1; }",
        ".mp-picker-search-shell { padding: 0 var(--space-10); }",
        ".mp-dialog-footer .mp-btn { height: 40px; }",
        ".mp-dialog-panel { max-height: calc(100vh - 32px); }",
      ].join("\n")],
    ]);
    const tsx: SourceMap = new Map([[
      "features/login/PasswordField.tsx",
      [
        '<FieldShell className="mp-collection-picker-search" />',
        '<FieldShell className="mp-picker-search-shell" />',
        '<Toggle className="mp-share-toggle" />',
        '<Input className="mp-picker-search-input" />',
      ].join("\n"),
    ]]);
    const violations = findGeometryOverrides(css, collectSharedComponentClassOwners(tsx));
    expect(violations.map((violation) => `${violation.file}:${violation.selector}:${violation.property}`)).toEqual([
      "components/styles/components/dialog.css:.mp-dialog-footer .mp-btn:height",
      "components/styles/components/dialog.css:.mp-picker-search-shell:padding",
      "features/login/LoginPage.css:.mp-collection-picker-search:min-height",
      "features/login/LoginPage.css:.mp-library-facet-search input:height",
      "features/login/LoginPage.css:.mp-login-pw .mp-input:padding-right",
      "features/login/LoginPage.css:.mp-share-toggle:background",
      "features/login/LoginPage.css:.mp-share-toggle:height",
    ]);
    // The control's own sheet stays clean (FieldShell/Input/Toggle/Dialog), and the
    // same rules pass once the violating feature declarations are removed.
    const ownOnly: SourceMap = new Map([[
      "components/styles/components/shared-controls.css",
      ".mp-field-shell--boxed { height: 40px; }",
    ], [
      "components/styles/components/dialog.css",
      ".mp-dialog-panel { max-height: calc(100vh - 32px); }",
    ]]);
    expect(findGeometryOverrides(ownOnly, collectSharedComponentClassOwners(tsx))).toEqual([]);
    const removed: SourceMap = new Map([[
      "features/login/LoginPage.css",
      ".mp-login-pw .mp-input { color: inherit; } .mp-library-facet-search input { display: block; }",
    ]]);
    expect(findGeometryOverrides(removed, collectSharedComponentClassOwners(tsx))).toEqual([]);
  });

  it("assigns dialog text fields to Input without reassigning the panel or other controls", () => {
    const fields = '.mp-dialog-panel input[type="text"]:focus-visible, .mp-dialog-panel textarea::-webkit-scrollbar-thumb { border: 0; }';
    const panel = ".mp-dialog-panel, .mp-dialog-panel .mp-btn, .mp-dialog-panel input[type=checkbox] { height: 30px; }";
    const shared = "components/styles/components/shared-controls.css";
    const dialog = "components/styles/components/dialog.css";
    expect(findGeometryOverrides(new Map([[shared, fields], [dialog, ".mp-dialog-panel { height: 40px; }"]]))).toEqual([]);
    expect(findGeometryOverrides(new Map([[shared, panel]]))).toHaveLength(3);
    for (const file of [dialog, "features/example.css"]) {
      expect(findGeometryOverrides(new Map([[file, fields]]))).toHaveLength(2);
    }
  });

  it("all stylesheets keep shared control geometry in the control sheets", { timeout: 30_000 }, () => {
    const owners = collectSharedComponentClassOwners(tsxSources());
    expect(evaluateGeometry(
      findGeometryOverrides(allCssSources(), owners),
      loadAllowlist(),
    )).toEqual([]);
  });

  it("cons_r16_segmented_usage_stays_behind_the_shared_component", () => {
    const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts", ".css"]));
    const rawUsage = [...sources]
      .filter(([file]) => !file.startsWith("components/"))
      .filter(([, source]) => /mp-segmented(?![\w-])/.test(source))
      .map(([file]) => file);
    expect(rawUsage).toEqual([]);
  });
  // CONS-R16 waiver (orchestrator 2026-12-16, ui-control-size.md R3): page-keyed
  // geometry relocated into control-variants.css is a FROZEN legacy registry.
  // Its selector set may only shrink; UIF Phase 2 migrates each entry into a
  // real shared-component variant. A new selector here fails.
  it("cons_r16_control_variants_registry_is_frozen", () => {
    const FROZEN = new Set([
      ".mp-batch-preset-chip", ".mp-batch-add-btn", ".mp-history-resume-btn", ".mp-login-cta",
      ".mp-player-icon-btn", ".mp-viewer-filmstrip-toggle", ".mp-viewer-window-btn",
      ".mp-viewer-window-btn--close", ".mp-viewer-icon-btn", ".mp-viewer-bottom-band",
      ".mp-viewer-rotate-btn", ".mp-child-collection-strip", ".mp-child-collection-card",
      ".mp-login-provider", ".mp-login-quick-btn", ".mp-search-field-clear", ".mp-search-history-remove", ".mp-player-transport-btn",
      ".mp-player-subtitle-btn", ".mp-player-settings-btn", ".mp-player-external-btn", ".mp-player-fullscreen-btn", ".mp-player-volume-btn",
    ]);
    const file = path.join(SRC_ROOT, "components/styles/components/control-variants.css");
    const root = postcss.parse(fs.readFileSync(file, "utf8"));
    const unknown: string[] = [];
    root.walkRules((rule) => {
      for (const cls of rule.selector.match(/\.mp-[\w-]+/g) ?? []) {
        if (!FROZEN.has(cls)) unknown.push(`${cls} in "${rule.selector}"`);
      }
    });
    expect(unknown, "control-variants.css is frozen: add a shared-component variant instead (CONS-R16)").toEqual([]);
  });
});
