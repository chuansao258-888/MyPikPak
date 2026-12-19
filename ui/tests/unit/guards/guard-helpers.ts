import fs from "node:fs";
import path from "node:path";
import postcss, { type AtRule, type Declaration, type Node, type Root, type Rule } from "postcss";

// Shared scanning helpers for the UI-R73a repository guards. All analysis functions
// are pure over in-memory (path -> source) maps so the guards' negative tests can
// feed synthetic violating samples.

export const UI_ROOT = path.resolve(import.meta.dirname, "..", "..", "..");
export const SRC_ROOT = path.join(UI_ROOT, "src");

export type SourceMap = Map<string, string>;

/** Relative file paths (forward slashes, sorted) under src for the guards to scan. */
export function walkFiles(root: string, extensions: readonly string[]): string[] {
  const out: string[] = [];
  const step = (dir: string) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const abs = path.join(dir, entry.name);
      if (entry.isDirectory()) step(abs);
      else if (extensions.some((ext) => entry.name.endsWith(ext))) {
        out.push(path.relative(root, abs).replaceAll("\\", "/"));
      }
    }
  };
  step(root);
  return out.sort();
}

export function readSources(root: string, files: readonly string[]): SourceMap {
  const map: SourceMap = new Map();
  for (const file of files) map.set(file, fs.readFileSync(path.join(root, file), "utf8"));
  return map;
}

function stripQuotedAndUrls(value: string): string {
  return value
    .replace(/url\((?:[^()]|\([^()]*\))*\)/gi, " ")
    .replace(/"(?:[^"\\]|\\.)*"/g, " ")
    .replace(/'(?:[^'\\]|\\.)*'/g, " ");
}

function findBalanced(value: string, nameStart: number, openParen: number): string {
  let depth = 0;
  for (let i = openParen; i < value.length; i++) {
    const c = value[i];
    if (c === "(") depth++;
    else if (c === ")") {
      depth--;
      if (depth === 0) return value.slice(nameStart, i + 1);
    }
  }
  return "";
}

// CSS named and system colour keywords (UI-R67 extension, W4 2026-12-19). Transparent,
// currentColor and CSS-wide keywords are not palette literals.
const NAMED_COLOR_KEYWORDS = new Set([
  "aliceblue", "antiquewhite", "aqua", "aquamarine", "azure", "beige", "bisque", "black",
  "blanchedalmond", "blue", "blueviolet", "brown", "burlywood", "cadetblue", "chartreuse",
  "chocolate", "coral", "cornflowerblue", "cornsilk", "crimson", "cyan", "darkblue",
  "darkcyan", "darkgoldenrod", "darkgray", "darkgreen", "darkgrey", "darkkhaki", "darkmagenta",
  "darkolivegreen", "darkorange", "darkorchid", "darkred", "darksalmon", "darkseagreen",
  "darkslateblue", "darkslategray", "darkslategrey", "darkturquoise", "darkviolet", "deeppink",
  "deepskyblue", "dimgray", "dimgrey", "dodgerblue", "firebrick", "floralwhite", "forestgreen",
  "fuchsia", "gainsboro", "ghostwhite", "gold", "goldenrod", "gray", "green", "greenyellow",
  "grey", "honeydew", "hotpink", "indianred", "indigo", "ivory", "khaki", "lavender",
  "lavenderblush", "lawngreen", "lemonchiffon", "lightblue", "lightcoral", "lightcyan",
  "lightgoldenrodyellow", "lightgray", "lightgreen", "lightgrey", "lightpink", "lightsalmon",
  "lightseagreen", "lightskyblue", "lightslategray", "lightslategrey", "lightsteelblue",
  "lightyellow", "lime", "limegreen", "linen", "magenta", "maroon", "mediumaquamarine",
  "mediumblue", "mediumorchid", "mediumpurple", "mediumseagreen", "mediumslateblue",
  "mediumspringgreen", "mediumturquoise", "mediumvioletred", "midnightblue", "mintcream",
  "mistyrose", "moccasin", "navajowhite", "navy", "oldlace", "olive", "olivedrab", "orange",
  "orangered", "orchid", "palegoldenrod", "palegreen", "paleturquoise", "palevioletred",
  "papayawhip", "peachpuff", "peru", "pink", "plum", "powderblue", "purple", "rebeccapurple",
  "red", "rosybrown", "royalblue", "saddlebrown", "salmon", "sandybrown", "seagreen",
  "seashell", "sienna", "silver", "skyblue", "slateblue", "slategray", "slategrey", "snow",
  "springgreen", "steelblue", "tan", "teal", "thistle", "tomato", "turquoise", "violet",
  "wheat", "white", "whitesmoke", "yellow", "yellowgreen",
  // CSS system colours
  "accentcolor", "accentcolortext", "activetext", "buttonborder", "buttonface", "buttontext",
  "canvas", "canvastext", "field", "fieldtext", "graytext", "highlight", "highlighttext",
  "linktext", "mark", "marktext", "selecteditem", "selecteditemtext", "visitedtext",
  // Deprecated CSS2 system colours still accepted by browsers
  "activeborder", "activecaption", "appworkspace", "background", "buttonhighlight",
  "buttonshadow", "captiontext", "inactiveborder", "inactivecaption", "inactivecaptiontext",
  "infobackground", "infotext", "menu", "menutext", "scrollbar", "threedarkshadow",
  "threedface", "threedhighlight", "threedlightshadow", "threedshadow", "window",
  "windowframe", "windowtext",
]);

