import fs from "node:fs";
import path from "node:path";
import ts from "typescript";
import { beforeEach, describe, expect, it, vi } from "vitest";

const IPC_DIR = path.resolve(import.meta.dirname, "../../../src/ipc");
const SRC_DIR = path.resolve(IPC_DIR, "..");

function ipcSourceFiles(): string[] {
  return fs
    .readdirSync(IPC_DIR, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith(".ts"))
    .map((entry) => path.join(IPC_DIR, entry.name))
    .sort();
}

function uiSourceFiles(dir = SRC_DIR): string[] {
  const files: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...uiSourceFiles(full));
    else if (entry.isFile() && /\.tsx?$/.test(entry.name)) files.push(full);
  }
  return files.sort();
}

function relFromSrc(file: string): string {
  return path.relative(SRC_DIR, file).split(path.sep).join("/");
}

const COMMANDS_IMPORT_ALLOWED = new Set(["ipc/commands.ts"]);
// Existing legitimate invoke site under ui/src/ipc/; nothing outside ipc/ may import it.
const INVOKE_IMPORT_ALLOWED = new Set(["ipc/generated/bindings.ts"]);

function isGeneratedBindings(specifier: string): boolean {
  return specifier === "generated/bindings" || specifier.endsWith("/generated/bindings");
}

function isTauriCore(specifier: string): boolean {
  return specifier === "@tauri-apps/api/core";
}

function importBoundaryFailures(): string[] {
  const failures: string[] = [];
  for (const file of uiSourceFiles()) {
    const rel = relFromSrc(file);
    const source = fs.readFileSync(file, "utf8");
    const sourceFile = ts.createSourceFile(file, source, ts.ScriptTarget.ES2022, true);
    const lineOf = (node: ts.Node) =>
      sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
    const visit = (node: ts.Node) => {
      if (
        ts.isImportDeclaration(node) &&
        ts.isStringLiteral(node.moduleSpecifier) &&
        node.importClause &&
        !node.importClause.isTypeOnly
      ) {
        const spec = node.moduleSpecifier.text;
        const bindings = node.importClause.namedBindings;
        if (isTauriCore(spec)) {
          if (bindings && ts.isNamespaceImport(bindings)) {
            failures.push(
              `${rel}:${lineOf(node)}: namespace import from @tauri-apps/api/core can bypass the invoke proxy`,
            );
          } else if (bindings && ts.isNamedImports(bindings)) {
            for (const element of bindings.elements) {
              if (element.isTypeOnly) continue;
              const imported = element.propertyName?.text ?? element.name.text;
              if (
                imported === "invoke" &&
                !(rel.startsWith("ipc/") && INVOKE_IMPORT_ALLOWED.has(rel))
              ) {
                failures.push(
                  `${rel}:${lineOf(element)}: invoke from @tauri-apps/api/core is only allowed under ui/src/ipc/ (existing legitimate site: ui/src/ipc/generated/bindings.ts)`,
                );
              }
            }
          }
        }
        if (isGeneratedBindings(spec) && !COMMANDS_IMPORT_ALLOWED.has(rel)) {
          if (bindings && ts.isNamespaceImport(bindings)) {
            failures.push(
              `${rel}:${lineOf(node)}: namespace import of generated/bindings can bypass ui/src/ipc/commands.ts`,
            );
          } else if (bindings && ts.isNamedImports(bindings)) {
            for (const element of bindings.elements) {
              if (element.isTypeOnly) continue;
              const imported = element.propertyName?.text ?? element.name.text;
              if (imported === "commands") {
                failures.push(
                  `${rel}:${lineOf(element)}: commands must be imported from ui/src/ipc/commands.ts, not generated/bindings`,
                );
              }
            }
          }
        }
      }
      if (
        ts.isExportDeclaration(node) &&
        !node.isTypeOnly &&
        node.moduleSpecifier &&
        ts.isStringLiteral(node.moduleSpecifier)
      ) {
        const spec = node.moduleSpecifier.text;
        if (isGeneratedBindings(spec)) {
          if (!node.exportClause) {
            failures.push(
              `${rel}:${lineOf(node)}: wildcard re-export of generated/bindings can bypass ui/src/ipc/commands.ts`,
            );
          } else if (ts.isNamedExports(node.exportClause)) {
            for (const element of node.exportClause.elements) {
              if (element.isTypeOnly) continue;
              if ((element.propertyName?.text ?? element.name.text) === "commands") {
                failures.push(
                  `${rel}:${lineOf(element)}: commands must not be re-exported from generated/bindings`,
                );
              }
            }
          }
        }
        if (isTauriCore(spec) && node.exportClause && ts.isNamedExports(node.exportClause)) {
          for (const element of node.exportClause.elements) {
            if (element.isTypeOnly) continue;
            if ((element.propertyName?.text ?? element.name.text) === "invoke") {
              failures.push(
                `${rel}:${lineOf(element)}: invoke must not be re-exported from @tauri-apps/api/core`,
              );
            }
          }
        }
      }
      if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
        const importedModule = node.arguments[0];
        if (importedModule && ts.isStringLiteral(importedModule)) {
          const spec = importedModule.text;
          if (isTauriCore(spec)) {
            failures.push(
              `${rel}:${lineOf(node)}: dynamic import of @tauri-apps/api/core can bypass the invoke proxy`,
            );
          }
          if (isGeneratedBindings(spec) && !COMMANDS_IMPORT_ALLOWED.has(rel)) {
            failures.push(
              `${rel}:${lineOf(node)}: dynamic import of generated/bindings can bypass ui/src/ipc/commands.ts`,
            );
          }
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return failures;
}

describe("GATE-A1 IPC entry-point source scan", () => {
  // Full ui/src TypeScript AST scan: exceeds the 5 s default under parallel load (same as cons-r16-inline-geometry).
  it("only ui/src/ipc/commands.ts imports commands from generated/bindings and invoke stays in ipc/", { timeout: 30_000 }, () => {
    expect(importBoundaryFailures()).toEqual([]);
  });
});

describe("GATE-A1 callIpc command attribution source scan", () => {
  it("every callIpc call passes a non-empty string literal command first", () => {
    const failures: string[] = [];
    for (const file of ipcSourceFiles()) {
      const source = fs.readFileSync(file, "utf8");
      const sourceFile = ts.createSourceFile(file, source, ts.ScriptTarget.ES2022, true);
      const visit = (node: ts.Node) => {
        if (
          ts.isCallExpression(node) &&
          ts.isIdentifier(node.expression) &&
          node.expression.text === "callIpc"
        ) {
          const line = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile)).line + 1;
          const rel = path.relative(path.resolve(IPC_DIR, "../.."), file).split(path.sep).join("/");
          const first = node.arguments[0];
          const literal =
            first && (ts.isStringLiteral(first) || ts.isNoSubstitutionTemplateLiteral(first))
              ? first.text
              : null;
          if (!literal) {
            failures.push(`${rel}:${line}: callIpc first argument is not a string literal`);
          } else if (literal.trim().length === 0) {
            failures.push(`${rel}:${line}: callIpc command literal is empty`);
          }
          if (node.arguments.length !== 2) {
            failures.push(
              `${rel}:${line}: callIpc must have exactly 2 arguments (command, invoke), got ${node.arguments.length}`,
            );
          }
        }
        ts.forEachChild(node, visit);
      };
      visit(sourceFile);
    }
    expect(failures).toEqual([]);
  });
});

const logged = vi.hoisted(() => [] as string[]);
const commands = vi.hoisted(() => ({
  driveList: vi.fn(),
  driveSubscribeChanges: vi.fn(),
  diagnosticsLogUi: vi.fn(),
}));

vi.mock("../../../src/ipc/diagnostics", () => ({
  logUiDiagnostic: (_level: string, _source: string, message: string) => {
    logged.push(message);
  },
}));
vi.mock("../../../src/ipc/generated/bindings", () => ({ commands }));
vi.mock("@tauri-apps/api/webviewWindow", () => ({
  getCurrentWebviewWindow: () => ({ label: "workspace" }),
}));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class Channel {
    id = 1;
    onmessage?: (message: unknown) => void;
    constructor(onmessage?: (message: unknown) => void) {
      this.onmessage = onmessage;
    }
  },
}));

