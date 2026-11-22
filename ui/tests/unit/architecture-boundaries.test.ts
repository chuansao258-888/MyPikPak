import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const SRC_ROOT = path.join(UI_ROOT, "src");
const PREVIEW_ROOT = path.join(UI_ROOT, "preview");

function collectTsFiles(dir: string): string[] {
  if (!fs.existsSync(dir)) {
    return [];
  }
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectTsFiles(full));
    } else if (/\.(ts|tsx)$/.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

function extractSpecifiers(filePath: string): string[] {
  const sourceText = fs.readFileSync(filePath, "utf8");
  const sourceFile = ts.createSourceFile(filePath, sourceText, ts.ScriptTarget.ES2022, true);
  const specs: string[] = [];

  const visit = (node: ts.Node) => {
    if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
      specs.push(node.moduleSpecifier.text);
    } else if (ts.isExportDeclaration(node) && node.moduleSpecifier && ts.isStringLiteral(node.moduleSpecifier)) {
      specs.push(node.moduleSpecifier.text);
    } else if (
      ts.isCallExpression(node) &&
      node.expression.kind === ts.SyntaxKind.ImportKeyword &&
      node.arguments[0] &&
      ts.isStringLiteral(node.arguments[0])
    ) {
      specs.push(node.arguments[0].text);
    }
    ts.forEachChild(node, visit);
  };

  visit(sourceFile);
  return specs;
}

function resolveImportTarget(fromFile: string, specifier: string): string | null {
  if (!specifier.startsWith(".")) {
    return null;
  }
  const base = path.resolve(path.dirname(fromFile), specifier);
  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    `${base}.css`,
    path.join(base, "index.ts"),
    path.join(base, "index.tsx"),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c) && fs.statSync(c).isFile()) {
      return c;
    }
  }
  return base;
}

function toPosixRel(target: string): string {
  return path.relative(UI_ROOT, target).split(path.sep).join("/");
}

describe("FE-01 architecture and isolation boundaries (FE-AC-09)", () => {
  const srcFiles = collectTsFiles(SRC_ROOT);
  const previewFiles = collectTsFiles(PREVIEW_ROOT);

  it("forbids @tauri-apps/* dependencies and empty ui/src/ipc/ directory in FE-01", () => {
    const pkgJson = JSON.parse(fs.readFileSync(path.join(UI_ROOT, "package.json"), "utf8")) as {
      dependencies?: Record<string, string>;
      devDependencies?: Record<string, string>;
    };
    const allDeps = {
      ...pkgJson.dependencies,
      ...pkgJson.devDependencies,
    };
    const tauriDeps = Object.keys(allDeps).filter((dep) => dep.startsWith("@tauri-apps/"));
    expect(tauriDeps).toEqual([]);
    expect(fs.existsSync(path.join(SRC_ROOT, "ipc"))).toBe(false);

    for (const file of [...srcFiles, ...previewFiles]) {
      for (const spec of extractSpecifiers(file)) {
        expect(spec.startsWith("@tauri-apps/"), `${toPosixRel(file)} imported ${spec}`).toBe(false);
      }
    }
  });

  it("enforces all 5 static import forbidden-edge rules inside ui/src/**", () => {
    for (const file of srcFiles) {
      const relFrom = toPosixRel(file);
      const specs = extractSpecifiers(file);

      for (const spec of specs) {
        expect(spec.includes("..//"), relFrom).toBe(false);
        const resolved = resolveImportTarget(file, spec);
        if (!resolved) {
          continue;
        }
        const relTarget = toPosixRel(resolved);

        // Rule 1: ui/src/** must not escape ui/ or import preview/** or tests/**
        expect(relTarget.startsWith(".."), `${relFrom} -> ${relTarget}`).toBe(false);
        expect(relTarget.startsWith("preview/"), `${relFrom} -> ${relTarget}`).toBe(false);
        expect(relTarget.startsWith("tests/"), `${relFrom} -> ${relTarget}`).toBe(false);

        // Rule 2: ui/src/components/** must not import app/**, features/**, ipc/**, locales/**, preview/**
        if (relFrom.startsWith("src/components/")) {
          expect(relTarget.startsWith("src/app/"), `${relFrom} -> ${relTarget}`).toBe(false);
          expect(relTarget.startsWith("src/features/"), `${relFrom} -> ${relTarget}`).toBe(false);
          expect(relTarget.startsWith("src/ipc/"), `${relFrom} -> ${relTarget}`).toBe(false);
          expect(relTarget.startsWith("src/locales/"), `${relFrom} -> ${relTarget}`).toBe(false);
        }

        // Rule 3: ui/src/features/<A>/** must not import features/<B>/**, app/**, ipc/**
        const featMatch = /^src\/features\/([^/]+)\//.exec(relFrom);
        if (featMatch) {
          const ownFeature = featMatch[1];
          expect(relTarget.startsWith("src/app/"), `${relFrom} -> ${relTarget}`).toBe(false);
          expect(relTarget.startsWith("src/ipc/"), `${relFrom} -> ${relTarget}`).toBe(false);
          const targetFeatMatch = /^src\/features\/([^/]+)\//.exec(relTarget);
          if (targetFeatMatch) {
            expect(targetFeatMatch[1], `${relFrom} -> ${relTarget}`).toBe(ownFeature);
          }
        }

        // Rule 4: ui/src/app/** only imports feature public barrels (index.ts)
        if (relFrom.startsWith("src/app/")) {
          const targetFeatMatch = /^src\/features\/([^/]+)\/(.+)$/.exec(relTarget);
          if (targetFeatMatch) {
            expect(targetFeatMatch[2], `${relFrom} must import public barrel, got ${relTarget}`).toBe(
              "index.ts",
            );
          }
        }
      }
    }
  });

  it("keeps preview/demo wording and external font CDN links out of ui/src/** and ui/preview/index.html", () => {
    for (const file of srcFiles) {
      const content = fs.readFileSync(file, "utf8");
      expect(content.includes("离线预览"), toPosixRel(file)).toBe(false);
      expect(content.includes("原型演示"), toPosixRel(file)).toBe(false);
      expect(content.includes("fonts.googleapis.com"), toPosixRel(file)).toBe(false);
    }

    const previewHtml = fs.readFileSync(path.join(PREVIEW_ROOT, "index.html"), "utf8");
    expect(previewHtml.includes("fonts.googleapis.com")).toBe(false);
    expect(previewHtml.includes("http://")).toBe(false);
    expect(previewHtml.includes("https://")).toBe(false);
  });
});
