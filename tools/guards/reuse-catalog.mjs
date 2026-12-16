#!/usr/bin/env node
// G10 reuse catalog generator: scans UI and Rust entry points and writes tools/guards/reuse-catalog.json.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = process.cwd();
const CATALOG_REL = "tools/guards/reuse-catalog.json";
const CATALOG_ABS = path.join(ROOT, CATALOG_REL);

const RUST_ROOTS = [
  "crates/domain/src",
  "crates/core/src",
  "crates/desktop/src/wiring",
  "crates/desktop/src/platform",
];
const TS_DOMAIN_ROOT = "ui/src/domain";
const TS_COMPONENTS_ROOT = "ui/src/components";
const TS_COMPONENTS_INDEX = "ui/src/components/index.ts";

export const STOP_WORDS = new Set([
  "the", "a", "an", "and", "or", "of", "to", "in", "is", "are", "was", "were", "be", "been",
  "being", "as", "at", "by", "for", "from", "on", "off", "with", "without", "into", "onto",
  "over", "under", "this", "that", "these", "those", "it", "its", "if", "else", "then", "than",
  "so", "not", "no", "yes", "do", "does", "did", "done", "has", "have", "had", "will", "would",
  "can", "could", "should", "may", "might", "must", "return", "returns", "let", "const", "var",
  "function", "fn", "pub", "mut", "self", "true", "false", "null", "undefined", "none", "some",
  "ok", "err", "string", "str", "number", "boolean", "void", "any", "unknown", "export", "import",
  "default", "new", "type", "interface", "class", "struct", "enum", "impl", "use", "mod", "ref",
  "match", "async", "await", "throw", "try", "catch", "typeof", "instanceof", "keyof", "extends",
  "implements", "readonly", "public", "private", "protected", "static", "get", "set", "value",
  "values", "item", "items", "data", "result", "results", "option", "options", "args", "arg",
  "param", "params", "props", "prop", "el", "element", "elements", "obj", "object", "tmp", "temp",
  "res", "ret", "out", "crate", "super", "where", "loop", "while", "break", "continue", "switch",
  "case", "let", "mutable", "usize", "isize", "bool", "vec", "into", "iter", "map", "owned",
  "borrowed", "copy", "clone", "debug", "display", "from", "try_from", "try_into", "derive",
]);

export function splitWords(word) {
  return String(word)
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .replace(/([A-Z]+)([A-Z][a-z])/g, "$1 $2")
    .split(/[^A-Za-z0-9]+/)
    .map((w) => w.toLowerCase())
    .filter(Boolean);
}

export function tokenizeText(text, { keepStopWords = false } = {}) {
  const tokens = [];
  const words = String(text ?? "").match(/[A-Za-z][A-Za-z0-9]*/g) ?? [];
  for (const word of words) {
    for (const part of splitWords(word)) {
      if (part.length < 2) continue;
      if (!keepStopWords && STOP_WORDS.has(part)) continue;
      tokens.push(part);
    }
  }
  return tokens;
}

export function pathTokens(relPath) {
  const tokens = [];
  for (const seg of String(relPath).split(/[\/\\._-]+/)) {
    if (!seg) continue;
    for (const part of splitWords(seg)) {
      if (part.length >= 2) tokens.push(part);
    }
  }
  return tokens;
}

export function normalizeSignature(text) {
  let s = String(text ?? "").replace(/\s+/g, " ").trim();
  s = s.replace(/[;{]\s*$/, "").trim();
  if (s.length > 300) s = s.slice(0, 299).trimEnd() + "…";
  return s;
}

function toRel(abs) {
  return path.relative(ROOT, abs).split(path.sep).join("/");
}

function walkFiles(dirRel, predicate, out = []) {
  const abs = path.join(ROOT, dirRel);
  if (!fs.existsSync(abs)) return out;
  const entries = fs.readdirSync(abs, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of entries) {
    const rel = `${dirRel}/${entry.name}`;
    if (entry.isDirectory()) {
      walkFiles(rel, predicate, out);
    } else if (entry.isFile() && predicate(rel)) {
      out.push(rel);
    }
  }
  return out;
}

export function isTestLikePath(rel) {
  if (/(^|\/)tests?\//.test(rel)) return true;
  if (/\.test\.[cm]?[jt]sx?$/.test(rel)) return true;
  if (/\.spec\.[cm]?[jt]sx?$/.test(rel)) return true;
  const base = rel.slice(rel.lastIndexOf("/") + 1);
  if (base === "tests.rs" || base.endsWith("_tests.rs") || base.endsWith("_perf.rs")) return true;
  return false;
}

function lineStartsOf(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === "\n") starts.push(i + 1);
  }
  return starts;
}

