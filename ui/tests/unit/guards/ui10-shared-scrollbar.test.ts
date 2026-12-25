import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

function extractShellScrollbarList(shellCss: string): string[] {
  const matches = [...shellCss.matchAll(/:is\(([^()]+)\)::-webkit-scrollbar\b(?!-)/g)];
  if (matches.length === 0) return [];
  return matches[0]![1]!
    .split(",")
    .map((s) => s.trim().replace(/\s+/g, " "))
    .filter(Boolean);
}

export function findUncoveredScrollers(cssFiles: Map<string, string>, sharedList: Set<string>): string[] {
  const violations: string[] = [];
  for (const [file, css] of cssFiles) {
    const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const blockRe = /([^{}]+)\{([^{}]*)\}/g;
    let m: RegExpExecArray | null;
    while ((m = blockRe.exec(clean)) !== null) {
      const selectorText = m[1]!.trim();
      const body = m[2]!;
      if (selectorText.startsWith("@")) continue;
      if (!/(?:^|;|\s)overflow(?:-[xy])?\s*:\s*(?:auto|scroll)\b/.test(body)) continue;
      if (/scrollbar-width\s*:\s*none\b/.test(body)) continue;
      const parts = selectorText.split(",").map((s) => s.trim().replace(/\s+/g, " ")).filter(Boolean);
      for (const part of parts) {
        // Modifiers of the shared dialog body keep the base container's rule.
        if (part.includes(".mp-dialog-body")) continue;
        if (!sharedList.has(part)) {
          violations.push(`${file}: ${part} uses overflow auto/scroll without shared shell.css scrollbar rule`);
        }
      }
    }
  }
  return violations;
}

/** UI-19: a standard scrollbar-width/color declaration makes Chromium ignore the shared ::-webkit-scrollbar rule. */
export function findNativeScrollbarDeclarations(cssFiles: Map<string, string>): string[] {
  const violations: string[] = [];
  for (const [file, css] of cssFiles) {
    const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const blockRe = /([^{}]+)\{([^{}]*)\}/g;
    let m: RegExpExecArray | null;
    while ((m = blockRe.exec(clean)) !== null) {
      const selectorText = m[1]!.trim();
      const body = m[2]!;
      if (selectorText.startsWith("@")) continue;
      if (/scrollbar-color\s*:/.test(body)) {
        violations.push(`${file}: ${selectorText} declares scrollbar-color`);
      }
      for (const widthMatch of body.matchAll(/scrollbar-width\s*:\s*([^;]+)/g)) {
        if (widthMatch[1]!.trim() !== "none") {
          violations.push(`${file}: ${selectorText} declares a non-none scrollbar-width`);
        }
      }
    }
  }
  return violations;
}

export function findStrayScrollbarRules(cssFiles: Map<string, string>): string[] {
  const violations: string[] = [];
  for (const [file, css] of cssFiles) {
    if (file === "components/styles/components/shell.css") continue;
    const clean = css.replace(/\/\*[\s\S]*?\*\//g, "");
    const blockRe = /([^{}]+)\{([^{}]*)\}/g;
    let m: RegExpExecArray | null;
    while ((m = blockRe.exec(clean)) !== null) {
      const selectorText = m[1]!.trim();
      const body = m[2]!;
      if (!/::-webkit-scrollbar\b/.test(selectorText)) continue;
      if (/display\s*:\s*none/.test(body)) continue;
      // The shared form control's own sheet styles the textarea's inner scrollbar (CONS-R16).
      if (file === "components/styles/components/shared-controls.css" && selectorText.includes("textarea")) continue;
      violations.push(`${file}: ${selectorText} has its own scrollbar rule`);
    }
  }
  return violations;
}

describe("UI-10 / UI-19 shared scrollbar guard", () => {
  it("flags an uncovered scroll container in feature CSS", () => {
    const sample = new Map([["features/x/x.css", ".mp-x-list { overflow: auto; }"]]);
    expect(findUncoveredScrollers(sample, new Set([".mp-dialog-body"]))).toEqual([
      "features/x/x.css: .mp-x-list uses overflow auto/scroll without shared shell.css scrollbar rule",
    ]);
  });

  it("flags a native scrollbar declaration and a stray webkit rule", () => {
    expect(findNativeScrollbarDeclarations(new Map([["a.css", ".mp-x { scrollbar-width: thin; }"]]))).toEqual([
      "a.css: .mp-x declares a non-none scrollbar-width",
    ]);
    expect(findStrayScrollbarRules(new Map([["a.css", ".mp-x::-webkit-scrollbar { width: 4px; }"]]))).toEqual([
      "a.css: .mp-x::-webkit-scrollbar has its own scrollbar rule",
    ]);
    expect(findStrayScrollbarRules(new Map([["a.css", ".mp-x::-webkit-scrollbar { display: none; }"]]))).toEqual([]);
  });

  it("every scroll container in ui/src belongs to the single shared shell.css scrollbar rule", () => {
    const cssFiles = new Map(
      walkFiles(SRC_ROOT, [".css"]).map((rel) => [rel, fs.readFileSync(path.join(SRC_ROOT, rel), "utf8")]),
    );
    const shellCss = cssFiles.get("components/styles/components/shell.css") ?? "";
    const list = extractShellScrollbarList(shellCss);
    expect(list.length).toBeGreaterThan(0);
    const thumbMatches = [...shellCss.matchAll(/:is\(([^()]+)\)::-webkit-scrollbar-thumb(?::(?:hover|active))?\b/g)];
    expect(thumbMatches.length).toBe(3);
    const normalizedBase = list.join("|");
    for (const tm of thumbMatches) {
      const partList = tm[1]!.split(",").map((s) => s.trim().replace(/\s+/g, " ")).filter(Boolean);
      expect(partList.join("|")).toBe(normalizedBase);
    }
    expect(findUncoveredScrollers(cssFiles, new Set(list))).toEqual([]);
    expect(findNativeScrollbarDeclarations(cssFiles)).toEqual([]);
    expect(findStrayScrollbarRules(cssFiles)).toEqual([]);
  });
});
