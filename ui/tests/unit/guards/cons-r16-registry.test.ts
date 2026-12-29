import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";
import {
  COMPOSITE_DEFS,
  CONTROL_DEFS,
  discoverInteractiveComponents,
  findDuplicateComponents,
  findUnusedComponents,
  GEOMETRY_DEFS,
  INLINE_CLASS_PREFIXES,
  INLINE_TAGS,
  parseModules,
  SHARED_CONTROLS,
  validateRegistry,
  type DiscoveredPrimitive,
} from "./cons-r16-registry";

// G26-U: the CONS-R16 control registry is the single source of truth for both
// geometry scans (cons-r16-control-geometry / cons-r16-inline-geometry derive
// their tag and class sets from it) and for the interactive-primitive inventory:
// every shared export under components/ that renders a native interactive
// element itself must be classified here. A new unclassified primitive fails;
// so does a stale or drifting classification. Composites whose interactive
// surface is another module's component (actual child ownership) need no entry.

function srcSources(): SourceMap {
  return readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"]));
}

function realRegistryIssues(sources: SourceMap) {
  const modules = parseModules(sources);
  const discovered = discoverInteractiveComponents(sources, modules);
  return {
    modules,
    discovered,
    issues: validateRegistry(modules, discovered, (file) => fs.existsSync(path.join(SRC_ROOT, file))),
  };
}

function synthetic(entries: Array<[string, string]>): SourceMap {
  return new Map(entries);
}

function fakePrimitive(overrides: Partial<DiscoveredPrimitive>): DiscoveredPrimitive {
  return { name: "X", file: "components/X.tsx", aliases: [], nativeTags: ["button"], classes: [], ...overrides };
}

function firstComposite() {
  const def = COMPOSITE_DEFS[0];
  if (!def) throw new Error("cons-r16-registry.ts composite seed missing");
  return def;
}

