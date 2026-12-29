import ts from "typescript";
import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles } from "./guard-helpers";
import { parseTsx } from "./tsx-guard-helpers";

// LC-127: React holds the first opening of a plain `lazy` surface back for 300 ms,
// even when its code is there. `preloadableLazy` shows a loaded one at once, so it
// is the only entry, and every module behind it is loaded while the app is idle.

const LAZY_HOME = "app/WorkspacePages/preloadable.tsx";
const PAGE_LOADS = "app/WorkspacePages/pageLoads.ts";
const IDLE_LOADS = "app/WorkspacePages/compose.tsx";
/** The two library pages are handed to pageLoads; the event bridge has nothing on the screen. */
const LATE_HOMES = new Set([PAGE_LOADS, "features/library/pages.ts", "ipc/playbackTimeline.ts"]);

/** Lines that take `lazy` from React, by a named import (also renamed) or as `React.lazy`. */
export function plainLazySites(file: string, source: string): string[] {
  const sourceFile = parseTsx(file, source);
  const sites: string[] = [];
  const report = (node: ts.Node) =>
    sites.push(`${file}:${sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1}`);
  const reactNames = new Set<string>();
  const visit = (node: ts.Node): void => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier) && node.moduleSpecifier.text === "react") {
      const clause = node.importClause;
      if (clause?.name) reactNames.add(clause.name.text);
      if (clause?.namedBindings && ts.isNamespaceImport(clause.namedBindings)) reactNames.add(clause.namedBindings.name.text);
      if (clause?.namedBindings && ts.isNamedImports(clause.namedBindings)) {
        for (const item of clause.namedBindings.elements) if ((item.propertyName ?? item.name).text === "lazy") report(item);
      }
    }
    if (ts.isPropertyAccessExpression(node) && node.name.text === "lazy"
      && ts.isIdentifier(node.expression) && reactNames.has(node.expression.text)) report(node);
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return sites;
}

/** Modules of pageLoads that are missing in the list the idle preload walks through. */
export function modulesNotPreloaded(pageLoads: string): string[] {
  const list = /const surfaceModules = \[([^\]]*)\]/.exec(pageLoads)?.[1] ?? "";
  const listed = new Set(list.match(/\w+/g) ?? []);
  return [...pageLoads.matchAll(/const (\w+) = createPreloadableModule\(/g)].map((match) => match[1]!).filter((name) => !listed.has(name));
}

/** `import()` calls: code that comes late, which only the preloaded modules may do. */
export function lateImports(file: string, source: string): string[] {
  const sourceFile = parseTsx(file, source);
  const sites: string[] = [];
  const visit = (node: ts.Node): void => {
    if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      sites.push(`${file}:${sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1}`);
    }
    ts.forEachChild(node, visit);
  };
  visit(sourceFile);
  return sites;
}

describe("LC-127 surfaces that are loaded open at once", () => {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  const sources = readSources(SRC_ROOT, files);

  it("lc127_plain_lazy_has_one_home", () => {
    const sites = [...sources].filter(([file]) => file !== LAZY_HOME).flatMap(([file, source]) => plainLazySites(file, source));
    expect(sites, `use preloadableLazy in ${PAGE_LOADS}`).toEqual([]);
    expect(plainLazySites(LAZY_HOME, sources.get(LAZY_HOME)!)).toHaveLength(1);
  });

  it("lc127_every_module_is_loaded_while_idle", () => {
    expect(modulesNotPreloaded(sources.get(PAGE_LOADS)!)).toEqual([]);
    expect(sources.get(IDLE_LOADS)!).toMatch(/requestIdleCallback\(preloadSurfaces/);
  });

  it("lc127_late_code_only_behind_the_preload", () => {
    const sites = [...sources].filter(([file]) => !LATE_HOMES.has(file)).flatMap(([file, source]) => lateImports(file, source));
    expect(sites, `load it in ${PAGE_LOADS}`).toEqual([]);
  });

  it("lc127_seeded_violations_are_found", () => {
    expect(plainLazySites("a.tsx", 'import { lazy } from "react";')).toEqual(["a.tsx:1"]);
    expect(plainLazySites("a.tsx", 'import { lazy as later } from "react";')).toEqual(["a.tsx:1"]);
    expect(plainLazySites("a.tsx", 'import * as React from "react";\nconst A = React.lazy(load);')).toEqual(["a.tsx:2"]);
    expect(plainLazySites("a.tsx", 'import { Suspense } from "react";')).toEqual([]);
    expect(modulesNotPreloaded("const aModule = createPreloadableModule(a);\nconst bModule = createPreloadableModule(b);\nconst surfaceModules = [bModule];")).toEqual(["aModule"]);
    expect(lateImports("a.tsx", 'type T = import("./x").X;\nconst a = () => import("./x");')).toEqual(["a.tsx:2"]);
  });
});
