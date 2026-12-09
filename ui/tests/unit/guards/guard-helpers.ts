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

/**
 * Literal-colour patterns in one CSS source: hex colours, rgb()/rgba()/hsl()/hsla()
 * literals (balanced parens, so nested calc()/var() are captured whole), and fixed-px
 * blur(). blur(calc(...)) and blur(var(...)) respond to appearance settings, so they
 * are not fixed pixel literals. Comments (postcss nodes) and quoted/url() payloads are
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

/** mp-* class tokens from a className attribute (string, ternary, or template literal). */
export function classNameTokens(attrs: string): string[] {
  const value = jsxAttrValue(attrs, "className") ?? "";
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
