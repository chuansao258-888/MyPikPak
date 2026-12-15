import fs from "node:fs";
import path from "node:path";
import postcss, { type Declaration, type Root, type Rule } from "postcss";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// CONS-R16: shared control geometry belongs to the components. Page/feature
// stylesheets may only change layout (margin, gap, flex, alignment, container
// width, display); the guarded properties must live in the component sheets.
// Exceptions live in cons-r16-allowlist.json with a reason and the user's
// agreement date.

const ALLOWLIST_PATH = path.join(import.meta.dirname, "cons-r16-allowlist.json");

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

function isSharedControlSelector(selector: string): boolean {
  return SHARED_CONTROL_CLASSES.some((pattern) => pattern.test(selector));
}

function declaresGeometry(declaration: Declaration): boolean {
  return GUARDED_PROPERTY.test(declaration.prop.toLowerCase());
}

/** Pure scan shared by the guard and its self-test. */
export function findGeometryOverrides(sources: SourceMap): GeometryViolation[] {
  const violations: GeometryViolation[] = [];
  for (const [file, css] of sources) {
    let root: Root;
    try {
      root = postcss.parse(css, { from: file });
    } catch {
      continue;
    }
    root.walkRules((rule: Rule) => {
      const selectors = rule.selectors.filter(isSharedControlSelector);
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
  const entries = JSON.parse(fs.readFileSync(ALLOWLIST_PATH, "utf8")) as GeometryAllowlistEntry[];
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
  const map: SourceMap = new Map();
  for (const file of files) map.set(file, fs.readFileSync(path.join(SRC_ROOT, file), "utf8"));
  return map;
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

  it("feature stylesheets keep shared control geometry in the components", () => {
    expect(evaluateGeometry(findGeometryOverrides(featureSources()), loadAllowlist())).toEqual([]);
  });
});
