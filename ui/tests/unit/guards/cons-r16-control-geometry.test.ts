import fs from "node:fs";
import path from "node:path";
import postcss, { type Declaration, type Root, type Rule } from "postcss";
import { describe, expect, it } from "vitest";
import { classNameTokens, lastCompound, loadJsonArrayDir, parseOpeningTags, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// CONS-R16: shared control geometry belongs to the components. Page/feature
// stylesheets may only change layout (margin, gap, flex, alignment, container
// width, display); the guarded properties must live in the component sheets.
// Exceptions live in allowlists/cons-r16/<folder>.json with a reason and the
// user's agreement date.

const ALLOWLIST_DIR = path.join(import.meta.dirname, "allowlists", "cons-r16");

const GUARDED_PROPERTY = /^(height|min-height|max-height|font-size|font-weight|box-shadow)$|^(padding|border|background)/;

interface SharedControlDef {
  name: string;
  classes: readonly string[];
  ownSheets: readonly string[];
}

const SHARED_CONTROLS: readonly SharedControlDef[] = [
  { name: "ActionButton", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "MenuItem", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "TabButton", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  { name: "FilterChip", classes: [], ownSheets: ["components/styles/components/chips.css"] },
  { name: "Textarea", classes: [], ownSheets: ["components/styles/components/shared-controls.css"] },
  {
    name: "Button",
    classes: ["mp-btn", "mp-btn-danger", "mp-btn-danger-solid"],
    ownSheets: ["components/styles/components/shell.css"],
  },
  {
    name: "HeaderActionButton",
    classes: ["mp-header-action"],
    ownSheets: ["components/styles/components/content.css"],
  },
  {
    name: "IconButton",
    classes: ["mp-icon-button"],
    ownSheets: ["components/styles/components/shared-controls.css"],
  },
  {
    name: "SegmentedControl",
    classes: ["mp-segmented", "mp-segmented-item"],
    ownSheets: ["components/styles/components/segmented.css"],
  },
  {
    name: "Select",
    classes: ["mp-select-trigger", "mp-select-list", "mp-select-option"],
    ownSheets: ["components/styles/components/select.css"],
  },
  {
    name: "MenuTrigger",
    classes: ["mp-menu-trigger", "mp-menu-trigger-value"],
    ownSheets: ["components/styles/components/chips.css"],
  },
  {
    name: "SortMenu",
    classes: ["mp-sort-trigger"],
    ownSheets: ["components/styles/components/chips.css"],
  },
  {
    name: "FilterChips",
    classes: ["mp-filter-chips", "mp-filter-chip", "mp-filter-chip-indicator"],
    ownSheets: ["components/styles/components/chips.css"],
  },
  {
    name: "ToolbarMore",
    classes: ["mp-toolbar-more"],
    ownSheets: ["components/styles/components/chips.css", "components/styles/components/toolbar.css"],
  },
  {
    name: "ToolbarAction",
    classes: ["mp-toolbar-action"],
    ownSheets: ["components/styles/components/toolbar.css"],
  },
  {
    name: "Input",
    classes: ["mp-input"],
    ownSheets: ["components/styles/components/shell.css", "components/styles/components/shared-controls.css"],
  },
  {
    name: "FieldShell",
    classes: ["mp-field-shell"],
    ownSheets: ["components/styles/components/shared-controls.css"],
  },
  {
    name: "Checkbox",
    classes: ["mp-checkbox", "mp-checkbox-box", "mp-checkbox-text", "mp-checkbox-label", "mp-checkbox-hint"],
    ownSheets: ["components/styles/components/select.css"],
  },
  {
    name: "Toggle",
    classes: ["mp-switch", "mp-switch-thumb"],
    ownSheets: ["components/styles/components/toggle.css"],
  },
  {
    name: "Slider",
    classes: ["mp-slider"],
    ownSheets: ["components/styles/components/slider.css"],
  },
  {
    name: "Dialog",
    classes: ["mp-dialog", "mp-dialog-panel"],
    ownSheets: [
      "components/styles/components/dialog.css",
      "components/styles/components/details-dialog.css",
    ],
  },
  {
    name: "NoticeCard",
    classes: ["mp-notice-card", "mp-notice-card-text", "mp-notice-card-action", "mp-notice-icon", "mp-notice-close"],
    ownSheets: ["components/styles/components/notice-card.css"],
  },
];

const SHARED_COMPONENTS = [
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
] as const;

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

/** className token -> shared control components that receive it (used to find the owning sheet). */
export function collectSharedComponentClassOwners(tsxSources: SourceMap): Map<string, Set<string>> {
  const owners = new Map<string, Set<string>>();
  for (const [file, source] of tsxSources) {
    if (!file.endsWith(".tsx")) continue;
    for (const component of SHARED_COMPONENTS) {
      for (const tag of parseOpeningTags(source, component)) {
        for (const token of classNameTokens(tag.attrs)) {
          if (UTILITY_CLASSES.has(token)) continue;
          const set = owners.get(token) ?? new Set<string>();
          set.add(component);
          owners.set(token, set);
        }
      }
    }
  }
  return owners;
}

function selectorClassTokens(selector: string): string[] {
  return [...selector.matchAll(/\.([A-Za-z_][\w-]*)/g)].map((match) => match[1] as string);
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
  for (const token of selectorClassTokens(selector)) {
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
      const selectors = rule.selectors.filter((selector) => {
        const controls = controlsForSelector(selector, sharedComponentClassOwners);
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
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx"]));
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
