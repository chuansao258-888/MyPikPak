import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { UI_ROOT } from "./guard-helpers";

// FB-27 / W2E-R1: every UI entry loads the shared component stylesheet through
// the single `components/styles/index.css` entry, never a hand-picked list of
// `components/styles/components/*.css` files. A missing shared-controls import
// left every player overlay `IconButton` with the UA default white background.

const SHARED_ENTRY = "src/components/styles/index.css";
const COMPONENT_STYLES_PREFIX = "src/components/styles/components/";

export type EntryStylesheetViolation =
  | { entry: string; kind: "missing-shared-entry" }
  | { entry: string; kind: "direct-component-stylesheet"; specifiers: string[] };

function importSpecifiers(source: string): string[] {
  const specs = new Set<string>();
  for (const match of source.matchAll(/^\s*import\s+["']([^"']+)["']/gm)) specs.add(match[1]!);
  for (const match of source.matchAll(/\bfrom\s+["']([^"']+)["']/g)) specs.add(match[1]!);
  for (const match of source.matchAll(/\bimport\s*\(\s*["']([^"']+)["']/g)) specs.add(match[1]!);
  return [...specs];
}

function resolveSpecifier(entry: string, specifier: string): string | null {
  if (!specifier.startsWith(".")) return null;
  const joined = path.posix.join(path.posix.dirname(entry), specifier);
  const normalized = path.posix.normalize(joined);
  return normalized.startsWith("../") ? null : normalized;
}

export function validateEntryModule(entry: string, source: string): EntryStylesheetViolation[] {
  const specifiers = importSpecifiers(source);
  const resolved = specifiers
    .map((specifier) => resolveSpecifier(entry, specifier))
    .filter((value): value is string => value !== null);
  const violations: EntryStylesheetViolation[] = [];
  if (!resolved.includes(SHARED_ENTRY)) {
    violations.push({ entry, kind: "missing-shared-entry" });
  }
  const direct = specifiers.filter((specifier) => {
    const resolvedPath = resolveSpecifier(entry, specifier);
    const pathMatches =
      resolvedPath !== null &&
      resolvedPath.startsWith(COMPONENT_STYLES_PREFIX) &&
      resolvedPath.endsWith(".css");
    const rawMatches = /components\/styles\/components\/[^"']+\.css$/.test(specifier);
    return pathMatches || rawMatches;
  });
  if (direct.length > 0) {
    violations.push({ entry, kind: "direct-component-stylesheet", specifiers: direct });
  }
  return violations;
}

function toUiRelative(absolute: string): string {
  return path.relative(UI_ROOT, absolute).replaceAll("\\", "/");
}

function walk(dir: string, predicate: (name: string) => boolean): string[] {
  const out: string[] = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walk(full, predicate));
    else if (predicate(entry.name)) out.push(full);
  }
  return out;
}

function htmlModuleEntries(): string[] {
  const out: string[] = [];
  for (const dir of [UI_ROOT, path.join(UI_ROOT, "preview")]) {
    if (!fs.existsSync(dir)) continue;
    for (const name of fs.readdirSync(dir)) {
      if (!name.endsWith(".html")) continue;
      const htmlPath = path.join(dir, name);
      const html = fs.readFileSync(htmlPath, "utf8");
      for (const tag of html.matchAll(/<script[^>]*>/gi)) {
        const src = /\bsrc=["']([^"']+)["']/i.exec(tag[0])?.[1];
        if (!src) continue;
        const relative = src.startsWith("/") ? src.slice(1) : src;
        const resolved = path.resolve(dir, relative);
        if (fs.existsSync(resolved)) out.push(toUiRelative(resolved));
      }
    }
  }
  return out;
}

function entryModules(): string[] {
  const mainModules = [
    ...walk(path.join(UI_ROOT, "src"), (name) => /[Mm]ain\.tsx$/.test(name)),
    ...walk(path.join(UI_ROOT, "preview"), (name) => /[Mm]ain\.tsx$/.test(name)),
  ].map(toUiRelative);
  return [...new Set([...htmlModuleEntries(), ...mainModules])].sort();
}

describe("entry stylesheets use the shared entry", () => {
  it("discovers every HTML and *Main entry module", () => {
    const entries = entryModules();
    expect(entries).toEqual(
      expect.arrayContaining([
        "src/main.tsx",
        "src/viewerMain.tsx",
        "preview/main.tsx",
        "preview/viewerMain.tsx",
      ]),
    );
  });

  it("every entry imports components/styles/index.css and no individual component stylesheet", () => {
    const entries = entryModules();
    expect(entries.length).toBeGreaterThan(0);
    const violations = entries.flatMap((entry) =>
      validateEntryModule(entry, fs.readFileSync(path.join(UI_ROOT, entry), "utf8")),
    );
    expect(violations).toEqual([]);
  });

  it("rejects an entry that omits the shared stylesheet or imports component files directly", () => {
    expect(validateEntryModule("src/otherMain.tsx", 'import "./components/styles/tokens.css";\n')).toEqual([
      { entry: "src/otherMain.tsx", kind: "missing-shared-entry" },
    ]);
    expect(
      validateEntryModule(
        "src/otherMain.tsx",
        'import "./components/styles/index.css";\nimport "./components/styles/components/shared-controls.css";\n',
      ),
    ).toEqual([
      {
        entry: "src/otherMain.tsx",
        kind: "direct-component-stylesheet",
        specifiers: ["./components/styles/components/shared-controls.css"],
      },
    ]);
    expect(
      validateEntryModule("src/otherMain.tsx", 'import "./components/styles/index.css";\n'),
    ).toEqual([]);
    expect(
      validateEntryModule("preview/otherMain.tsx", 'import "../src/components/styles/index.css";\n'),
    ).toEqual([]);
  });
});