import { callIpc } from "../../../src/ipc/client";
import { commands as guardedCommands } from "../../../src/ipc/commands";
import { createDriveAdapter } from "../../../src/ipc/driveAdapter";

describe("GATE-A1 callIpc JSON payload preflight", () => {
  beforeEach(() => {
    logged.length = 0;
    commands.driveList.mockReset().mockResolvedValue({ items: [], nextCursor: null });
    commands.driveSubscribeChanges.mockReset().mockResolvedValue(null);
  });

  it("rejects a DOM Element payload with invalid_ipc_payload naming the command", async () => {
    const { drivePort } = createDriveAdapter({ operations: [] });
    const element = document.createElement("button");
    await expect(
      drivePort.listDirectory({
        parentId: null,
        expectedSessionId: "S",
        origin: element,
      } as never),
    ).rejects.toMatchObject({
      code: "invalid_ipc_payload",
      operationId: "drive_list",
    });
    expect(commands.driveList).not.toHaveBeenCalled();
    expect(logged.some((line) => line.includes("code=invalid_ipc_payload") && line.includes("op=drive_list"))).toBe(true);
  });

  it("rejects functions and cycles in IPC payloads", async () => {
    const { drivePort } = createDriveAdapter({ operations: [] });
    await expect(
      drivePort.listDirectory({ parentId: null, expectedSessionId: "S", callback: () => {} } as never),
    ).rejects.toMatchObject({ code: "invalid_ipc_payload", operationId: "drive_list" });
    const cyclic: Record<string, unknown> = { parentId: null, expectedSessionId: "S" };
    cyclic.self = cyclic;
    await expect(drivePort.listDirectory(cyclic as never)).rejects.toMatchObject({
      code: "invalid_ipc_payload",
      operationId: "drive_list",
    });
    expect(commands.driveList).not.toHaveBeenCalled();
  });

  it("preflights a command invoked after an await inside the callIpc closure", async () => {
    const element = document.createElement("button");
    await expect(
      callIpc("lifetime_check", async () => {
        await Promise.resolve();
        return guardedCommands.driveList({ origin: element } as never);
      }),
    ).rejects.toMatchObject({
      code: "invalid_ipc_payload",
      operationId: "driveList",
    });
    expect(commands.driveList).not.toHaveBeenCalled();
    expect(
      logged.some((line) =>
        line.includes("code=invalid_ipc_payload") && line.includes("op=driveList"),
      ),
    ).toBe(true);
  });

  it("allows a Tauri Channel payload without serializing or cloning it", async () => {
    const { drivePort } = createDriveAdapter({ operations: [] });
    drivePort.subscribeChanges?.({ expectedSessionId: "S" } as never, () => {});
    await vi.waitFor(() => expect(commands.driveSubscribeChanges).toHaveBeenCalledTimes(1));
    const sentArgs = commands.driveSubscribeChanges.mock.calls[0] as unknown[];
    expect(sentArgs[0]).toEqual({ expectedSessionId: "S" });
    expect((sentArgs[1] as { constructor: { name: string } }).constructor.name).toBe("Channel");
    expect(logged.some((line) => line.includes("invalid_ipc_payload"))).toBe(false);
  });
});