export function findNamedColorKeywords(value: string): string[] {
  const cleaned = value
    .replace(/\/\*[\s\S]*?\*\//g, " ")
    .replace(/"(?:[^"\\]|\\.)*"/g, " ")
    .replace(/'(?:[^'\\]|\\.)*'/g, " ")
    .replace(/url\((?:[^()]|\([^()]*\))*\)/gi, " ");
  const found: string[] = [];
  // An identifier preceded by `-` is part of a custom property or longer name (e.g. var(--color-white)).
  for (const match of cleaned.matchAll(/(?<![\w-])([A-Za-z][A-Za-z0-9]*)(?![\w-])/g)) {
    const keyword = (match[1] as string).toLowerCase();
    if (NAMED_COLOR_KEYWORDS.has(keyword)) found.push(keyword);
  }
  return found;
}

function insideForcedColors(node: Node): boolean {
  for (let ancestor: Node | undefined = node.parent; ancestor; ancestor = ancestor.parent) {
    if (ancestor.type === "atrule") {
      const atRule = ancestor as AtRule;
      if (atRule.name.toLowerCase() === "media" && /forced-colors/i.test(atRule.params)) return true;
    }
  }
  return false;
}

/**
 * Literal-colour patterns in one CSS source: hex colours, rgb()/rgba()/hsl()/hsla()
 * literals (balanced parens, so nested calc()/var() are captured whole), fixed-px
 * blur(), and CSS named/system colour keywords (lower-cased). blur(calc(...)) and
 * blur(var(...)) respond to appearance settings, so they are not fixed pixel literals;
 * declarations inside `@media (forced-colors: active)` blocks are high-contrast system
 * mappings, not palette literals. Comments (postcss nodes) and quoted/url() payloads are
 * ignored. Patterns are whitespace-normalised so reflow does not orphan an entry.
 * Returns [pattern, occurrence-count] pairs sorted by pattern (UI-GUARD-R1: the
 * allowlist is count-keyed so a new occurrence of a listed literal cannot slip in).
 */