describe("cons_r16_registry", () => {
  it("cons_r16_registry_is_single_source_for_both_scans", () => {
    // The 23 geometry-guarded tag/class owners (21 controls + 2 class owners).
    expect(GEOMETRY_DEFS.map((def) => def.name)).toEqual([
      "ActionButton", "MenuItem", "TabButton", "FilterChip", "Textarea", "Button",
      "HeaderActionButton", "IconButton", "SegmentedControl", "Select", "MenuTrigger",
      "SortMenu", "FilterChips", "ToolbarMore", "ToolbarAction", "Input", "FieldShell",
      "Checkbox", "Toggle", "Slider", "Dialog", "NoticeCard", "Toast",
    ]);
    // The inline tag set equals the control names (class owners have no tag).
    expect([...INLINE_TAGS].sort()).toEqual(
      CONTROL_DEFS.flatMap((def) => [def.name, ...(def.aliases ?? [])]).sort(),
    );
    // Every geometry class is covered by an inline prefix (single registry reaches both scans).
    for (const def of GEOMETRY_DEFS) {
      for (const cls of def.classes) {
        expect(
          INLINE_CLASS_PREFIXES.some((prefix) => cls === prefix || cls.startsWith(`${prefix}-`)),
          `${def.name}: class ${cls} missing from inline prefixes`,
        ).toBe(true);
      }
    }
    // Prefixes are minimal: no prefix is itself covered by another one.
    for (const prefix of INLINE_CLASS_PREFIXES) {
      expect(
        INLINE_CLASS_PREFIXES.filter((other) => other !== prefix && prefix.startsWith(`${other}-`)),
        `redundant inline prefix ${prefix}`,
      ).toEqual([]);
    }
  });

  it("cons_r16_registry_every_entry_has_kind_and_controls_declare_file", () => {
    for (const def of SHARED_CONTROLS) {
      expect(["control", "class-owner", "composite"]).toContain(def.kind);
      if (def.kind === "control" || def.kind === "composite") {
        expect(def.file, `${def.name}: must declare the defining module`).toBeTruthy();
      }
      if (def.kind === "class-owner") expect(def.classes.length).toBeGreaterThan(0);
      for (const cls of def.placementOwned ?? []) {
        expect(def.classes, `${def.name}: placementOwned ${cls} must be a registry class`).toContain(cls);
      }
      if (def.placementOwned?.length) expect(def.kind, `${def.name}: only controls may own placement`).toBe("control");
    }
  });

  it("cons_r16_registry_declared_owner_sheets_exist", () => {
    const missing: string[] = [];
    for (const def of SHARED_CONTROLS) {
      for (const sheet of def.ownSheets) {
        if (!fs.existsSync(path.join(SRC_ROOT, sheet))) missing.push(`${def.name}: ${sheet}`);
      }
    }
    expect(missing).toEqual([]);
  });

  it("cons_r16_inventory_addition_fails_on_unclassified_new_primitive", () => {
    const sources = synthetic([
      ["components/SplitButton.tsx", [
        'export function SplitButton({ label }: { label: string }) {',
        '  return <button className="mp-split-btn" type="button">{label}</button>;',
        '}',
      ].join("\n")],
    ]);
    const modules = parseModules(sources);
    const discovered = discoverInteractiveComponents(sources, modules);
    expect(discovered.map((entry) => `${entry.file}#${entry.name}`).sort()).toEqual([
      "components/SplitButton.tsx#SplitButton",
    ]);
    const issues = validateRegistry(modules, discovered, () => true);
    expect(issues.filter((issue) => issue.kind === "unclassified").map((issue) => issue.entry)).toEqual([
      "components/SplitButton.tsx#SplitButton",
    ]);
    expect(issues.filter((issue) => issue.kind === "unclassified")[0]?.message).toContain("mp-split-btn");
  });

  it("cons_r16_inventory_addition_through_forwardRef_and_alias_fails", () => {
    const sources = synthetic([
      ["components/FlagButton.tsx", [
        'import { forwardRef } from "react";',
        'const FlagButton = forwardRef<HTMLButtonElement, { label: string }>((props, ref) => (',
        '  <button ref={ref} type="button" className="mp-flag-btn">{props.label}</button>',
        '));',
        'export { FlagButton as Flag };',
      ].join("\n")],
      ["components/index.ts", 'export { FlagButton as Flag } from "./FlagButton";'],
    ]);
    const modules = parseModules(sources);
    const discovered = discoverInteractiveComponents(sources, modules);
    const entry = discovered.find((item) => item.name === "FlagButton");
    expect(entry?.file).toBe("components/FlagButton.tsx");
    expect(entry?.nativeTags).toEqual(["button"]);
    const issues = validateRegistry(modules, discovered, () => true);
    expect(issues.filter((issue) => issue.kind === "unclassified").map((issue) => issue.entry)).toContain(
      "components/FlagButton.tsx#FlagButton",
    );
  });

  it("cons_r16_inventory_composite_delegation_needs_no_entry", () => {
    const sources = synthetic([
      ["components/HeaderActionButton.tsx", 'export function HeaderActionButton() { return null; }'],
      ["components/Wrapper.tsx", [
        'import { HeaderActionButton } from "./HeaderActionButton";',
        'export function Wrapper() { return <HeaderActionButton />; }',
      ].join("\n")],
    ]);
    const modules = parseModules(sources);
    const discovered = discoverInteractiveComponents(sources, modules);
    // Wrapper renders no native interactive element of its own: ownership is the
    // actual child (HeaderActionButton), so no new classification is required.
    expect(discovered).toEqual([]);
  });

  it("cons_r16_inventory_omission_fails_on_stale_composite", { timeout: 60_000 }, () => {
    const real = realRegistryIssues(srcSources());
    expect(real.issues).toEqual([]);
    // Drop one composite from the discovered set: the registry must notice the
    // classification no longer matches the tree (removed or migrated component).
    const victim = firstComposite();
    const shrunk = real.discovered.filter(
      (entry) => !(entry.file === victim.file && entry.name === victim.name),
    );
    const issues = validateRegistry(real.modules, shrunk, (file) => fs.existsSync(path.join(SRC_ROOT, file)));
    expect(issues.some((issue) => issue.kind === "stale-composite" && issue.entry === `${victim.file}#${victim.name}`)).toBe(true);
  });

  it("cons_r16_inventory_drift_fails_on_changed_native_tags_and_unrecorded_alias", () => {
    const base = fakePrimitive({ name: "Ghost", file: "components/Ghost.tsx" });
    const driftNative = validateRegistry(
      new Map(),
      [base],
      () => true,
    ).filter((issue) => issue.kind === "unclassified");
    expect(driftNative).toHaveLength(1);
    // An unrecorded re-export alias on a composite is a drift issue.
    const victim = firstComposite();
    const entry: DiscoveredPrimitive = {
      name: victim.name,
      file: victim.file as string,
      aliases: ["BrandNewAlias"],
      nativeTags: [...(victim.nativeTags ?? [])],
      classes: [],
    };
    const aliasIssues = validateRegistry(new Map(), [entry], () => true);
    expect(aliasIssues.some((issue) => issue.kind === "drift" && issue.message.includes("BrandNewAlias"))).toBe(true);
  });

  it("cons_r16_inventory_missing_owner_sheet_fails", () => {
    const issues = validateRegistry(new Map(), [], (file) => !file.endsWith("toggle.css"));
    expect(issues.some((issue) => issue.kind === "sheet-missing" && issue.entry === "Toggle")).toBe(true);
  });

  it("cons_r16_inventory_export_removed_fails_registry_entry", () => {
    // Registry claims Toggle lives in components/Toggle.tsx; an empty module must fail.
    const sources = synthetic([["components/Toggle.tsx", "export const unrelated = 1;"]]);
    const modules = parseModules(sources);
    const issues = validateRegistry(modules, [], () => true);
    expect(issues.some((issue) => issue.kind === "export-missing" && issue.entry === "Toggle")).toBe(true);
  });

  it("cons_r16_inventory_one_name_belongs_to_one_component", () => {
    const names = SHARED_CONTROLS.flatMap((def) => [def.name, ...(def.aliases ?? [])]);
    expect(names.filter((name, index) => names.indexOf(name) !== index)).toEqual([]);
    const twice = parseModules(synthetic([
      ["components/NoticeCard.tsx", "export function NoticeCard() { return <p />; }"],
      ["components/OldNotice.tsx", "export const NoticeCard = () => <p />;\nexport type Tone = 'a';"],
      ["components/index.ts", 'export { NoticeCard } from "./NoticeCard";'],
    ]));
    expect(findDuplicateComponents(twice)).toEqual(["NoticeCard: components/NoticeCard.tsx, components/OldNotice.tsx"]);
    expect(findDuplicateComponents(parseModules(srcSources()))).toEqual([]);
  }, 60_000);

  it("cons_r16_unused_component_fails_and_imported_or_lazy_ones_pass", () => {
    const unused = (app: string) => findUnusedComponents(parseModules(synthetic([
      ["components/Toggle.tsx", "export function Toggle() { return <button />; }"],
      ["components/FormField.tsx", "export function FormField() { return <p />; }\nexport function Toggle() { return <button />; }"],
      ["components/Row.tsx", "export const Row = () => <p />;\nexport const ROW_HEIGHT = 3;"],
      ["components/index.ts", 'export { Toggle } from "./Toggle"; export { FormField } from "./FormField"; export { Row } from "./Row";'],
      ["features/Page.tsx", "export function Page() { return <p />; }"],
      ["app/App.tsx", app],
    ])));
    const all = 'import { Toggle, FormField, Row } from "../components";';
    const lazy = 'const Page = lazy(() => import("../features/Page").then((m) => ({ default: m.Page })));';
    expect(unused(`${all}\n${lazy}`)).toEqual(["components/FormField.tsx#Toggle"]);
    expect(unused(all)).toEqual(["components/FormField.tsx#Toggle", "features/Page.tsx#Page"]);
    expect(unused(`import * as ui from "../components"; const x = [ui.Toggle, ui.FormField];\n${lazy}`)).toEqual([
      "components/FormField.tsx#Toggle", "components/Row.tsx#Row",
    ]);
    const single = (component: string, app: string) => findUnusedComponents(parseModules(synthetic([["components/Card.tsx", component], ["app/App.tsx", app]])));
    expect(single("export default function Card() { return <p />; }", 'import Card from "../components/Card"; export const a = <Card />;')).toEqual([]);
    expect(single("export default function Card() { return <p />; }", "export const a = 1;")).toEqual(["components/Card.tsx#Card"]);
    expect(single("export function Card() { return <p />; }", 'import * as ui from "../components/Card"; const { Card } = ui;')).toEqual([]);
  });

  it("cons_r16_every_exported_component_is_used_by_the_app", { timeout: 60_000 }, () => {
    expect(findUnusedComponents(parseModules(srcSources())), "delete the component, or stop exporting a local helper").toEqual([]);
  });

  it("cons_r16_inventory_classifies_the_current_tree_exactly", { timeout: 60_000 }, () => {
    const { issues, discovered } = realRegistryIssues(srcSources());
    expect(issues.map((issue) => `${issue.kind} ${issue.entry}: ${issue.message}`)).toEqual([]);
    // Every guarded control that is a component is really discovered interactive.
    const discoveredKeys = new Set(discovered.map((entry) => `${entry.file}#${entry.name}`));
    for (const def of CONTROL_DEFS) {
      const key = `${def.file}#${def.name}`;
      if (!discoveredKeys.has(key)) {
        // Allowed only when the control delegates its interactive surface to a
        // child (actual child ownership) instead of rendering a native element.
        const delegates = ["MenuItem", "TabButton", "FilterChip", "HeaderActionButton", "FilterChips", "FieldShell", "Toast"];
        expect(delegates, `control ${def.name} neither interactive nor a declared delegator`).toContain(def.name);
      }
    }
  });
});
