import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import { normalizeIpcError } from "../../src/ipc/client";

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

function extractSpecifiers(filePath: string, sourceText = fs.readFileSync(filePath, "utf8")): string[] {
  const sourceFile = ts.createSourceFile(filePath, sourceText, ts.ScriptTarget.ES2022, true);
  const specs: string[] = [];

  const visit = (node: ts.Node) => {
    if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument) &&
        ts.isStringLiteral(node.argument.literal)) {
      specs.push(node.argument.literal.text);
    } else if (ts.isImportEqualsDeclaration(node) &&
        ts.isExternalModuleReference(node.moduleReference) && node.moduleReference.expression &&
        ts.isStringLiteral(node.moduleReference.expression)) {
      specs.push(node.moduleReference.expression.text);
    } else if (ts.isImportDeclaration(node) && ts.isStringLiteral(node.moduleSpecifier)) {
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

function isPrivateFeatureImport(from: string, to: string): boolean {
  const portConsumer = from.startsWith("src/app/") || from.startsWith("src/ipc/") ||
    from === "src/main.tsx";
  const feature = /^src\/features\/[^/]+\/(.+)$/.exec(to);
  return portConsumer && feature !== null && feature[1] !== "index.ts";
}

describe("M0 architecture and isolation boundaries (FE-AC-09)", () => {
  const srcFiles = collectTsFiles(SRC_ROOT);
  const previewFiles = collectTsFiles(PREVIEW_ROOT);

  it("restricts Tauri and generated bindings to IPC and isolates preview", () => {
    const pkgJson = JSON.parse(fs.readFileSync(path.join(UI_ROOT, "package.json"), "utf8")) as {
      dependencies?: Record<string, string>;
      devDependencies?: Record<string, string>;
    };
    const allDeps = {
      ...pkgJson.dependencies,
      ...pkgJson.devDependencies,
    };
    const tauriDeps = Object.keys(allDeps).filter((dep) => dep.startsWith("@tauri-apps/"));
    expect(tauriDeps).toEqual(["@tauri-apps/api"]);

    for (const file of [...srcFiles, ...previewFiles]) {
      for (const spec of extractSpecifiers(file)) {
        const from = toPosixRel(file);
        const target = resolveImportTarget(file, spec);
        const to = target ? toPosixRel(target) : "";
        if (spec.startsWith("@tauri-apps/") || to.startsWith("src/ipc/generated/")) {
          expect(from.startsWith("src/ipc/"), `${from} imported ${spec}`).toBe(true);
        }
        if (from.startsWith("preview/")) {
          expect(to.startsWith("src/ipc/"), `${from} imported ${spec}`).toBe(false);
        }
      }
    }
  }, 30000);

  it("enforces static import forbidden-edge rules inside ui/src/**", () => {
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

        if (relFrom.startsWith("src/domain/")) {
          expect(relTarget.startsWith("src/domain/"), `${relFrom} -> ${relTarget}`).toBe(true);
        }
        if (relFrom.startsWith("src/components/")) {
          // CA-4 plus RU-07 allow pure formatting and the approved shared entry visual mapping.
          const allowedDomainImport = relTarget === "src/domain/format.ts" || relTarget === "src/domain/entryVisual.ts";
          expect(relTarget.startsWith("src/domain/") && !allowedDomainImport, `${relFrom} -> ${relTarget}`).toBe(false);
        }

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
          const allowedDomainImport = relTarget === "src/domain/format.ts" || relTarget === "src/domain/entryVisual.ts";
          expect(relTarget.startsWith("src/domain/") && !allowedDomainImport, `${relFrom} -> ${relTarget}`).toBe(false);
        }

        // Rule 3: ui/src/features/<A>/** must not import features/<B>/**, app/**, ipc/**
        const featMatch = /^src\/features\/([^/]+)\//.exec(relFrom);
        if (featMatch) {
          const ownFeature = featMatch[1];
          expect(relTarget.startsWith("src/app/"), `${relFrom} -> ${relTarget}`).toBe(false);
          expect(relTarget.startsWith("src/ipc/"), `${relFrom} -> ${relTarget}`).toBe(false);
          const targetFeatMatch = /^src\/features\/([^/]+)\//.exec(relTarget);
          const sharesUsesFilesPort = (ownFeature === "shares" || ownFeature === "search" || ownFeature === "collections")
          && relTarget === "src/features/files/index.ts";
          const playerUsesViewer = ownFeature === "player" && relTarget === "src/features/viewer/index.ts";
          // UPL-FIX TRF-DD04: FilesPage mounts the upload drop surface through the uploads facade.
          const filesUsesUploadsDrop = ownFeature === "files" && relTarget === "src/features/uploads/index.ts";
          if (targetFeatMatch && !sharesUsesFilesPort && !playerUsesViewer && !filesUsesUploadsDrop) {
            expect(targetFeatMatch[1], `${relFrom} -> ${relTarget}`).toBe(ownFeature);
          }
        }

        expect(isPrivateFeatureImport(relFrom, relTarget), `${relFrom} -> ${relTarget}`).toBe(false);
      }
    }
    const app = path.join(SRC_ROOT, "app", "App.tsx");
    const imports = extractSpecifiers(app, [
      'import type { SessionPort } from "../features/login/types";',
      'import type { SessionPort } from "../features/login";',
    ].join("\n"));
    const violations = imports.filter((specifier) => {
      const target = resolveImportTarget(app, specifier);
      return target !== null && isPrivateFeatureImport(toPosixRel(app), toPosixRel(target));
    });
    expect(violations).toEqual(["../features/login/types"]);
  }, 30000);

  it("keeps CA-4's formatter exception narrow", () => {
    const component = path.join(SRC_ROOT, "components", "BatchConfirmDialog.tsx");
    const formatTarget = resolveImportTarget(component, "../domain/format");
    const otherDomainTarget = resolveImportTarget(component, "../domain/id");
    expect(formatTarget && toPosixRel(formatTarget)).toBe("src/domain/format.ts");
    expect(otherDomainTarget && toPosixRel(otherDomainTarget)).toBe("src/domain/id.ts");
    expect(otherDomainTarget && toPosixRel(otherDomainTarget) === "src/domain/format.ts").toBe(false);
  }, 30000);

  it("normalizes framework and Rust ACL errors while dropping raw failures", () => {
    const denied = { code: "permission_denied", messageKey: "ipc.permission_denied", retry: "none" };
    expect(normalizeIpcError("capability_get not allowed on window denied")).toEqual(denied);
    expect(normalizeIpcError("Command capability_get not allowed by ACL")).toEqual(denied);
    expect(normalizeIpcError({ ...denied, raw: "internal" })).toEqual(denied);
    expect(normalizeIpcError("internal failure")).toEqual({
      code: "ipc_failed", messageKey: "ipc.failed", retry: "manual",
    });
  }, 30000);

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
  }, 30000);
});