export function findLiteralColors(css: string): [string, number][] {
  const counts = new Map<string, number>();
  const add = (pattern: string): void => {
    counts.set(pattern, (counts.get(pattern) ?? 0) + 1);
  };
  const root: Root = postcss.parse(css);
  root.walkDecls((decl: Declaration) => {
    if (insideForcedColors(decl)) return;
    const value = stripQuotedAndUrls(decl.value);
    const hex = /#(?:[0-9a-fA-F]{8}|[0-9a-fA-F]{6}|[0-9a-fA-F]{4}|[0-9a-fA-F]{3})(?![0-9a-fA-F])/g;
    let m: RegExpExecArray | null;
    while ((m = hex.exec(value))) add(m[0]);
    const fn = /(?:^|[^\w-])(rgba?|hsla?)\(/gi;
    while ((m = fn.exec(value))) {
      // m[0] = [prefix char] + function name + "("; the ^ alternative has no prefix.
      const nameStart = /^[a-z]/i.test(m[0]) ? m.index : m.index + 1;
      const open = nameStart + (m[1] as string).length;
      const literal = findBalanced(value, nameStart, open);
      if (literal) add(literal.replace(/\s+/g, " "));
    }
    const blur = /(?:^|[^\w-])blur\(\s*\d*\.?\d+px\s*\)/gi;
    while ((m = blur.exec(value))) add(m[0].slice(m[0].startsWith("b") ? 0 : 1));
    for (const keyword of findNamedColorKeywords(decl.value)) add(keyword);
  });
  return [...counts].sort((a, b) => a[0].localeCompare(b[0]));
}

export interface JsxTag {
  /** Raw text between the tag name and the closing `>` of the opening tag. */
  attrs: string;
  line: number;
  start: number;
}

/** Locate every `<name ...>` opening tag, scanning attributes with brace/string balance. */
export function parseOpeningTags(source: string, name: string): JsxTag[] {
  const tags: JsxTag[] = [];
  const needle = `<${name}`;
  let idx = 0;
  while ((idx = source.indexOf(needle, idx)) !== -1) {
    const after = source[idx + needle.length];
    if (after && /[\w-]/.test(after)) {
      idx += needle.length;
      continue;
    }
    let i = idx + needle.length;
    let depth = 0;
    let quote: string | null = null;
    let end = -1;
    while (i < source.length) {
      const c = source[i];
      if (quote) {
        if (c === "\\") i++;
        else if (c === quote) quote = null;
      } else if (c === '"' || c === "'" || c === "`") quote = c;
      else if (c === "{") depth++;
      else if (c === "}") depth--;
      else if (c === ">" && depth === 0) {
        end = i;
        break;
      }
      i++;
    }
    if (end === -1) break;
    tags.push({
      attrs: source.slice(idx + needle.length, end),
      line: source.slice(0, idx).split("\n").length,
      start: idx,
    });
    idx = end;
  }
  return tags;
}

export function hasJsxAttr(attrs: string, name: string): boolean {
  return new RegExp(`(^|[\\s{])${name}=`).test(attrs);
}

/** Raw value text of a JSX attribute ("...", '...', or the {...} expression minus braces). */
export function jsxAttrValue(attrs: string, name: string): string | undefined {
  const m = new RegExp(`(^|[\\s{])${name}=(?:"|'|\{)`).exec(attrs);
  if (!m) return undefined;
  const valueStart = m.index + m[0].length;
  const opener = m[0][m[0].length - 1] as string;
  if (opener !== "{") {
    const close = attrs.indexOf(opener, valueStart);
    return attrs.slice(valueStart, close === -1 ? attrs.length : close);
  }
  let depth = 1;
  let quote: string | null = null;
  for (let i = valueStart; i < attrs.length; i++) {
    const c = attrs[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
    } else if (c === '"' || c === "'" || c === "`") quote = c;
    else if (c === "{") depth++;
    else if (c === "}") {
      depth--;
      if (depth === 0) return attrs.slice(valueStart, i);
    }
  }
  return attrs.slice(valueStart);
}

/**
 * Value of an attribute on this element only, ignoring attributes nested inside
 * other prop expressions (e.g. `footer={<Button onClick={...} />}`).
 */
export function directJsxAttrValue(attrs: string, name: string): string | undefined {
  let i = 0;
  while (i < attrs.length) {
    while (i < attrs.length && /\s/.test(attrs[i] as string)) i++;
    if (i >= attrs.length) break;
    if (attrs[i] === "{") {
      let depth = 0;
      let quote: string | null = null;
      for (; i < attrs.length; i++) {
        const ch = attrs[i];
        if (quote) {
          if (ch === "\\") i++;
          else if (ch === quote) quote = null;
        } else if (ch === '"' || ch === "'" || ch === "`") quote = ch;
        else if (ch === "{") depth++;
        else if (ch === "}") {
          depth--;
          if (depth === 0) {
            i++;
            break;
          }
        }
      }
      continue;
    }
    const start = i;
    while (i < attrs.length && /[\w$:.-]/.test(attrs[i] as string)) i++;
    const attrName = attrs.slice(start, i);
    if (!attrName) {
      i++;
      continue;
    }
    while (i < attrs.length && /\s/.test(attrs[i] as string)) i++;
    if (attrs[i] !== "=") continue;
    i++;
    while (i < attrs.length && /\s/.test(attrs[i] as string)) i++;
    const first = attrs[i];
    let value: string;
    if (first === '"' || first === "'") {
      const quote = first;
      i++;
      const valueStart = i;
      while (i < attrs.length && attrs[i] !== quote) {
        if (attrs[i] === "\\") i++;
        i++;
      }
      value = attrs.slice(valueStart, i);
      i++;
    } else if (first === "{") {
      i++;
      const valueStart = i;
      let depth = 1;
      let quote: string | null = null;
      for (; i < attrs.length; i++) {
        const ch = attrs[i];
        if (quote) {
          if (ch === "\\") i++;
          else if (ch === quote) quote = null;
        } else if (ch === '"' || ch === "'" || ch === "`") quote = ch;
        else if (ch === "{") depth++;
        else if (ch === "}") {
          depth--;
          if (depth === 0) break;
        }
      }
      value = attrs.slice(valueStart, i);
      i++;
    } else {
      const valueStart = i;
      while (i < attrs.length && !/\s/.test(attrs[i] as string)) i++;
      value = attrs.slice(valueStart, i);
    }
    if (attrName === name) return value;
  }
  return undefined;
}

/** Split a call's argument text at top-level commas (string/bracket aware). */
export function splitTopLevelArgs(args: string): string[] {
  const out: string[] = [];
  let depth = 0;
  let quote: string | null = null;
  let start = 0;
  for (let i = 0; i < args.length; i++) {
    const c = args[i];
    if (quote) {
      if (c === "\\") i++;
      else if (c === quote) quote = null;
      continue;
    }
    if (c === '"' || c === "'" || c === "`") quote = c;
    else if (c === "(" || c === "[" || c === "{") depth++;
    else if (c === ")" || c === "]" || c === "}") depth--;
    else if (c === "," && depth === 0) {
      out.push(args.slice(start, i));
      start = i + 1;
    }
  }
  out.push(args.slice(start));
  return out;
}

/** mp-* class tokens from a className attribute (string, ternary, or template literal). */
export function classNameTokens(attrs: string): string[] {
  const value = directJsxAttrValue(attrs, "className") ?? "";
  // Drop ${...} holes but keep the literal prefix (e.g. "mp-confirm-dialog--").
  const stripped = value.replace(/\$\{[^}]*/g, " ");
  return [...new Set([...stripped.matchAll(/mp-[A-Za-z][\w-]*/g)].map((m) => m[0]))];
}

/** Nearest enclosing function/component name before a source offset (for stable instance keys). */
export function enclosingComponent(source: string, offset: number): string {
  const head = source.slice(0, offset);
  let name = "";
  let pos = -1;
  // Top-level declarations only (line start), so nested helpers are skipped.
  for (const m of head.matchAll(/^(?:export\s+)?(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(/gm)) {
    if (m.index > pos) {
      pos = m.index;
      name = m[1] as string;
    }
  }
  for (const m of head.matchAll(/^(?:export\s+)?(?:const|let)\s+([A-Z][\w$]*)\s*=\s*(?:React\.)?(?:memo\()?(?:\([^)]*\)\s*=>|function)/gm)) {
    if (m.index > pos) {
      pos = m.index;
      name = m[1] as string;
    }
  }
  return name || "(module)";
}

export function classTokensOfCompound(compound: string): string[] {
  let text = "";
  let depth = 0;
  for (const c of compound) {
    if (c === "(") depth++;
    else if (c === ")") depth = Math.max(0, depth - 1);
    else if (depth === 0) text += c;
  }
  const colon = text.indexOf(":");
  if (colon >= 0) text = text.slice(0, colon);
  return [...text.matchAll(/\.([\w-]+)/g)].map((m) => m[1] as string);
}

/** Last compound selector of a selector (the element the rule actually styles). */
export function lastCompound(selector: string): string {
  const parts: string[] = [];
  let current = "";
  let depth = 0;
  for (const c of selector) {
    if (c === "(") depth++;
    else if (c === ")") depth = Math.max(0, depth - 1);
    if (depth === 0 && /[\s>+~]/.test(c)) {
      if (current.trim()) parts.push(current.trim());
      current = "";
    } else current += c;
  }
  if (current.trim()) parts.push(current.trim());
  return parts[parts.length - 1] ?? "";
}

const OFFSET_PROPS = new Set(["left", "right", "margin-left", "margin-right", "translate", "transform"]);

export function isOffsetDeclaration(decl: Declaration): boolean {
  const prop = decl.prop.toLowerCase();
  if (!OFFSET_PROPS.has(prop)) return false;
  return prop !== "transform" || /\btranslate[3dXYZw]*\(/i.test(decl.value);
}

export interface OffsetViolation {
  file: string;
  selector: string;
  prop: string;
  value: string;
  line: number;
}

/**
 * UI-R73a: rules whose last compound targets `.mp-dialog-panel` or a dialog variant class
 * (collected from Dialog className usage) must not set horizontal offset declarations.
 * Keyframe rules are exempt (open animation); descendant rules are not panel offsets.
 */
export function scanPanelOffsets(cssSources: SourceMap, panelClasses: ReadonlySet<string>): OffsetViolation[] {
  const violations: OffsetViolation[] = [];
  const dynamic = [...panelClasses].filter((c) => c.endsWith("--"));
  const statics = new Set([...panelClasses].filter((c) => !c.endsWith("--")));
  for (const [file, css] of cssSources) {
    let root: Root;
    try {
      root = postcss.parse(css, { from: file });
    } catch {
      continue;
    }
    root.walkRules((rule: Rule) => {
      for (let anc: Node | undefined = rule.parent; anc; anc = anc.parent) {
        if (anc.type === "atrule" && /keyframes$/i.test((anc as AtRule).name)) return;
      }
      const matched = rule.selectors.filter((sel) => {
        const tokens = classTokensOfCompound(lastCompound(sel));
        return tokens.some((t) => statics.has(t) || dynamic.some((d) => t.startsWith(d)));
      });
      if (matched.length === 0) return;
      rule.walkDecls((decl: Declaration) => {
        if (isOffsetDeclaration(decl)) {
          violations.push({
            file,
            selector: matched.join(", "),
            prop: decl.prop,
            value: decl.value.replace(/\s+/g, " "),
            line: decl.source?.start?.line ?? rule.source?.start?.line ?? 0,
          });
        }
      });
    });
  }
  return violations;
}

/** All dialog panel class tokens: shared base plus every Dialog/native-dialog className variant in TSX. */
export function collectPanelClasses(sources: SourceMap): Set<string> {
  const classes = new Set<string>(["mp-dialog-panel"]);
  for (const [file, source] of sources) {
    if (!file.endsWith(".tsx")) continue;
    for (const name of ["Dialog", "dialog"]) {
      for (const tag of parseOpeningTags(source, name)) {
        for (const token of classNameTokens(tag.attrs)) classes.add(token);
      }
    }
  }
  return classes;
}

// ---------------------------------------------------------------------------
// UIF (0.12.0) site-identity allowlist helpers. Every R17..R30 guard freezes
// today's tree in per-feature-folder files `allowlists/<rule>/<folder>.json`;
// entries are shrink-only. A new site fails and a stale entry (no longer
// present in the tree) also fails.
// ---------------------------------------------------------------------------

export interface SiteAllowlistEntry {
  file: string;
  snippet: string;
  reason: string;
}

export interface SiteViolation {
  file: string;
  snippet: string;
  line?: number;
}

export const STOCK_FREEZE_REASON = "stock-freeze 2026-12-16";

export function normalizeSnippet(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

export function lineNumberAt(source: string, offset: number): number {
  return source.slice(0, offset).split("\n").length;
}

export function lineSnippetAt(source: string, offset: number): string {
  return normalizeSnippet(source.split("\n")[lineNumberAt(source, offset) - 1] ?? "");
}

function blankCommentsRange(chars: string[], start: number, end: number): void {
  for (let i = start; i < end; i++) {
    if (chars[i] !== "\n" && chars[i] !== "\r") chars[i] = " ";
  }
}

/**
 * Replace `//` and `/* *\/` comments in TS/TSX with spaces while preserving every
 * offset and newline, so tag/line scanners never see commented-out code or CJK
 * comments. String and template literals are copied verbatim.
 */
export function stripTsComments(source: string): string {
  const chars = source.split("");
  let i = 0;
  while (i < chars.length) {
    const c = chars[i];
    const next = chars[i + 1];
    if (c === '"' || c === "'" || c === "`") {
      const quote = c;
      i++;
      while (i < chars.length) {
        if (chars[i] === "\\") {
          i += 2;
          continue;
        }
        if (chars[i] === quote) {
          i++;
          break;
        }
        i++;
      }
      continue;
    }
    if (c === "/" && next === "/") {
      const start = i;
      i += 2;
      while (i < chars.length && chars[i] !== "\n") i++;
      blankCommentsRange(chars, start, i);
      continue;
    }
    if (c === "/" && next === "*") {
      const start = i;
      i += 2;
      while (i < chars.length && !(chars[i] === "*" && chars[i + 1] === "/")) i++;
      i = Math.min(chars.length, i + 2);
      blankCommentsRange(chars, start, i);
      continue;
    }
    i++;
  }
  return chars.join("");
}

export interface JsxOpeningTag {
  name: string;
  attrs: string;
  line: number;
  start: number;
  end: number;
}

/** Locate every JSX opening tag (`<Name ...>`) in comment-stripped TSX. */
export function parseAllOpeningTags(source: string): JsxOpeningTag[] {
  const tags: JsxOpeningTag[] = [];
  const re = /<([A-Za-z][\w$.-]*)/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(source))) {
    const name = m[1] as string;
    const nameStart = m.index + 1;
    let i = re.lastIndex;
    let depth = 0;
    let quote: string | null = null;
    let end = -1;
    while (i < source.length) {
      const c = source[i];
      if (quote) {
        if (c === "\\") i++;
        else if (c === quote) quote = null;
      } else if (c === '"' || c === "'" || c === "`") quote = c;
      else if (c === "{") depth++;
      else if (c === "}") depth--;
      else if (c === ">" && depth === 0) {
        end = i;
        break;
      }
      i++;
    }
    if (end === -1) break;
    tags.push({
      name,
      attrs: source.slice(nameStart + name.length, end),
      line: lineNumberAt(source, m.index),
      start: m.index,
      end,
    });
  }
  return tags;
}

export interface CallExpressionSite {
  callee: string;
  text: string;
  args: string;
  line: number;
}

/** Locate `name(...)` calls (balanced parens, string-aware) in comment-stripped source. */
export function findCallExpressions(source: string, name: string): CallExpressionSite[] {
  const calls: CallExpressionSite[] = [];
  const re = new RegExp(`\\b(?:[\\w$]+\\s*\\.\\s*)*${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\s*\\(`, "g");
  let m: RegExpExecArray | null;
  while ((m = re.exec(source))) {
    const before = source.slice(Math.max(0, m.index - 20), m.index);
    if (/\bfunction\s+$/.test(before)) continue;
    const callee = normalizeSnippet(m[0].replace(/\s*\($/, ""));
    const open = m.index + m[0].length - 1;
    let depth = 0;
    let quote: string | null = null;
    let i = open;
    let close = -1;
    for (; i < source.length; i++) {
      const c = source[i];
      if (quote) {
        if (c === "\\") i++;
        else if (c === quote) quote = null;
      } else if (c === '"' || c === "'" || c === "`") quote = c;
      else if (c === "(") depth++;
      else if (c === ")") {
        depth--;
        if (depth === 0) {
          close = i;
          break;
        }
      }
    }
    if (close === -1) break;
    calls.push({
      callee,
      args: source.slice(open + 1, close),
      text: source.slice(m.index, close + 1),
      line: lineNumberAt(source, m.index),
    });
  }
  return calls;
}

/** Children text between an opening tag and its matching closing tag (empty for self-closing). */
export function jsxChildren(source: string, tag: JsxOpeningTag): string {
  if (/\/\s*$/.test(tag.attrs)) return "";
  const close = source.indexOf(`</${tag.name}>`, tag.end + 1);
  if (close === -1) return "";
  return source.slice(tag.end + 1, close);
}

export function loadSiteAllowlist(filePath: string): SiteAllowlistEntry[] {
  const raw: unknown = JSON.parse(fs.readFileSync(filePath, "utf8"));
  if (!Array.isArray(raw)) throw new Error(`${filePath} must be a JSON array of site entries`);
  const errors: string[] = [];
  for (const item of raw) {
    const entry = item as Partial<SiteAllowlistEntry>;
    if (typeof entry.file !== "string" || typeof entry.snippet !== "string" || typeof entry.reason !== "string" || !entry.reason.trim()) {
      errors.push(`invalid allowlist entry ${JSON.stringify(item)}`);
    }
  }
  if (errors.length > 0) throw new Error(errors.join("\n"));
  return raw as SiteAllowlistEntry[];
}

export const ALLOWLISTS_DIR = path.join(import.meta.dirname, "allowlists");
export const FEATURE_FOLDERS = ["files", "transfers", "library", "shares", "player", "shell"] as const;
export type FeatureFolder = (typeof FEATURE_FOLDERS)[number];

// UIF-03 Phase 2 partition: each feature folder file holds the frozen sites of
// one lane, so parallel lanes only edit their own allowlist file.
const FEATURE_FOLDER_BY_NAME: Record<string, FeatureFolder> = {
  files: "files",
  search: "files",
  uploads: "files",
  "batch-rename": "files",
  transfers: "transfers",
  "cloud-downloads": "transfers",
  history: "transfers",
  library: "library",
  collections: "library",
  shares: "shares",
  trash: "shares",
  duplicates: "shares",
  archive: "shares",
  player: "player",
  viewer: "player",
  "floating-bubble": "player",
  clipboard: "player",
  account: "shell",
  settings: "shell",
  login: "shell",
};

export function allowlistFolderFor(file: string): FeatureFolder {
  const rel = file.replaceAll("\\", "/").replace(/^ui\/src\//, "").replace(/^src\//, "");
  if (rel.startsWith("features/")) {
    const feature = rel.split("/")[1] ?? "";
    const folder = FEATURE_FOLDER_BY_NAME[feature];
    if (!folder) throw new Error(`unknown feature folder for allowlist file ${file}`);
    return folder;
  }
  if (rel === "locales/zh-CN/library.ts") return "library";
  if (rel === "domain/clipboard.ts") return "player";
  if (rel === "domain/keepPolicy.ts") return "shares";
  if (rel === "ViewerBootstrapShell.tsx") return "player";
  return "shell";
}

export function allowlistDir(rule: string): string {
  return path.join(ALLOWLISTS_DIR, rule);
}

export function listAllowlistFiles(dirPath: string): string[] {
  if (!fs.existsSync(dirPath)) throw new Error(`missing allowlist directory ${dirPath}`);
  const expected = FEATURE_FOLDERS.map((folder) => `${folder}.json`);
  const actual = fs.readdirSync(dirPath, { withFileTypes: true }).map((entry) => entry.name);
  const missing = expected.filter((name) => !actual.includes(name));
  const unexpected = actual.filter((name) => !expected.includes(name));
  if (missing.length > 0) throw new Error(`missing allowlist file(s) in ${dirPath}: ${missing.join(", ")}`);
  if (unexpected.length > 0) throw new Error(`unexpected allowlist file(s) in ${dirPath}: ${unexpected.join(", ")}`);
  return expected.map((name) => path.join(dirPath, name)).sort();
}

function assertEntriesInFolder(folder: FeatureFolder, file: string, entries: readonly unknown[]): void {
  for (const entry of entries) {
    const entryFile = (entry as { file?: unknown }).file;
    if (typeof entryFile !== "string") throw new Error(`${file} entry missing file: ${JSON.stringify(entry)}`);
    const actual = allowlistFolderFor(entryFile);
    if (actual !== folder) {
      throw new Error(`${file} contains entry for ${entryFile} (folder ${actual}), expected folder ${folder}`);
    }
  }
}

export function loadSiteAllowlistDir(dirPath: string): SiteAllowlistEntry[] {
  return listAllowlistFiles(dirPath).flatMap((file) => {
    const folder = path.basename(file, ".json") as FeatureFolder;
    const entries = loadSiteAllowlist(file);
    assertEntriesInFolder(folder, file, entries);
    return entries;
  });
}

export function loadJsonArrayDir<T>(dirPath: string): T[] {
  return listAllowlistFiles(dirPath).flatMap((file) => {
    const folder = path.basename(file, ".json") as FeatureFolder;
    const raw: unknown = JSON.parse(fs.readFileSync(file, "utf8"));
    if (!Array.isArray(raw)) throw new Error(`${file} must be a JSON array`);
    assertEntriesInFolder(folder, file, raw);
    return raw as T[];
  });
}

export function writeJsonArrayDir<T>(
  dirPath: string,
  entries: readonly T[],
  folderOf: (entry: T) => FeatureFolder,
): void {
  for (const folder of FEATURE_FOLDERS) {
    const list = entries.filter((entry) => folderOf(entry) === folder);
    fs.writeFileSync(
      path.join(dirPath, `${folder}.json`),
      `${JSON.stringify(list, null, 2).replace(/\n/g, "\r\n")}\r\n`,
      "utf8",
    );
  }
}

export function evaluateSiteAllowlist(
  violations: readonly SiteViolation[],
  allowlist: readonly SiteAllowlistEntry[],
): string[] {
  const keyOf = (file: string, snippet: string) => `${file}|${normalizeSnippet(snippet)}`;
  const actual = new Map<string, number>();
  for (const violation of violations) {
    const key = keyOf(violation.file, violation.snippet);
    actual.set(key, (actual.get(key) ?? 0) + 1);
  }
  const allowed = new Map<string, number>();
  for (const entry of allowlist) {
    const key = keyOf(entry.file, entry.snippet);
    allowed.set(key, (allowed.get(key) ?? 0) + 1);
  }
  const errors: string[] = [];
  for (const [key, count] of actual) {
    const extra = count - (allowed.get(key) ?? 0);
    if (extra > 0) {
      const [file, snippet] = key.split("|") as [string, string];
      for (let i = 0; i < extra; i++) errors.push(`new site ${file}: ${snippet}`);
    }
  }
  for (const [key, count] of allowed) {
    if ((actual.get(key) ?? 0) < count) {
      const [file, snippet] = key.split("|") as [string, string];
      errors.push(`stale allowlist entry ${file}: ${snippet}`);
    }
  }
  return errors.sort();
}

export function parseCssTrees(sources: SourceMap): { file: string; root: Root }[] {
  const trees: { file: string; root: Root }[] = [];
  for (const [file, css] of sources) {
    trees.push({ file, root: postcss.parse(css, { from: file }) });
  }
  return trees;
}

export function cssDeclarationSite(selector: string, decl: Declaration): string {
  return normalizeSnippet(`${selector} { ${decl.prop}: ${decl.value}; }`);
}

export function lineOfDecl(decl: Declaration): number {
  return decl.source?.start?.line ?? 0;
}

export interface CloseInstance {
  /** src-relative path, e.g. features/trash/dialogs/TrashConfirmDialog.tsx */
  file: string;
  /** enclosing component name (suffixed #N when one component renders several dialogs) */
  instance: string;
  via: "Dialog title" | "native close button";
  line: number;
}

export const SHARED_DIALOG_FILE = "components/Dialog.tsx";

/**
 * Every dialog instance that renders a header ✕:
 * - shared `<Dialog title=…>` usages — Dialog.tsx renders `.mp-detail-close` whenever title is set;
 * - native `<dialog>` components that render their own `.mp-detail-close` button.
 */
export function detectCloseInstances(sources: SourceMap): CloseInstance[] {
  const found: CloseInstance[] = [];
  const perKey = new Map<string, number>();
  const push = (entry: CloseInstance) => {
    const key = `${entry.file}#${entry.instance}`;
    const seen = perKey.get(key) ?? 0;
    perKey.set(key, seen + 1);
    if (seen > 0) entry.instance = `${entry.instance}#${seen + 1}`;
    found.push(entry);
  };
  for (const [file, source] of sources) {
    if (!file.endsWith(".tsx")) continue;
    const rel = file.replace(/^src\//, "");
    if (rel === SHARED_DIALOG_FILE) continue;
    for (const tag of parseOpeningTags(source, "Dialog")) {
      if (!hasJsxAttr(tag.attrs, "title")) continue;
      push({
        file: rel,
        instance: enclosingComponent(source, tag.start),
        via: "Dialog title",
        line: tag.line,
      });
    }
    const nativeDialogs = parseOpeningTags(source, "dialog");
    if (nativeDialogs.length > 0 && /className=(?:"[^"]*\bmp-detail-close\b|\{[^}]*mp-detail-close)/.test(source)) {
      for (const tag of nativeDialogs) {
        push({
          file: rel,
          instance: enclosingComponent(source, tag.start),
          via: "native close button",
          line: tag.line,
        });
      }
    }
  }
  return found.sort((a, b) => `${a.file}#${a.instance}`.localeCompare(`${b.file}#${b.instance}`));
}
