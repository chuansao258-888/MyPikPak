import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const SRC_ROOT = path.join(UI_ROOT, "src");

function collectFiles(dir: string, filePattern: RegExp): string[] {
  if (!fs.existsSync(dir)) {
    return [];
  }
  const results: string[] = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectFiles(full, filePattern));
    } else if (filePattern.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

function relative(file: string): string {
  return path.relative(UI_ROOT, file).split(path.sep).join("/");
}

const CUSTOM_PROPERTY_DECLARATION = /(--[a-zA-Z0-9_-]+)\s*:/g;
const CUSTOM_PROPERTY_REFERENCE = /var\(\s*(--[a-zA-Z0-9_-]+)/g;
const SET_PROPERTY_CALL = /setProperty\(\s*["'`](--[a-zA-Z0-9_-]+)["'`]/g;
const STYLE_OBJECT_KEY = /["'`](--[a-zA-Z0-9_-]+)["'`]\s*:/g;

function collectDefinedTokens(): Set<string> {
  const defined = new Set<string>();
  for (const file of collectFiles(SRC_ROOT, /\.css$/)) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(CUSTOM_PROPERTY_DECLARATION)) {
      if (match[1]) {
        defined.add(match[1]);
      }
    }
  }
  for (const file of collectFiles(SRC_ROOT, /\.(ts|tsx)$/)) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(SET_PROPERTY_CALL)) {
      if (match[1]) {
        defined.add(match[1]);
      }
    }
    for (const match of text.matchAll(STYLE_OBJECT_KEY)) {
      if (match[1]) {
        defined.add(match[1]);
      }
    }
  }
  return defined;
}

function collectZLayerTokens(): Map<string, number> {
  const tokens = new Map<string, number>();
  for (const file of collectFiles(SRC_ROOT, /\.css$/)) {
    const text = fs.readFileSync(file, "utf8");
    for (const match of text.matchAll(/(--z-[a-zA-Z0-9_-]+)\s*:\s*(\d+)/g)) {
      if (match[1] && match[2]) {
        tokens.set(match[1], Number(match[2]));
      }
    }
  }
  return tokens;
}

function ruleBodies(text: string, selector: string): string[] {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const pattern = new RegExp(`${escaped}\\s*\\{([^}]*)\\}`, "g");
  return [...text.matchAll(pattern)].flatMap((match) => (match[1] ? [match[1]] : []));
}

function zIndexDeclarations(body: string): string[] {
  return [...body.matchAll(/z-index\s*:\s*([^;]+);/g)].flatMap((match) =>
    match[1] ? [match[1].trim()] : [],
  );
}

function resolveZIndex(value: string, zTokens: Map<string, number>): number | undefined {
  const direct = /^var\((--[a-zA-Z0-9_-]+)\)$/.exec(value);
  const directToken = direct?.[1];
  if (directToken) {
    return zTokens.get(directToken);
  }
  const calc = /^calc\(\s*var\((--[a-zA-Z0-9_-]+)\)\s*-\s*(\d+)\s*\)$/.exec(value);
  const calcToken = calc?.[1];
  const calcOffset = calc?.[2];
  if (calcToken && calcOffset) {
    const base = zTokens.get(calcToken);
    return base === undefined ? undefined : base - Number(calcOffset);
  }
  if (/^\d+$/.test(value)) {
    return Number(value);
  }
  return undefined;
}

const CSS_FILES = collectFiles(SRC_ROOT, /\.css$/);
const DEFINED_TOKENS = collectDefinedTokens();
const Z_TOKENS = collectZLayerTokens();

describe("CSS custom-property integrity (FE-CSS-04)", () => {
  it("defines every custom property referenced by var() under ui/src/**/*.css", () => {
    const missing: string[] = [];
    for (const file of CSS_FILES) {
      const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
      lines.forEach((line, index) => {
        for (const match of line.matchAll(CUSTOM_PROPERTY_REFERENCE)) {
          const token = match[1];
          if (token && !DEFINED_TOKENS.has(token)) {
            missing.push(`${relative(file)}:${index + 1} references undefined ${token}`);
          }
        }
      });
    }
    expect(missing).toEqual([]);
  });

  it("keeps the toast on the z-toast layer", () => {
    const toastCss = fs.readFileSync(
      path.join(SRC_ROOT, "components/styles/components/toast.css"),
      "utf8",
    );
    const bodies = ruleBodies(toastCss, ".mp-toast");
    expect(bodies.length).toBeGreaterThan(0);
    const declarations = bodies.flatMap(zIndexDeclarations);
    expect(declarations).toContain("var(--z-toast)");
    for (const value of declarations) {
      const resolved = resolveZIndex(value, Z_TOKENS);
      expect(resolved).toBe(Z_TOKENS.get("--z-toast"));
    }
  });

  it("keeps the collections drawer below the dialog layer", () => {
    const collectionsCss = fs.readFileSync(
      path.join(SRC_ROOT, "features/collections/collections.css"),
      "utf8",
    );
    const bodies = ruleBodies(collectionsCss, ".mp-collections-sidebar");
    const declarations = bodies.flatMap(zIndexDeclarations);
    expect(declarations.length).toBeGreaterThan(0);
    const dialogLayer = Z_TOKENS.get("--z-dialog");
    expect(dialogLayer).toBeDefined();
    for (const value of declarations) {
      const resolved = resolveZIndex(value, Z_TOKENS);
      expect(resolved).toBeDefined();
      expect(resolved ?? Number.POSITIVE_INFINITY).toBeLessThan(dialogLayer ?? 0);
    }
  });
});