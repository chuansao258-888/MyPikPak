import path from "node:path";
import postcss from "postcss";
import ts from "typescript";
import { describe, expect, it } from "vitest";
import {
  evaluateSiteAllowlist,
  loadSiteAllowlistDir,
  normalizeSnippet,
  readSources,
  SRC_ROOT,
  walkFiles,
  type SiteViolation,
  type SourceMap,
} from "./guard-helpers";
import { classNameTokensOfJsx, parseTsx } from "./tsx-guard-helpers";

// W4-A-10 (2026-12-19): shared styles stay inside components. `components/styles/**`
// may not import `features/**` stylesheets, and every className rendered by a
// `components/**` file must be defined by CSS under `components/**` (a shared
// component must not depend on a feature stylesheet). Stock sites live in
// allowlists/styles-ownership/<folder>.json (shrink-only).

export const STYLES_OWNERSHIP_ALLOWLIST = path.join(import.meta.dirname, "allowlists", "styles-ownership");
const STYLES_PREFIX = "components/styles/";

function importSpecifiers(css: string): string[] {
  const specs: string[] = [];
  let root;
  try {
    root = postcss.parse(css);
  } catch {
    return specs;
  }
  root.walkAtRules((atRule) => {
    if (atRule.name.toLowerCase() !== "import") return;
    const match = /(?:"([^"]+)"|'([^']+)'|url\(\s*(?:"([^"]+)"|'([^']+)'|([^)]+))\s*\))/.exec(atRule.params);
    const value = (match?.[1] ?? match?.[2] ?? match?.[3] ?? match?.[4] ?? match?.[5] ?? "").trim();
    if (value) specs.push(value);
  });
  return specs;
}

export function findStylesOwnershipImportViolations(sources: SourceMap): SiteViolation[] {
  const violations: SiteViolation[] = [];
  for (const [file, raw] of sources) {
    if (!file.startsWith(STYLES_PREFIX) || !file.endsWith(".css")) continue;
    for (const specifier of importSpecifiers(raw)) {
      const resolved = specifier.startsWith(".")
        ? path.posix.normalize(path.posix.join(path.posix.dirname(file), specifier))
        : specifier;
      if (!resolved.startsWith("features/") && !resolved.includes("/features/")) continue;
      violations.push({ file, snippet: normalizeSnippet(`@import "${specifier}";`) });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function collectComponentCssClasses(sources: SourceMap): Set<string> {
  const classes = new Set<string>();
  for (const [file, raw] of sources) {
    if (!file.startsWith("components/") || !file.endsWith(".css")) continue;
    let root;
    try {
      root = postcss.parse(raw, { from: file });
    } catch {
      continue;
    }
    root.walkRules((rule) => {
      for (const match of rule.selector.matchAll(/\.([A-Za-z_][\w-]*)/g)) classes.add(match[1] as string);
    });
  }
  return classes;
}

function collectComponentUsedClasses(sources: SourceMap): Map<string, Set<string>> {
  const used = new Map<string, Set<string>>();
  for (const [file, raw] of sources) {
    if (!file.startsWith("components/") || !file.endsWith(".tsx")) continue;
    const sourceFile = parseTsx(file, raw);
    const visit = (node: ts.Node): void => {
      if (ts.isJsxOpeningElement(node) || ts.isJsxSelfClosingElement(node)) {
        for (const token of classNameTokensOfJsx(node)) {
          // Template-literal prefixes (`mp-cat-${kind}`) are not complete class names.
          if (token.endsWith("-")) continue;
          const set = used.get(file) ?? new Set<string>();
          set.add(token);
          used.set(file, set);
        }
      }
      ts.forEachChild(node, visit);
    };
    visit(sourceFile);
  }
  return used;
}

export function findComponentClassOwnershipViolations(sources: SourceMap): SiteViolation[] {
  const defined = collectComponentCssClasses(sources);
  const violations: SiteViolation[] = [];
  for (const [file, tokens] of collectComponentUsedClasses(sources)) {
    for (const token of tokens) {
      if (defined.has(token)) continue;
      violations.push({ file, snippet: `.${token}` });
    }
  }
  return violations.sort((a, b) => `${a.file}|${a.snippet}`.localeCompare(`${b.file}|${b.snippet}`));
}

export function stockStylesOwnershipImportViolations(): SiteViolation[] {
  return findStylesOwnershipImportViolations(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"])));
}

export function stockComponentClassOwnershipViolations(): SiteViolation[] {
  const files = walkFiles(SRC_ROOT, [".css", ".tsx"]).filter((file) => file.startsWith("components/"));
  return findComponentClassOwnershipViolations(readSources(SRC_ROOT, files));
}

describe("styles_ownership_guard", () => {
  it("styles_ownership_seeded_feature_import_and_feature_only_class_fail_and_removing_them_passes", () => {
    const sample: SourceMap = new Map([
      ["components/styles/index.css", [
        '@import "./components/base.css";',
        '@import "../../features/login/login.css";',
      ].join("\n")],
      ["components/styles/components/base.css", ".mp-btn { height: 36px; }"],
      ["components/Demo.tsx", [
        "export function Demo() {",
        '  return <div className="mp-btn mp-feature-only"><span className={`mp-cat-${kind}`} /></div>;',
        "}",
      ].join("\n")],
      ["components/works/Shared.tsx", 'export function Shared() { return <span className="mp-shared-ok" />; }'],
      ["components/works/shared.css", ".mp-shared-ok { display: block; }"],
      ["features/demo/demo.css", ".mp-feature-only { color: white; }"],
    ]);
    const imports = findStylesOwnershipImportViolations(sample);
    expect(imports.map((violation) => `${violation.file}:${violation.snippet}`)).toEqual([
      'components/styles/index.css:@import "../../features/login/login.css";',
    ]);
    const classes = findComponentClassOwnershipViolations(sample);
    expect(classes.map((violation) => `${violation.file}:${violation.snippet}`)).toEqual([
      "components/Demo.tsx:.mp-feature-only",
    ]);
    expect(evaluateSiteAllowlist([...imports, ...classes], [])).toEqual([
      "new site components/Demo.tsx: .mp-feature-only",
      'new site components/styles/index.css: @import "../../features/login/login.css";',
    ]);

    const clean: SourceMap = new Map([
      ["components/styles/index.css", '@import "./components/base.css";'],
      ["components/styles/components/base.css", ".mp-btn { height: 36px; }"],
      ["components/Demo.tsx", 'export function Demo() { return <div className="mp-btn" />; }'],
    ]);
    expect(findStylesOwnershipImportViolations(clean)).toEqual([]);
    expect(findComponentClassOwnershipViolations(clean)).toEqual([]);
    expect(evaluateSiteAllowlist([], [])).toEqual([]);
  });

  it("styles_ownership_guard_passes_stock_tree_with_shrink_only_allowlist", { timeout: 30_000 }, () => {
    const allowlist = loadSiteAllowlistDir(STYLES_OWNERSHIP_ALLOWLIST);
    const imports = stockStylesOwnershipImportViolations();
    const classes = stockComponentClassOwnershipViolations();
    // W4 close-out (M1 batch, 2026-12-19): feature imports moved to the entries through
    // src/feature-styles.css and every shared-component class lives in a components
    // sheet; production stock is zero. Detection is proven by the seeded fixture above.
    expect(imports).toEqual([]);
    expect(classes).toEqual([]);
    expect(evaluateSiteAllowlist([...imports, ...classes], allowlist)).toEqual([]);
  });
});
