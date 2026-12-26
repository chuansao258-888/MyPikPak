import path from "node:path";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  lineNumberAt,
  loadSiteAllowlistDir,
  readSources,
  SRC_ROOT,
  stripTsComments,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";

// UIF R18: floating layers (menus, popovers, selects) clamp/flip through
// `useFloatingPlacement`; feature/component call sites must not hand-clamp against
// window.innerWidth/innerHeight or position elements with getBoundingClientRect +
// style.left/top. Frozen stock sites are in allowlists/r18-floating/<folder>.json.

export const R18_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "r18-floating");

const WINDOW_CLAMP = /window\.innerWidth\s*-|window\.innerHeight\s*-|Math\.(?:min|max)\([^\n;]*window\.inner(?:Width|Height)/g;
const RECT_POSITION = /style\.(?:left|top)\b|left:\s*\w+\.(?:left|right|x)\b/;
const FLOATING_ENTRY_PREFIX = "components/floating/";

function inScope(file: string): boolean {
  return (file.startsWith("features/") || file.startsWith("components/")) && !file.startsWith(FLOATING_ENTRY_PREFIX);
}

export function findR18Violations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!inScope(file)) continue;
    const source = stripTsComments(raw);
    const lines = source.split("\n");
    const hitLines = new Map<number, string>();
    for (const match of source.matchAll(WINDOW_CLAMP)) {
      const line = lineNumberAt(source, match.index ?? 0);
      hitLines.set(line, lines[line - 1] ?? "");
    }
    if (file.endsWith(".tsx") && /getBoundingClientRect\(/.test(source) && RECT_POSITION.test(source)) {
      for (const match of source.matchAll(/getBoundingClientRect\(/g)) {
        const line = lineNumberAt(source, match.index ?? 0);
        hitLines.set(line, lines[line - 1] ?? "");
      }
    }
    for (const [line, text] of [...hitLines].sort((a, b) => a[0] - b[0])) {
      violations.push({ file, snippet: text.replace(/\s+/g, " ").trim(), line });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockR18Violations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".ts", ".tsx"]);
  return findR18Violations(readSources(SRC_ROOT, files));
}

describe("uif_r18_floating", () => {
  it("r18_seeded_violation_new_inner_width_and_rect_style_position_fail", () => {
    const sample: SourceMap = new Map([
      ["features/demo/NewMenu.tsx", [
        'function NewMenu({ x }: { x: number }) {',
        '  return <div style={{ left: Math.min(x, window.innerWidth - 223), top: 0 }} />;',
        '}',
      ].join("\n")],
      ["features/demo/RectMenu.tsx", [
        'function open(anchor: HTMLElement, menu: HTMLElement) {',
        '  const rect = anchor.getBoundingClientRect();',
        '  menu.style.left = `${rect.left}px`;',
        '}',
      ].join("\n")],
      ["features/demo/Responsive.tsx", 'const compact = window.innerWidth <= 1120;'],
    ]);
    const violations = findR18Violations(sample);
    expect(violations.map((v) => `${v.file}: ${v.snippet}`)).toEqual(expect.arrayContaining([
      expect.stringContaining("features/demo/NewMenu.tsx: return <div style={{ left: Math.min(x, window.innerWidth - 223), top: 0 }} />;"),
      expect.stringContaining("features/demo/RectMenu.tsx: const rect = anchor.getBoundingClientRect();"),
    ]));
    expect(violations.some((v) => v.file === "features/demo/Responsive.tsx")).toBe(false);
    expect(evaluateSiteAllowlist(violations, [])).toHaveLength(2);
  });

  it("r18_allowlist_rejects_stale_entries", () => {
    const entry = { file: "features/demo/Old.tsx", snippet: "old", reason: "stock-freeze 2026-12-16" };
    expect(evaluateSiteAllowlist([], [entry])).toEqual(["stale allowlist entry features/demo/Old.tsx: old"]);
  });

  it("r18_floating_guard_passes_stock_tree_with_shrink_only_allowlist", () => {
    expect(evaluateSiteAllowlist(stockR18Violations(), loadSiteAllowlistDir(R18_ALLOWLIST))).toEqual([]);
  });
});

/** UI-85: a menu never touches the control that opened it. */
export function findTouchingMenus(sources: SourceMap): string[] {
  return [...sources].filter(([file]) => inScope(file)).flatMap(([file, source]) =>
    [...stripTsComments(source).matchAll(/\boffset=\{0\}|\boffset:\s*0\s*[,}]/g)].map((match) => `${file}:${match[0]}`));
}

describe("UI-85 distance between a menu and its button", () => {
  it("finds a menu without a distance", () => {
    expect(findTouchingMenus(new Map([["components/A.tsx", "<DriveMenu offset={0} />"]]))).toHaveLength(1);
    expect(findTouchingMenus(new Map([["components/A.tsx", "<DriveMenu offset={4} />"]]))).toEqual([]);
  });

  it("no menu of the app touches its button", () => {
    expect(findTouchingMenus(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"])))).toEqual([]);
  });
});
