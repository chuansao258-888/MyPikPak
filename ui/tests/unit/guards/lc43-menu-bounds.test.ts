import fs from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";
import { SRC_ROOT, walkFiles } from "./guard-helpers";

const MENU_KEYS = [".mp-drive-menu", ".mp-context-menu"];

function menuRulesWithoutCap(cssFiles: Map<string, string>): string[] {
  const hits: string[] = [];
  for (const [file, raw] of cssFiles) {
    const css = raw.replace(/\/\*[\s\S]*?\*\//g, "");
    const blockRe = /([^{}]+)\{([^{}]*)\}/g;
    let m: RegExpExecArray | null;
    while ((m = blockRe.exec(css)) !== null) {
      const selector = m[1]!.trim();
      const body = m[2]!;
      if (selector.startsWith("@")) continue;
      const isMenu = MENU_KEYS.some((key) => selector.includes(key));
      if (!isMenu) continue;
      if (/max-height\s*:\s*none\b/.test(body)) hits.push(`${file}: ${selector}`);
    }
  }
  return hits;
}

describe("LC-43 menu height cap guard", () => {
  it("flags max-height: none in a menu rule", () => {
    const sample = new Map([
      ["components/styles/components/menu.css", ".mp-drive-menu:has(.x) { max-height: none; overflow: visible; }"],
    ]);
    expect(menuRulesWithoutCap(sample)).toEqual([
      "components/styles/components/menu.css: .mp-drive-menu:has(.x)",
    ]);
  });

  it("no menu rule drops the viewport height cap", () => {
    const cssFiles = new Map(
      walkFiles(SRC_ROOT, [".css"]).map((rel) => [rel, fs.readFileSync(path.join(SRC_ROOT, rel), "utf8")]),
    );
    expect(menuRulesWithoutCap(cssFiles)).toEqual([]);
    const menuCss = cssFiles.get("components/styles/components/menu.css") ?? "";
    expect(menuCss).toMatch(/\.mp-drive-menu\s*\{[^}]*max-height:[^;]*100vh/);
    expect(menuCss).not.toContain(":has(.mp-collection-recent-menu)");
  });
});
