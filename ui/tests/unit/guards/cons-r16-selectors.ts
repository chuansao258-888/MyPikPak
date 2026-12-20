import { type AtRule, type Declaration, type Rule } from "postcss";

// CONS-R16 selector reading, shared by the control guard and the component-surface guard.

/** Geometry and surface properties that only a component's own sheet may declare.
 *  `font`, `all`, `zoom` and the logical sizes set the same values under another name. */
const GEOMETRY_PROPERTY =
  /^(?:all|zoom|font|font-family|font-size|font-weight|box-shadow|text-shadow|(?:min-|max-)?(?:height|block-size))$|^(?:padding|border|background)/;

export function isGeometryProperty(property: string): boolean {
  return GEOMETRY_PROPERTY.test(property.toLowerCase().replace(/^-(?:webkit|moz|ms|o)-/, ""));
}

/** Design tokens that feed geometry; redeclaring one restyles every component below it. */
const GEOMETRY_TOKEN = /^--(?:radius|space|font-size|shadow|surface|glass)-/;

export function isGeometryToken(property: string): boolean {
  return GEOMETRY_TOKEN.test(property);
}

/** Class tokens a selector can match, including `[class~="x"]`. A partial matcher
 *  (`*=`, `^=`, `$=`, `|=`) yields every known class its value can hit. */
export function selectorClassTokens(selector: string, known: Iterable<string> = []): string[] {
  const plain = selector.replace(/\\([^0-9a-fA-F])/g, "$1");
  const tokens = [...plain.matchAll(/\.([A-Za-z_][\w-]*)/g)].map((match) => match[1] as string);
  // `:not([class*="mp-btn"])` leaves the control out, it does not reach it.
  for (const match of plain.replace(/:not\([^)]*\)/g, "").matchAll(/\[\s*class\s*([~|^$*]?)=\s*(?:"([^"]*)"|'([^']*)'|([^\]\s]+))/g)) {
    const value = match[2] ?? match[3] ?? match[4] ?? "";
    if (match[1] === "" || match[1] === "~") tokens.push(...value.split(/\s+/).filter(Boolean));
    else if (value) tokens.push(...[...known].filter((name) => name.includes(value) || value.includes(name)));
  }
  return tokens;
}

/** Full selectors of a rule: nesting (`&` or descendant) and `@scope (.x)` are written out. */
export function nestedSelectors(rule: Rule): string[] {
  let parents = [""];
  for (let parent = rule.parent; parent; parent = parent.parent as typeof parent) {
    if (parent.type === "rule") {
      parents = nestedSelectors(parent as Rule);
      break;
    }
    if (parent.type === "atrule" && (parent as AtRule).name.toLowerCase() === "scope") {
      const scope = /^\s*\(([^)]*)\)/.exec((parent as AtRule).params)?.[1];
      if (scope) parents = scope.split(",").map((part) => part.trim());
      break;
    }
  }
  return rule.selectors.flatMap((selector) => parents.map((parent) => {
    if (/&|:scope/.test(selector)) return selector.replace(/&|:scope/g, parent);
    return parent ? `${parent} ${selector}` : selector;
  }));
}

/** Declarations written directly in the rule (conditional at-rules included, nested rules not). */
export function ownDeclarations(rule: Rule): Declaration[] {
  const own: Declaration[] = [];
  rule.walkDecls((declaration) => {
    let parent = declaration.parent;
    while (parent && parent.type !== "rule") parent = parent.parent as typeof parent;
    if (parent === rule) own.push(declaration);
  });
  return own;
}

function dropFunctions(selector: string, names: RegExp): string {
  let out = "";
  for (let index = 0; index < selector.length;) {
    const match = names.exec(selector.slice(index));
    if (!match || match.index !== 0) {
      out += selector[index];
      index += 1;
      continue;
    }
    let depth = 0;
    index += match[0].length - 1;
    do {
      if (selector[index] === "(") depth += 1;
      else if (selector[index] === ")") depth -= 1;
      index += 1;
    } while (depth > 0 && index < selector.length);
  }
  return out;
}

/** Compounds of a selector, left to right; combinators inside `()` and `[]` do not split. */
export function splitCompounds(selector: string): string[] {
  const parts: string[] = [];
  let current = "";
  let depth = 0;
  for (const char of selector) {
    if (char === "(" || char === "[") depth += 1;
    else if (char === ")" || char === "]") depth = Math.max(0, depth - 1);
    if (depth === 0 && /[\s>+~]/.test(char)) {
      if (current) parts.push(current);
      current = "";
    } else current += char;
  }
  if (current) parts.push(current);
  return parts;
}

export interface SelectorSubject {
  /** The compound of the element the rule styles. */
  compound: string;
  /** Classes of that element, or of its nearest classed ancestor when it has none. */
  tokens: string[];
}

/** `:has()` and `:not()` name other elements, so they never decide what is styled. */
export function selectorSubject(selector: string, known: Iterable<string> = []): SelectorSubject {
  const compounds = splitCompounds(dropFunctions(selector, /^:(?:has|not)\(/));
  const compound = compounds.at(-1) ?? "";
  for (let index = compounds.length - 1; index >= 0; index -= 1) {
    const tokens = selectorClassTokens(compounds[index] as string, known);
    if (tokens.length > 0) return { compound, tokens };
  }
  return { compound, tokens: [] };
}
