import { expect, type Page } from "@playwright/test";
import { readSources, SRC_ROOT, walkFiles } from "../../unit/guards/guard-helpers";
import { parseModules } from "../../unit/guards/cons-r16-registry";
import { isGeometryProperty, nestedSelectors, ownDeclarations, selectorSubject } from "../../unit/guards/cons-r16-selectors";
import { deriveSurfaces, isPageFile, parseSheet, surfaceOwners } from "../../unit/guards/cons-r16-surfaces";

// CONS-R16: `.mp-page small { font-size }` names no class (nor does `li.is-active`), so the source guard cannot tell
// whose `small` it is. Here the browser answers: such a rule may not match an element that
// carries a class of a shared component, nor a classless one directly inside such an element.

interface BareRule { file: string; selector: string }

let cached: { rules: BareRule[]; owned: string[] } | undefined;

function pageRules(): { rules: BareRule[]; owned: string[] } {
  if (cached) return cached;
  const css = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".css"]));
  const surfaces = deriveSurfaces(parseModules(readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".tsx", ".ts"]))), css);
  const rules: BareRule[] = [];
  for (const [file, source] of css) {
    const root = isPageFile(file) ? parseSheet(file, source) : "";
    if (typeof root === "string") continue;
    root.walkRules((rule) => {
      if (!ownDeclarations(rule).some((declaration) => isGeometryProperty(declaration.prop))) return;
      for (const selector of nestedSelectors(rule)) {
        const { compound } = selectorSubject(selector);
        const named = /\.(?!is-)/.test(compound);
        const keyframe = /^(?:from|to|[\d.]+%)$/.test(compound);
        if (!named && !keyframe) rules.push({ file, selector: selector.replace(/::[\w-]+$/, "") });
      }
    });
  }
  const owned = [...new Set([...surfaces.rendered.keys(), ...surfaces.received.keys()])]
    .filter((token) => !token.endsWith("-") && surfaceOwners(surfaces, [token]).some((owner) => owner.startsWith("components/")));
  cached = { rules, owned };
  return cached;
}

/** Page rules on bare elements that hit a part of a shared component in the current state. */
export async function bareRulesOnComponents(page: Page): Promise<string[]> {
  const { rules, owned } = pageRules();
  expect(rules.length, "bare page rules are read from the sources").toBeGreaterThan(0);
  return page.evaluate(({ rules, owned }) => {
    const classes = new Set(owned);
    const hits = new Set<string>();
    for (const { file, selector } of rules) {
      for (const element of document.querySelectorAll(selector)) {
        const holder = element.closest("[class]:not([class=''])");
        const own = [...holder?.classList ?? []].filter((name) => classes.has(name));
        if (own.length === 0) continue;
        const inside = holder === element ? "" : ` > ${element.tagName.toLowerCase()}`;
        hits.add(`${file}: ${selector} restyles .${own.join(".")}${inside}`);
      }
    }
    return [...hits].sort();
  }, { rules, owned });
}
