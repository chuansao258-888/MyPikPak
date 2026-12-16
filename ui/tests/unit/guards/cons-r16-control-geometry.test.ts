import fs from "node:fs";
import path from "node:path";
import postcss, { type Declaration, type Root, type Rule } from "postcss";
import { describe, expect, it } from "vitest";
import { classNameTokens, loadJsonArrayDir, parseOpeningTags, readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// CONS-R16: shared control geometry belongs to the components. Page/feature
// stylesheets may only change layout (margin, gap, flex, alignment, container
// width, display); the guarded properties must live in the component sheets.
// Exceptions live in allowlists/cons-r16/<folder>.json with a reason and the
// user's agreement date.

const ALLOWLIST_DIR = path.join(import.meta.dirname, "allowlists", "cons-r16");

const SHARED_CONTROL_CLASSES: readonly RegExp[] = [
  /\.mp-select-trigger(?![\w])/,
  /\.mp-sort-trigger(?![\w])/,
  /\.mp-menu-trigger(?![\w])/,
  /\.mp-filter-chips(?![\w])/,
  /\.mp-filter-chip(?![\w])/,
  /\.mp-icon-button(?![\w])/,
  /\.mp-segmented(?![\w])/,
  /\.mp-btn(?![\w])/,
  /\.mp-toolbar-action(?![\w])/,
  /\.mp-toolbar-more(?![\w])/,
];

const GUARDED_PROPERTY = /^(height|min-height|max-height|font-size|font-weight|box-shadow)$|^(padding|border|background)/;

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

const SHARED_COMPONENTS = [
  "Button",
  "IconButton",
  "SegmentedControl",
  "Select",
  "MenuTrigger",
  "SortMenu",
  "FilterChips",
  "HeaderActionButton",
] as const;

const UTILITY_CLASSES = new Set(["mp-lit", "mp-press", "mp-glass"]);

/** Every mp-* className passed to one of the shared control components. */
export function collectSharedComponentClassNames(tsxSources: SourceMap): Set<string> {
  const classes = new Set<string>();
  for (const [file, source] of tsxSources) {
    if (!file.endsWith(".tsx")) continue;
    for (const component of SHARED_COMPONENTS) {
      for (const tag of parseOpeningTags(source, component)) {
        for (const token of classNameTokens(tag.attrs)) {
          if (!UTILITY_CLASSES.has(token)) classes.add(token);
        }
      }
    }
  }
  return classes;
}

function selectorClassTokens(selector: string): string[] {
  return [...selector.matchAll(/\.([A-Za-z_][\w-]*)/g)].map((match) => match[1] as string);
}

function isSharedControlSelector(selector: string, sharedComponentClasses: ReadonlySet<string>): boolean {
  if (SHARED_CONTROL_CLASSES.some((pattern) => pattern.test(selector))) return true;
  return selectorClassTokens(selector).some((token) => sharedComponentClasses.has(token));
}

function declaresGeometry(declaration: Declaration): boolean {
  return GUARDED_PROPERTY.test(declaration.prop.toLowerCase());
}

/** Pure scan shared by the guard and its self-test. */
export function findGeometryOverrides(
  sources: SourceMap,
  sharedComponentClasses: ReadonlySet<string> = new Set(),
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
      const selectors = rule.selectors.filter((selector) => isSharedControlSelector(selector, sharedComponentClasses));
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

function featureSources(): SourceMap {
  const files = walkFiles(SRC_ROOT, [".css"]).filter((file) =>
    file.startsWith("features/") || file.startsWith("components/styles/features/"));
  return readSources(SRC_ROOT, files);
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
    const violations = findGeometryOverrides(css, collectSharedComponentClassNames(tsx));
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
    const violations = findGeometryOverrides(css, collectSharedComponentClassNames(tsx));
    expect(violations.map((violation) => violation.property).sort()).toEqual(["border-radius", "padding"]);
  });

  it("cons_r16_guard_reports_unparseable_feature_css", () => {
    const css: SourceMap = new Map([["features/broken.css", ".mp-btn { height: 40px;"]]);
    const violations = findGeometryOverrides(css);
    expect(violations).toHaveLength(1);
    expect(violations[0]).toMatchObject({ file: "features/broken.css", selector: "<parse-error>", property: "parse-error" });
    expect(evaluateGeometry(violations, [])[0]).toContain("features/broken.css: <parse-error> overrides parse-error:");
  });

  it("feature stylesheets keep shared control geometry in the components", () => {
    const sharedComponentClasses = collectSharedComponentClassNames(tsxSources());
    expect(evaluateGeometry(
      findGeometryOverrides(featureSources(), sharedComponentClasses),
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