export function extractDocTs(lines, declIdx) {
  let i = declIdx - 1;
  while (i >= 0) {
    const t = lines[i].trim();
    if (t === "") return "";
    if (t.endsWith("*/")) {
      let start = i;
      while (start >= 0 && !lines[start].includes("/*")) start -= 1;
      if (start < 0) return "";
      for (let k = start; k <= i; k += 1) {
        let line = lines[k].trim();
        line = line.replace(/^\/\*\*?/, "").replace(/\*\/$/, "").trim();
        line = line.replace(/^\*\s?/, "").trim();
        if (line) return line;
      }
      return "";
    }
    if (t.startsWith("//")) {
      let start = i;
      while (start - 1 >= 0 && lines[start - 1].trim().startsWith("//")) start -= 1;
      return lines[start].trim().replace(/^\/\/\/?\s?/, "").trim();
    }
    break;
  }
  return "";
}

export function extractDocRust(lines, declIdx) {
  let i = declIdx - 1;
  while (i >= 0) {
    const t = lines[i].trim();
    if (t === "") return "";
    if (t.startsWith("#[")) {
      if (!t.includes("]")) {
        let up = i - 1;
        while (up >= 0 && !lines[up].includes("#[") && !lines[up].trim().startsWith("///")) up -= 1;
        if (up >= 0 && lines[up].trim().startsWith("#[")) {
          i = up - 1;
          continue;
        }
      }
      i -= 1;
      continue;
    }
    if (t.startsWith("///")) {
      let start = i;
      while (start - 1 >= 0 && lines[start - 1].trim().startsWith("///")) start -= 1;
      return lines[start].trim().replace(/^\/\/\/\s?/, "").trim();
    }
    if (t.endsWith("*/")) {
      let start = i;
      while (start >= 0 && !lines[start].includes("/*")) start -= 1;
      if (start < 0) return "";
      for (let k = start; k <= i; k += 1) {
        let line = lines[k].trim();
        line = line.replace(/^\/\*\*?/, "").replace(/\*\/$/, "").trim();
        line = line.replace(/^\*\s?/, "").trim();
        if (line) return line;
      }
      return "";
    }
    return "";
  }
  return "";
}

// Generic brace scanner used for body extraction in both catalog and dup-check.
// The body starts only after the parameter list so destructured/inline-type
// parameter braces are part of the signature, not the body.
export function extractBody(text, declLineIdx, lang = "ts") {
  const starts = lineStartsOf(text);
  const start = starts[Math.max(0, declLineIdx)] ?? 0;
  let i = start;
  let state = "normal";
  let quoteChar = "";
  let braceDepth = 0;
  let parenDepth = 0;
  let bracketDepth = 0;
  let skipTypeBraceDepth = 0;
  let sawCloseParen = false;
  let inReturnType = false;
  let started = false;
  const prevNonSpace = (pos) => {
    let k = pos - 1;
    while (k >= start && /\s/.test(text[k])) k -= 1;
    return k >= start ? text.slice(Math.max(start, k - 1), k + 1) : "";
  };
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (state === "line") {
      if (ch === "\n") state = "normal";
      i += 1;
      continue;
    }
    if (state === "block") {
      if (ch === "*" && next === "/") { state = "normal"; i += 2; continue; }
      i += 1;
      continue;
    }
    if (state === "quote") {
      if (ch === "\\") { i += 2; continue; }
      if (ch === quoteChar) { state = "normal"; i += 1; continue; }
      if (ch === "\n" && quoteChar !== "`") { state = "normal"; i += 1; continue; }
      i += 1;
      continue;
    }
    if (ch === "/" && next === "/") { state = "line"; i += 2; continue; }
    if (ch === "/" && next === "*") { state = "block"; i += 2; continue; }
    if (ch === '"' || ch === "`") { state = "quote"; quoteChar = ch; i += 1; continue; }
    if (ch === "'") {
      if (lang === "rs") {
        if (next === "\\") {
          let j = i + 2;
          while (j < text.length && text[j] !== "'" && text[j] !== "\n") j += 1;
          if (text[j] === "'") { i = j + 1; continue; }
        } else if (text[i + 2] === "'") {
          i += 3;
          continue;
        }
        i += 1;
        continue;
      }
      state = "quote";
      quoteChar = ch;
      i += 1;
      continue;
    }
    if (!started && ch === "(") { parenDepth += 1; i += 1; continue; }
    if (!started && ch === ")") {
      if (parenDepth > 0) {
        parenDepth -= 1;
        if (parenDepth === 0) sawCloseParen = true;
      }
      i += 1;
      continue;
    }
    if (!started && ch === "[") { bracketDepth += 1; i += 1; continue; }
    if (!started && ch === "]") {
      if (bracketDepth > 0) bracketDepth -= 1;
      i += 1;
      continue;
    }
    if (!started && lang === "ts" && sawCloseParen && parenDepth === 0 && bracketDepth === 0 && ch === ":" && !inReturnType) {
      inReturnType = true;
      i += 1;
      continue;
    }
    if (ch === "{") {
      if (!started && (parenDepth > 0 || bracketDepth > 0)) { i += 1; continue; }
      if (!started && skipTypeBraceDepth > 0) { skipTypeBraceDepth += 1; i += 1; continue; }
      if (!started && lang === "ts" && inReturnType) {
        const prev = prevNonSpace(i);
        const startsTypeBrace = prev.endsWith(":") || prev.endsWith("|") || prev.endsWith("&") || prev.endsWith("(") || prev.endsWith("<") || prev.endsWith(",") || prev === "=>";
        if (startsTypeBrace) {
          skipTypeBraceDepth = 1;
          i += 1;
          continue;
        }
      }
      started = true;
      braceDepth += 1;
      i += 1;
      continue;
    }
    if (ch === "}") {
      if (!started && skipTypeBraceDepth > 0) {
        skipTypeBraceDepth -= 1;
        i += 1;
        continue;
      }
      if (started) {
        braceDepth -= 1;
        if (braceDepth === 0) return text.slice(start, i + 1);
      }
      i += 1;
      continue;
    }
    if (!started && ch === ";" && parenDepth === 0 && bracketDepth === 0 && skipTypeBraceDepth === 0) {
      return text.slice(start, i + 1);
    }
    if (!started && ch === "\n" && parenDepth === 0 && bracketDepth === 0 && skipTypeBraceDepth === 0) {
      // single-line signature without braces (e.g. arrow expression); stop after a few lines
      const snippet = text.slice(start, i);
      if (/^\s*(?:export\s+)?(?:async\s+)?function\b/.test(snippet) || /=>/.test(snippet)) {
        return snippet;
      }
    }
    i += 1;
    if (i - start > 40000) break;
  }
  return text.slice(start, Math.min(text.length, start + 4000));
}

function skipTsString(text, i) {
  const quote = text[i];
  let j = i + 1;
  while (j < text.length) {
    if (text[j] === "\\") { j += 2; continue; }
    if (text[j] === quote) return j + 1;
    if (text[j] === "\n" && quote !== "`") return j;
    j += 1;
  }
  return j;
}

function scanTsEnd(text, startOffset, mode) {
  let i = startOffset;
  let paren = 0;
  let bracket = 0;
  let angle = 0;
  let sawParen = false;
  let afterParen = false;
  const limit = Math.min(text.length, startOffset + 2000);
  while (i < limit) {
    const ch = text[i];
    const next = text[i + 1];
    if (ch === "/" && next === "/") {
      while (i < limit && text[i] !== "\n") i += 1;
      continue;
    }
    if (ch === "/" && next === "*") {
      const end = text.indexOf("*/", i + 2);
      i = end < 0 ? limit : end + 2;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") { i = skipTsString(text, i); continue; }
    if (mode === "const" && !sawParen && ch === "=" && paren === 0 && bracket === 0 && next !== ">") {
      afterParen = true;
      i += 1;
      while (i < limit && /\s/.test(text[i])) i += 1;
      if (text.startsWith("async", i) && /\s/.test(text[i + 5] ?? "")) {
        i += 5;
        while (i < limit && /\s/.test(text[i])) i += 1;
      }
      if (text[i] === "<") {
        let d = 0;
        while (i < limit) {
          if (text[i] === "<") d += 1;
          else if (text[i] === ">") { d -= 1; if (d === 0) { i += 1; break; } }
          i += 1;
        }
        while (i < limit && /\s/.test(text[i])) i += 1;
      }
      if (text[i] === "(") { sawParen = true; continue; }
      // non-function const: stop at newline or semicolon
      while (i < limit && text[i] !== ";" && text[i] !== "\n") {
        if (text[i] === '"' || text[i] === "'" || text[i] === "`") { i = skipTsString(text, i); continue; }
        i += 1;
      }
      return i;
    }
    if (ch === "(") { paren += 1; sawParen = true; i += 1; continue; }
    if (ch === ")") {
      paren = Math.max(0, paren - 1);
      if (paren === 0 && sawParen) afterParen = true;
      i += 1;
      continue;
    }
    if (ch === "[") { bracket += 1; i += 1; continue; }
    if (ch === "]") { bracket = Math.max(0, bracket - 1); i += 1; continue; }
    if (ch === "<" && afterParen && paren === 0) { angle += 1; i += 1; continue; }
    if (ch === ">" && angle > 0) { angle -= 1; i += 1; continue; }
    if (ch === "{") {
      if (mode === "arrow" && paren === 0 && bracket === 0) {
        return i;
      }
      if (mode === "const" && afterParen && paren === 0) return i;
      if (mode === "fn" && afterParen && paren === 0) return i;
      if (mode === "type" && paren === 0) return i;
      i += 1;
      continue;
    }
    if (ch === ";") {
      if (mode === "arrow" || mode === "fn" || mode === "typealias") return i;
    }
    if ((mode === "arrow" || mode === "const") && paren === 0 && ch === "=" && next === ">") {
      return i + 2;
    }
    if (mode === "typealias" && ch === ";" && paren === 0) return i;
    if (mode === "fn" && afterParen && paren === 0 && ch === "\n") {
      // keep scanning; return type may be on next lines
    }
    i += 1;
  }
  return Math.min(text.length, i);
}

export function extractTsDecls(text, { exportedOnly = true } = {}) {
  const lines = text.split(/\r?\n/);
  const starts = lineStartsOf(text);
  const decls = new Map();
  for (let idx = 0; idx < lines.length; idx += 1) {
    const line = lines[idx];
    let name = null;
    let kindBase = null;
    let mode = null;
    let m;
    if ((m = line.match(/^\s*export\s+(?:declare\s+)?(?:async\s+)?function\s+([A-Za-z_$][\w$]*)/))) {
      name = m[1]; kindBase = "function"; mode = "fn";
    } else if ((m = line.match(/^\s*export\s+(?:declare\s+)?(?:abstract\s+)?class\s+([A-Za-z_$][\w$]*)/))) {
      name = m[1]; kindBase = "class"; mode = "type";
    } else if ((m = line.match(/^\s*export\s+(?:declare\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)/))) {
      name = m[1]; kindBase = "const"; mode = "const";
    } else if ((m = line.match(/^\s*export\s+(?:declare\s+)?interface\s+([A-Za-z_$][\w$]*)/))) {
      name = m[1]; kindBase = "interface"; mode = "type";
    } else if ((m = line.match(/^\s*export\s+(?:declare\s+)?enum\s+([A-Za-z_$][\w$]*)/))) {
      name = m[1]; kindBase = "enum"; mode = "type";
    } else if ((m = line.match(/^\s*export\s+(?:declare\s+)?type\s+([A-Za-z_$][\w$]*)\b/))) {
      name = m[1]; kindBase = "type"; mode = "typealias";
    } else if (!exportedOnly) {
      if ((m = line.match(/^\s*(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\b/))) {
        name = m[1]; kindBase = "function"; mode = "fn";
      } else if ((m = line.match(/^\s*(?:abstract\s+)?class\s+([A-Za-z_$][\w$]*)\b/))) {
        name = m[1]; kindBase = "class"; mode = "type";
      } else if ((m = line.match(/^\s*(?:const|let)\s+([A-Za-z_$][\w$]*)\s*(?::[^=]*)?=/))) {
        name = m[1]; kindBase = "const"; mode = "const";
      }
    }
    if (!name || decls.has(name)) continue;
    if (line.trim().startsWith("//") || line.trim().startsWith("*")) continue;
    const endOffset = scanTsEnd(text, starts[idx], mode);
    let rawSig = text.slice(starts[idx], endOffset);
    if (kindBase === "const" && mode === "const" && !rawSig.includes("(")) {
      // keep value declarations short and single line
      rawSig = rawSig.split(/\r?\n/)[0];
    }
    const signature = normalizeSignature(rawSig);
    const doc = extractDocTs(lines, idx);
    decls.set(name, {
      name,
      kindBase,
      line: idx + 1,
      signature,
      doc,
    });
  }
  return decls;
}

function sanitizeRust(text) {
  const chars = text.split("");
  const blank = (from, to) => {
    for (let k = from; k < to; k += 1) if (chars[k] !== "\n") chars[k] = " ";
  };
  let i = 0;
  while (i < text.length) {
    if (text[i] === "/" && text[i + 1] === "/") {
      let j = i;
      while (j < text.length && text[j] !== "\n") j += 1;
      blank(i, j);
      i = j;
      continue;
    }
    if (text[i] === "/" && text[i + 1] === "*") {
      let j = i + 2;
      let depth = 1;
      while (j < text.length && depth > 0) {
        if (text[j] === "/" && text[j + 1] === "*") { depth += 1; j += 2; continue; }
        if (text[j] === "*" && text[j + 1] === "/") { depth -= 1; j += 2; continue; }
        j += 1;
      }
      blank(i, j);
      i = j;
      continue;
    }
    const rawPrefix = text[i] === "r" ? i + 1 : (text[i] === "b" || text[i] === "c") && text[i + 1] === "r" ? i + 2 : -1;
    if (rawPrefix >= 0) {
      let j = rawPrefix;
      let hashes = 0;
      while (text[j] === "#") { hashes += 1; j += 1; }
      if (text[j] === '"') {
        const endSeq = `"${"#".repeat(hashes)}`;
        const close = text.indexOf(endSeq, j + 1);
        const end = close < 0 ? text.length : close + endSeq.length;
        blank(i, end);
        i = end;
        continue;
      }
    }
    if (text[i] === '"') {
      let j = i + 1;
      while (j < text.length) {
        if (text[j] === "\\") { j += 2; continue; }
        if (text[j] === '"') { j += 1; break; }
        j += 1;
      }
      const end = Math.min(j, text.length);
      blank(i, end);
      i = end;
      continue;
    }
    if (text[i] === "'") {
      let j = i + 1;
      if (text[j] === "\\") {
        j += 2;
        while (j < text.length && text[j] !== "'" && text[j] !== "\n") j += 1;
      } else {
        j = i + 2;
      }
      if (text[j] === "'") {
        blank(i, j + 1);
        i = j + 1;
        continue;
      }
      i += 1;
      continue;
    }
    i += 1;
  }
  return chars.join("");
}

function findMatchingBraceInSan(san, openIdx) {
  let depth = 0;
  for (let i = openIdx; i < san.length; i += 1) {
    if (san[i] === "{") depth += 1;
    else if (san[i] === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
  }
  return -1;
}

function inSpanRanges(spans, offset) {
  for (const [start, end] of spans) {
    if (offset >= start && offset < end) return true;
  }
  return false;
}

function findAttachedItemEnd(san, pos) {
  let i = pos;
  while (i < san.length) {
    while (i < san.length && /\s/.test(san[i])) i += 1;
    if (san[i] === "#" && san[i + 1] === "[") {
      let depth = 0;
      let j = i + 1;
      while (j < san.length) {
        if (san[j] === "[") depth += 1;
        else if (san[j] === "]") {
          depth -= 1;
          if (depth === 0) { j += 1; break; }
        }
        j += 1;
      }
      i = j;
      continue;
    }
    break;
  }
  let paren = 0;
  let bracket = 0;
  while (i < san.length) {
    const ch = san[i];
    if (ch === "(") paren += 1;
    else if (ch === ")") paren = Math.max(0, paren - 1);
    else if (ch === "[") bracket += 1;
    else if (ch === "]") bracket = Math.max(0, bracket - 1);
    else if (ch === "{" && paren === 0 && bracket === 0) {
      const close = findMatchingBraceInSan(san, i);
      return close < 0 ? san.length : close + 1;
    } else if (ch === ";" && paren === 0 && bracket === 0) {
      return i + 1;
    }
    i += 1;
  }
  return san.length;
}

function computeRustTestSpans(san) {
  const spans = [];
  const innerRe = /#\s*!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  let m;
  while ((m = innerRe.exec(san))) {
    spans.push([m.index, san.length]);
  }
  const outerRe = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  while ((m = outerRe.exec(san))) {
    if (inSpanRanges(spans, m.index)) continue;
    const end = findAttachedItemEnd(san, m.index + m[0].length);
    spans.push([m.index, end]);
    outerRe.lastIndex = Math.max(outerRe.lastIndex, end);
  }
  return spans;
}

export function rustTestSpans(text) {
  return computeRustTestSpans(sanitizeRust(text));
}

function lineIndexAtOffset(starts, offset) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (starts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

export function extractRustDecls(text) {
  const lines = text.split(/\r?\n/);
  const starts = lineStartsOf(text);
  const san = sanitizeRust(text);
  const sanLines = san.split(/\r?\n/);
  const testSpans = computeRustTestSpans(san);
  const decls = [];

  const implOpenSet = new Set();
  for (let idx = 0; idx < lines.length; idx += 1) {
    const lineSan = sanLines[idx] ?? "";
    if (!/^\s*(?:unsafe\s+)?impl\b/.test(lineSan)) continue;
    const offset = starts[idx] ?? 0;
    if (inSpanRanges(testSpans, offset)) continue;
    let j = offset;
    let paren = 0;
    let bracket = 0;
    while (j < san.length) {
      const ch = san[j];
      if (ch === "(") paren += 1;
      else if (ch === ")") paren = Math.max(0, paren - 1);
      else if (ch === "[") bracket += 1;
      else if (ch === "]") bracket = Math.max(0, bracket - 1);
      else if (ch === "{" && paren === 0 && bracket === 0) break;
      else if (ch === ";" && paren === 0 && bracket === 0) { j = -1; break; }
      j += 1;
    }
    if (j < 0 || j >= san.length) continue;
    const close = findMatchingBraceInSan(san, j);
    if (close < 0) continue;
    implOpenSet.add(j);
    idx = Math.max(idx, lineIndexAtOffset(starts, close));
  }

  const lineState = [];
  const stack = [];
  let lastDelim = 0;
  for (let li = 0; li < lines.length; li += 1) {
    const lineStart = starts[li] ?? 0;
    const lineEnd = li + 1 < starts.length ? starts[li + 1] - 1 : san.length;
    lineState[li] = {
      top: stack.length > 0 ? stack[stack.length - 1] : "root",
      allowed: stack.every((kind) => kind === "mod" || kind === "impl"),
    };
    for (let i = lineStart; i < lineEnd; i += 1) {
      const ch = san[i];
      if (ch === "{") {
        let kind;
        if (implOpenSet.has(i)) {
          kind = "impl";
        } else {
          const segment = san.slice(lastDelim + 1, i);
          const km = segment.match(/\b(fn|impl|mod|struct|enum|trait|union)\b/);
          const word = km ? km[1] : "";
          if (word === "fn") kind = "fn";
          else if (word === "mod") kind = "mod";
          else if (word === "impl") kind = "impl";
          else if (word === "struct" || word === "enum" || word === "trait" || word === "union") kind = word;
          else kind = "other";
        }
        stack.push(kind);
        lastDelim = i;
      } else if (ch === "}") {
        stack.pop();
        lastDelim = i;
      } else if (ch === ";") {
        lastDelim = i;
      }
    }
  }

  for (let idx = 0; idx < lines.length; idx += 1) {
    const line = lines[idx];
    const lineSan = sanLines[idx] ?? "";
    const offset = starts[idx] ?? 0;
    if (inSpanRanges(testSpans, offset)) continue;
    const state = lineState[idx];
    if (!state || !state.allowed) continue;
    let itemKind = null;
    let name = null;
    let hasVisibility = false;
    let m;
    if ((m = lineSan.match(/^\s*(pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern)\s+)*fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/))) {
      itemKind = "fn";
      name = m[2];
      hasVisibility = Boolean(m[1]);
    } else if ((m = lineSan.match(/^\s*(pub(?:\s*\([^)]*\))?\s+)?(struct|enum|trait)\s+([A-Za-z_][A-Za-z0-9_]*)\b/))) {
      itemKind = m[2];
      name = m[3];
      hasVisibility = Boolean(m[1]);
    } else if ((m = lineSan.match(/^\s*(pub(?:\s*\([^)]*\))?\s+)?const\s+([A-Za-z_][A-Za-z0-9_]*)\s*:/))) {
      itemKind = "const";
      name = m[2];
      hasVisibility = Boolean(m[1]);
    }
    if (!itemKind) continue;
    const inImpl = state.top === "impl";
    if (itemKind === "fn") {
      if (!hasVisibility && !inImpl) continue;
    } else if (!hasVisibility) {
      continue;
    }
    if (line.trim().startsWith("//")) continue;
    let buffer = line;
    let j = idx;
    while (!/[;{]\s*$/.test(buffer.trim()) && j + 1 < lines.length && j - idx < 20) {
      j += 1;
      buffer += ` ${lines[j]}`;
    }
    const doc = extractDocRust(lines, idx);
    const kind =
      itemKind === "fn" ? "rust-fn"
      : itemKind === "struct" ? "rust-struct"
      : itemKind === "enum" ? "rust-enum"
      : itemKind === "trait" ? "rust-trait"
      : "rust-const";
    decls.push({
      kind,
      name,
      path: "",
      line: idx + 1,
      signature: normalizeSignature(buffer),
      doc,
    });
  }
  return decls;
}

function tsKindFor(name, kindBase, relPath) {
  if (kindBase === "function" || kindBase === "const") {
    if (/^use[A-Z]/.test(name)) return "ts-hook";
    if (kindBase === "function" && /\.tsx$/.test(relPath) && /^[A-Z]/.test(name)) return "ts-component";
    if (kindBase === "const" && /\.(tsx|jsx)$/.test(relPath) && /^[A-Z]/.test(name)) return "ts-component";
    return kindBase === "const" ? "ts-const" : "ts-function";
  }
  if (kindBase === "class") return "ts-class";
  return "ts-type";
}

function resolveTsModule(baseDirRel, specifier) {
  const base = path.join(ROOT, baseDirRel, specifier);
  const candidates = [];
  if (/\.(ts|tsx|js|jsx)$/.test(specifier)) candidates.push(base);
  else {
    candidates.push(`${base}.ts`, `${base}.tsx`, `${base}.js`, `${base}.jsx`, path.join(base, "index.ts"), path.join(base, "index.tsx"));
  }
  for (const cand of candidates) {
    if (fs.existsSync(cand) && fs.statSync(cand).isFile()) return cand;
  }
  return null;
}

function scanComponentsIndex(entriesByKey) {
  const indexAbs = path.join(ROOT, TS_COMPONENTS_INDEX);
  if (!fs.existsSync(indexAbs)) return;
  const text = fs.readFileSync(indexAbs, "utf8");
  const blocks = text.matchAll(/export\s+(type\s+)?\{([\s\S]*?)\}\s*from\s*["']([^"']+)["']/g);
  for (const block of blocks) {
    if (block[1]) continue;
    const specifier = block[3];
    const targetAbs = resolveTsModule(TS_COMPONENTS_ROOT, specifier);
    if (!targetAbs) continue;
    const rel = toRel(targetAbs);
    const targetText = fs.readFileSync(targetAbs, "utf8");
    const decls = extractTsDecls(targetText, { exportedOnly: false });
    const items = block[2].split(",").map((s) => s.trim()).filter(Boolean);
    for (const item of items) {
      const cleaned = item.replace(/\s+/g, " ");
      if (cleaned.startsWith("type ")) continue;
      const parts = cleaned.split(/\s+as\s+/);
      const localName = parts[0].trim();
      const exportedName = (parts[1] ?? parts[0]).trim();
      if (!/^[A-Za-z_$][\w$]*$/.test(localName) || !/^[A-Za-z_$][\w$]*$/.test(exportedName)) continue;
      const decl = decls.get(localName);
      if (!decl) continue;
      const kind = tsKindFor(exportedName, decl.kindBase, rel);
      const entry = {
        kind,
        name: exportedName,
        path: rel,
        line: decl.line,
        signature: decl.signature,
        doc: decl.doc,
      };
      entriesByKey.set(`${entry.path}:${entry.line}:${entry.name}`, entry);
    }
  }
}

function scanTsDomain(entriesByKey) {
  const files = walkFiles(TS_DOMAIN_ROOT, (rel) => /\.(ts|tsx)$/.test(rel) && !isTestLikePath(rel) && !rel.includes("/generated/"));
  for (const rel of files) {
    const text = fs.readFileSync(path.join(ROOT, rel), "utf8");
    const decls = extractTsDecls(text, { exportedOnly: true });
    for (const decl of decls.values()) {
      const kind = tsKindFor(decl.name, decl.kindBase, rel);
      const entry = {
        kind,
        name: decl.name,
        path: rel,
        line: decl.line,
        signature: decl.signature,
        doc: decl.doc,
      };
      entriesByKey.set(`${entry.path}:${entry.line}:${entry.name}`, entry);
    }
  }
}

function scanTsComponentHooks(entriesByKey) {
  const files = walkFiles(
    TS_COMPONENTS_ROOT,
    (rel) => /\.(ts|tsx)$/.test(rel) && !isTestLikePath(rel) && /(^|\/)hooks(\/|\.)/.test(rel.slice(TS_COMPONENTS_ROOT.length + 1)),
  );
  for (const rel of files) {
    const text = fs.readFileSync(path.join(ROOT, rel), "utf8");
    const decls = extractTsDecls(text, { exportedOnly: true });
    for (const decl of decls.values()) {
      const kind = tsKindFor(decl.name, decl.kindBase, rel);
      const entry = {
        kind,
        name: decl.name,
        path: rel,
        line: decl.line,
        signature: decl.signature,
        doc: decl.doc,
      };
      entriesByKey.set(`${entry.path}:${entry.line}:${entry.name}`, entry);
    }
  }
}

function scanRust(entriesByKey) {
  for (const rootRel of RUST_ROOTS) {
    const files = walkFiles(rootRel, (rel) => rel.endsWith(".rs") && !isTestLikePath(rel));
    for (const rel of files) {
      const text = fs.readFileSync(path.join(ROOT, rel), "utf8");
      const decls = extractRustDecls(text);
      for (const decl of decls) {
        const entry = {
          kind: decl.kind,
          name: decl.name,
          path: rel,
          line: decl.line,
          signature: decl.signature,
          doc: decl.doc,
        };
        entriesByKey.set(`${entry.path}:${entry.line}:${entry.name}`, entry);
      }
    }
  }
}

export function generateCatalog() {
  const entriesByKey = new Map();
  scanComponentsIndex(entriesByKey);
  scanTsDomain(entriesByKey);
  scanTsComponentHooks(entriesByKey);
  scanRust(entriesByKey);
  const entries = [...entriesByKey.values()].sort((a, b) => {
    if (a.path !== b.path) return a.path < b.path ? -1 : 1;
    if (a.line !== b.line) return a.line - b.line;
    if (a.name !== b.name) return a.name < b.name ? -1 : 1;
    return 0;
  });
  return { entries };
}

function catalogText(catalog) {
  return `${JSON.stringify(catalog, null, 2)}\n`;
}

function countByKind(entries) {
  const counts = new Map();
  for (const entry of entries) counts.set(entry.kind, (counts.get(entry.kind) ?? 0) + 1);
  return [...counts.entries()].sort((a, b) => a[0].localeCompare(b[0]));
}

function main() {
  const args = process.argv.slice(2);
  const check = args.includes("--check");
  const unknown = args.filter((a) => a !== "--check");
  if (unknown.length > 0) {
    console.error(`reuse-catalog: unknown argument ${unknown[0]}\n  usage: node tools/guards/reuse-catalog.mjs [--check]`);
    process.exit(2);
  }
  const catalog = generateCatalog();
  const text = catalogText(catalog);
  if (check) {
    const existing = fs.existsSync(CATALOG_ABS) ? fs.readFileSync(CATALOG_ABS, "utf8") : null;
    if (existing !== text) {
      console.error("reuse catalog stale: run node tools/guards/reuse-catalog.mjs");
      process.exit(1);
    }
    console.log(`reuse catalog: up to date (${catalog.entries.length} entries)`);
    return;
  }
  fs.mkdirSync(path.dirname(CATALOG_ABS), { recursive: true });
  fs.writeFileSync(CATALOG_ABS, text, "utf8");
  console.log(`reuse catalog: ${catalog.entries.length} entries written to ${CATALOG_REL}`);
  for (const [kind, count] of countByKind(catalog.entries)) {
    console.log(`  ${kind}: ${count}`);
  }
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : "";
if (invokedPath && path.resolve(fileURLToPath(import.meta.url)) === invokedPath) {
  main();
}
