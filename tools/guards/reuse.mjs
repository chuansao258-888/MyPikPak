#!/usr/bin/env node
// G10/G11 reuse lookup and semantic duplicate check over tools/guards/reuse-catalog.json.
import fs from "node:fs";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import {
  STOP_WORDS,
  extractBody,
  extractDocRust,
  extractDocTs,
  isTestLikePath,
  pathTokens,
  rustTestSpans,
  splitWords,
  tokenizeText,
} from "./reuse-catalog.mjs";

const ROOT = process.cwd();
const CATALOG_REL = "tools/guards/reuse-catalog.json";
const CATALOG_ABS = path.join(ROOT, CATALOG_REL);
const TOP_N = 10;

export const REUSE_DUP_THRESHOLD = 8;

export function validateThreshold(value, label = "REUSE_DUP_THRESHOLD") {
  const threshold = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(threshold) || threshold <= 0) {
    throw new Error(`${label} must be a finite positive number, got ${JSON.stringify(value)}`);
  }
  return threshold;
}

export function resolveThreshold({ gated = true, env = process.env } = {}) {
  const base = validateThreshold(REUSE_DUP_THRESHOLD);
  const raw = env.REUSE_DUP_THRESHOLD;
  if (raw === undefined) return base;
  const override = validateThreshold(raw, "REUSE_DUP_THRESHOLD");
  // Threshold env overrides are calibration-only; gated checks always use the constant.
  if (gated) return base;
  return override;
}

const USAGE = [
  "usage:",
  '  node tools/guards/reuse.mjs search "<words>"',
  "  node tools/guards/reuse.mjs dup-check [--staged | --base <ref>]",
].join("\n");

function loadCatalog() {
  if (!fs.existsSync(CATALOG_ABS)) {
    console.error("reuse catalog missing: run node tools/guards/reuse-catalog.mjs");
    process.exit(1);
  }
  let parsed;
  try {
    parsed = JSON.parse(fs.readFileSync(CATALOG_ABS, "utf8"));
  } catch {
    console.error("reuse catalog unreadable: run node tools/guards/reuse-catalog.mjs");
    process.exit(1);
  }
  const entries = Array.isArray(parsed) ? parsed : parsed.entries;
  if (!Array.isArray(entries)) {
    console.error("reuse catalog malformed: run node tools/guards/reuse-catalog.mjs");
    process.exit(1);
  }
  return entries;
}

export class BM25 {
  constructor(docs) {
    this.N = docs.length;
    this.df = new Map();
    this.docs = docs.map((tokens) => {
      const tf = new Map();
      for (const token of tokens) tf.set(token, (tf.get(token) ?? 0) + 1);
      return { tf, len: tokens.length };
    });
    let total = 0;
    for (const doc of this.docs) {
      total += doc.len;
      for (const term of doc.tf.keys()) this.df.set(term, (this.df.get(term) ?? 0) + 1);
    }
    this.avgdl = this.N > 0 && total > 0 ? total / this.N : 1;
    this.maxIdf = Math.log(1 + (Math.max(this.N, 1) - 1 + 0.5) / 1.5);
    if (this.maxIdf <= 0) this.maxIdf = 1;
  }
  scoreDoc(uniqueTerms, index) {
    const doc = this.docs[index];
    if (!doc || doc.len === 0) return 0;
    let score = 0;
    for (const term of uniqueTerms) {
      if (STOP_WORDS.has(term) || term.length < 2) continue;
      const tf = doc.tf.get(term);
      if (!tf) continue;
      const df = this.df.get(term) ?? 0;
      const idf = Math.log(1 + (this.N - df + 0.5) / (df + 0.5)) / this.maxIdf;
      const norm = 1 - 0.75 + 0.75 * (doc.len / this.avgdl);
      score += idf * ((tf * (1.5 + 1)) / (tf + 1.5 * norm));
    }
    return score;
  }
}

function hasInformativeName(entry) {
  return splitWords(entry.name).some((t) => t.length >= 2 && !STOP_WORDS.has(t));
}

function uniqueTokens(tokens) {
  return [...new Set(tokens)];
}

function searchTokens(entry) {
  return [...splitWords(entry.name).filter((t) => t.length >= 2), ...tokenizeText(entry.doc), ...pathTokens(entry.path)];
}

function fileCache() {
  const cache = new Map();
  return {
    read(relPath) {
      if (!cache.has(relPath)) {
        const abs = path.join(ROOT, relPath);
        cache.set(relPath, fs.existsSync(abs) ? fs.readFileSync(abs, "utf8") : null);
      }
      return cache.get(relPath);
    },
  };
}

function dupTokens(entry, cache) {
  const tokens = [
    ...splitWords(entry.name).filter((t) => t.length >= 2),
    ...tokenizeText(entry.doc),
    ...pathTokens(entry.path),
    ...tokenizeText(entry.signature),
  ];
  const content = cache.read(entry.path);
  if (content) {
    const lang = entry.path.endsWith(".rs") ? "rs" : "ts";
    const body = extractBody(content, Math.max(0, entry.line - 1), lang);
    tokens.push(...tokenizeText(body));
  }
  return tokens;
}

function truncate(text, max) {
  const s = String(text ?? "");
  return s.length > max ? s.slice(0, max - 1) + "…" : s;
}

function languageFamily(entry) {
  const kind = typeof entry.kind === "string" ? entry.kind : "";
  if (kind.startsWith("rust-")) return "rust";
  if (kind.startsWith("ts-")) return "ts";
  const rel = typeof entry.path === "string" ? entry.path : "";
  if (rel.endsWith(".rs")) return "rust";
  if (/\.(?:ts|tsx|js|jsx)$/.test(rel)) return "ts";
  return "unknown";
}

function cmdSearch(args) {
  const query = args.join(" ").trim();
  if (!query) {
    console.error(`reuse search: missing query\n${USAGE}`);
    process.exit(2);
  }
  const entries = loadCatalog();
  const queryTokens = uniqueTokens(tokenizeText(query, { keepStopWords: true }));
  if (queryTokens.length === 0) {
    console.log(`reuse search: no usable words in "${query}" (try node tools/guards/reuse.mjs search "<words>")`);
    return;
  }
  const index = new BM25(entries.map(searchTokens));
  const scored = entries
    .map((entry, i) => ({ entry, score: index.scoreDoc(queryTokens, i) }))
    .filter((item) => item.score > 0)
    .sort((a, b) => {
      if (b.score !== a.score) return b.score - a.score;
      if (a.entry.path !== b.entry.path) return a.entry.path < b.entry.path ? -1 : 1;
      if (a.entry.line !== b.entry.line) return a.entry.line - b.entry.line;
      return a.entry.name < b.entry.name ? -1 : 1;
    })
    .slice(0, TOP_N);
  if (scored.length === 0) {
    console.log(`no matches for "${query}" in ${entries.length} catalog entries (catalog: ${CATALOG_REL})`);
    return;
  }
  for (const { entry, score } of scored) {
    console.log(
      `${score.toFixed(2)}\t${entry.name}\t${entry.kind}\t${entry.path}:${entry.line}\t${truncate(entry.signature, 140)}`,
    );
  }
}

function git(args) {
  return spawnSync("git", args, { cwd: ROOT, encoding: "utf8", maxBuffer: 256 * 1024 * 1024 });
}

function isRelevantPath(rel) {
  if (!rel) return false;
  if (isTestLikePath(rel)) return false;
  if (rel.startsWith("ui/src/ipc/generated/")) return false;
  if (rel.startsWith("ui/preview/")) return false;
  if (/^ui\/src\/.+\.(ts|tsx)$/.test(rel)) return true;
  if (/^crates\/.+\/src\/.+\.rs$/.test(rel)) return true;
  return false;
}

function parseUnifiedDiff(diffText) {
  const added = new Map();
  let rel = null;
  let newLine = 0;
  for (const rawLine of diffText.split(/\r?\n/)) {
    if (rawLine.startsWith("+++ ")) {
      let target = rawLine.slice(4).trim();
      if (target.startsWith('"') && target.endsWith('"')) target = target.slice(1, -1);
      if (target === "/dev/null") {
        rel = null;
      } else {
        rel = target.replace(/^b\//, "");
      }
      continue;
    }
    if (rawLine.startsWith("--- ")) continue;
    const hunk = rawLine.match(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
    if (hunk) {
      newLine = Number(hunk[1]);
      continue;
    }
    if (rel === null) continue;
    if (rawLine.startsWith("+")) {
      if (!added.has(rel)) added.set(rel, []);
      added.get(rel).push({ line: newLine, text: rawLine.slice(1) });
      newLine += 1;
    } else if (rawLine.startsWith("-") || rawLine.startsWith("\\")) {
      // deleted lines and no-newline markers do not advance the new side
    } else if (rawLine === "" && !added.has(rel)) {
      continue;
    }
  }
  return added;
}

function addUntracked(added) {
  const res = git(["ls-files", "--others", "--exclude-standard"]);
  if (res.error || res.status !== 0) {
    const detail = (res.stderr || res.error?.message || "git ls-files failed").trim().split(/\r?\n/)[0];
    console.error(`dup-check: cannot list untracked files: ${detail}`);
    process.exit(2);
  }
  const files = res.stdout.split(/\r?\n/).map((s) => s.trim()).filter(Boolean).sort();
  for (const rel of files) {
    if (!isRelevantPath(rel)) continue;
    let content;
    try {
      content = fs.readFileSync(path.join(ROOT, rel), "utf8");
    } catch (error) {
      console.error(`dup-check: cannot read untracked file ${rel}: ${error.message}`);
      process.exit(2);
    }
    const lines = content.split(/\r?\n/);
    const list = lines.map((text, i) => ({ line: i + 1, text }));
    const existing = added.get(rel) ?? [];
    added.set(rel, existing.concat(list));
  }
}

function skipQuotedTs(content, start) {
  const quote = content[start];
  let i = start + 1;
  while (i < content.length) {
    if (content[i] === "\\") {
      i += 2;
      continue;
    }
    if (content[i] === quote) return i + 1;
    i += 1;
  }
  return content.length;
}

function skipTsArrowNoise(content, start) {
  let i = start;
  for (;;) {
    while (i < content.length && /\s/.test(content[i])) i += 1;
    if (
      content.startsWith("async", i) &&
      !/[A-Za-z0-9_$]/.test(content[i + 5] ?? "")
    ) {
      i += 5;
      continue;
    }
    return i;
  }
}

function isTopLevelTsArrow(content, eqOffset) {
  let i = skipTsArrowNoise(content, eqOffset);
  if (content[i] !== "(") return false;
  let depth = 0;
  let close = -1;
  while (i < content.length) {
    const ch = content[i];
    if (ch === '"' || ch === "'" || ch === "`") {
      i = skipQuotedTs(content, i);
      continue;
    }
    if (ch === "(") depth += 1;
    else if (ch === ")") {
      depth -= 1;
      if (depth === 0) {
        close = i;
        break;
      }
    }
    i += 1;
  }
  if (close === -1) return false;
  const rest = content.slice(close + 1);
  return /^\s*(?::[^;{}]*)?=>/.test(rest);
}

function topLevelTsSymbolName(content, lineStarts, idx, text) {
  // Only top-level declarations (column 0) are symbols; local `const x = (<JSX/>)`
  // or `const x = <JSX/>` inside a function body is a value, not a function.
  if (!text || /^\s/.test(text)) return null;
  let m = text.match(
    /^(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\b/,
  );
  if (m) return m[1];
  m = text.match(/^(?:export\s+)?const\s+([A-Za-z_$][\w$]*)\b/);
  if (!m) return null;
  const name = m[1];
  const eqIdx = text.indexOf("=", m[0].length);
  if (eqIdx === -1) return null;
  const rhsOffset = (lineStarts[idx] ?? 0) + eqIdx + 1;
  const rhs = content.slice(rhsOffset);
  if (/^\s*(?:async\s+)?function\b/.test(rhs)) return name;
  if (/^\s*(?:React\.)?(?:memo|forwardRef)\s*(?:<[^>]*>)?\s*\(/.test(rhs)) return name;
  if (isTopLevelTsArrow(content, rhsOffset)) return name;
  return null;
}

function detectNewSymbols(relPath, content, addedLines) {
  if (!isRelevantPath(relPath)) return [];
  const lang = relPath.endsWith(".rs") ? "rs" : "ts";
  const lines = content.split(/\r?\n/);
  const lineStarts = [0];
  for (let k = 0; k < content.length; k += 1) {
    if (content[k] === "\n") lineStarts.push(k + 1);
  }
  const testSpans = lang === "rs" ? rustTestSpans(content) : [];
  const symbols = [];
  const seen = new Set();
  const sortedLines = [...addedLines].sort((a, b) => a.line - b.line);
  for (const item of sortedLines) {
    const idx = item.line - 1;
    if (idx < 0 || idx >= lines.length) continue;
    const lineOffset = lineStarts[idx] ?? 0;
    if (testSpans.some(([spanStart, spanEnd]) => lineOffset >= spanStart && lineOffset < spanEnd)) continue;
    const text = item.text ?? lines[idx];
    if (idx !== item.line - 1) continue;
    let name = null;
    if (lang === "rs") {
      const m = text.match(
        /^\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern\s+"[^"]*")\s+)*fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/,
      );
      if (m) name = m[1];
    } else {
      name = topLevelTsSymbolName(content, lineStarts, idx, text);
    }
    if (!name) continue;
    const key = `${item.line}:${name}`;
    if (seen.has(key)) continue;
    seen.add(key);
    let reason = null;
    for (let j = idx - 1; j >= Math.max(0, idx - 20); j -= 1) {
      const t = lines[j].trim();
      const ignoreMatch = t.match(/^\/\/\s*reuse-ignore:\s*(.*)$/);
      if (ignoreMatch) {
        reason = ignoreMatch[1].trim() || "(no reason)";
        break;
      }
      if (t === "") break;
      if (t.startsWith("//") || t.startsWith("/*") || t.startsWith("*") || t.endsWith("*/") || t.startsWith("#[")) continue;
      break;
    }
    const ignored = reason !== null;
    const doc = lang === "rs" ? extractDocRust(lines, idx) : extractDocTs(lines, idx);
    const body = extractBody(content, idx, lang);
    const tokens = [
      ...splitWords(name).filter((t) => t.length >= 2 && !STOP_WORDS.has(t)),
      ...tokenizeText(doc),
      ...tokenizeText(body),
    ];
    symbols.push({
      name,
      path: relPath,
      line: item.line,
      doc,
      ignored,
      reason,
      tokens: uniqueTokens(tokens),
    });
  }
  return symbols;
}

function cmdDupCheck(args) {
  let staged = false;
  let base = null;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "--staged") staged = true;
    else if (arg === "--base") {
      base = args[i + 1];
      i += 1;
      if (!base || base.startsWith("--")) {
        console.error(`dup-check: --base requires a git ref\n${USAGE}`);
        process.exit(2);
      }
    } else if (arg.startsWith("--base=")) {
      base = arg.slice("--base=".length);
      if (!base) {
        console.error(`dup-check: --base requires a git ref\n${USAGE}`);
        process.exit(2);
      }
    } else {
      console.error(`dup-check: unknown argument ${arg}\n${USAGE}`);
      process.exit(2);
    }
  }
  if (staged && base) {
    console.error(`dup-check: use either --staged or --base <ref>\n${USAGE}`);
    process.exit(2);
  }
  if (base) {
    if (base.startsWith("-") || /\s/.test(base)) {
      console.error(`dup-check: invalid --base ref ${JSON.stringify(base)}\n${USAGE}`);
      process.exit(2);
    }
    const verify = git(["rev-parse", "--verify", "--quiet", `${base}^{commit}`]);
    if (verify.error || verify.status !== 0 || !verify.stdout.trim()) {
      console.error(`dup-check: invalid --base ref ${JSON.stringify(base)}\n${USAGE}`);
      process.exit(2);
    }
    base = verify.stdout.trim();
  }
  let threshold;
  try {
    threshold = resolveThreshold({ gated: true });
  } catch (error) {
    console.error(`dup-check: ${error.message}`);
    process.exit(2);
  }
  const entries = loadCatalog();
  const added = new Map();
  let diffArgs;
  if (staged) diffArgs = ["diff", "--cached", "--unified=0", "--no-color"];
  else if (base) diffArgs = ["diff", "--find-renames", "--unified=0", "--no-color", base];
  else diffArgs = ["diff", "HEAD", "--unified=0", "--no-color"];
  const diffRes = git(diffArgs);
  if (diffRes.error || diffRes.status !== 0) {
    const detail = (diffRes.stderr || diffRes.error?.message || "git diff failed").trim().split(/\r?\n/)[0];
    console.error(`dup-check: ${detail}\n  fix: run node tools/guards/reuse.mjs dup-check [--staged | --base <ref>] from inside the git worktree`);
    process.exit(2);
  }
  for (const [rel, list] of parseUnifiedDiff(diffRes.stdout)) {
    if (!added.has(rel)) added.set(rel, []);
    added.get(rel).push(...list);
  }
  if (!staged) addUntracked(added);

  const cache = fileCache();
  let symbols = [];
  for (const rel of [...added.keys()].sort()) {
    if (!isRelevantPath(rel)) continue;
    let content;
    if (staged) {
      const show = git(["show", `:${rel}`]);
      if (show.error || show.status !== 0) {
        const detail = (show.stderr || show.error?.message || "git show failed").trim().split(/\r?\n/)[0];
        console.error(`dup-check: cannot read staged file ${rel}: ${detail}`);
        process.exit(2);
      }
      content = show.stdout;
    } else {
      content = cache.read(rel);
      if (content === null) {
        console.error(`dup-check: cannot read changed file ${rel}`);
        process.exit(2);
      }
    }
    symbols.push(...detectNewSymbols(rel, content, added.get(rel)));
  }
  symbols.sort((a, b) => {
    if (a.path !== b.path) return a.path < b.path ? -1 : 1;
    return a.line - b.line;
  });

  // G11-MOD: a symbol the same file already defined is an edit, not a new
  // symbol. With --base compare against the trusted base (so committed and
  // multi-commit changes stay in the range); otherwise compare against HEAD.
  // Renamed files keep their base path for this lookup.
  const renameMap = base ? baseRenameMap(base) : new Map();
  if (base) {
    symbols = symbols.filter(
      (symbol) => !baseDefines(base, renameMap.get(symbol.path) ?? symbol.path, symbol.name),
    );
  } else {
    symbols = symbols.filter((symbol) => !headDefines(symbol.path, symbol.name));
  }
  const dupIndex = new BM25(entries.map((entry) => dupTokens(entry, cache)));
  const failures = [];
  const ignored = [];
  const debug = Boolean(process.env.REUSE_DEBUG_SCORES);
  for (const symbol of symbols) {
    const symbolFamily = languageFamily({ path: symbol.path });
    let top = null;
    for (let i = 0; i < entries.length; i += 1) {
      const entry = entries[i];
      if (entry.path === symbol.path) continue;
      if (languageFamily(entry) !== symbolFamily) continue;
      if (!hasInformativeName(entry)) continue;
      const score = dupIndex.scoreDoc(symbol.tokens, i);
      if (score <= 0) continue;
      if (!top || score > top.score) top = { entry, score };
    }
    if (debug) {
      const topText = top ? `${top.entry.name}@${top.entry.path}:${top.entry.line} score ${top.score.toFixed(2)}` : "none";
      console.error(`DEBUG new ${symbol.name} (${symbol.path}:${symbol.line}) top ${topText}`);
    }
    if (symbol.ignored) {
      ignored.push(symbol);
      console.log(`REUSE IGNORED new ${symbol.name} (${symbol.path}:${symbol.line}): ${symbol.reason}`);
      continue;
    }
    if (top && top.score >= threshold) {
      failures.push({ symbol, top });
      console.log(
        `REUSE FAIL new ${symbol.name} (${symbol.path}:${symbol.line}) overlaps ${top.entry.name} (${top.entry.path}:${top.entry.line}) score ${top.score.toFixed(2)} — reuse it, or put // reuse-ignore: <reason> on the line above`,
      );
    }
  }
  console.log(
    `dup-check: ${symbols.length} new symbol(s), ${failures.length} overlap(s), ${ignored.length} ignored (threshold ${threshold}, catalog ${entries.length} entries)`,
  );
  if (failures.length > 0) process.exit(1);
}

function main() {
  const [cmd, ...rest] = process.argv.slice(2);
  if (!cmd) {
    console.error(`reuse: missing command\n${USAGE}`);
    process.exit(2);
  }
  if (cmd === "search") {
    cmdSearch(rest);
    return;
  }
  if (cmd === "dup-check") {
    cmdDupCheck(rest);
    return;
  }
  console.error(`reuse: unknown command ${cmd}\n${USAGE}`);
  process.exit(2);
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : "";
if (invokedPath && path.resolve(fileURLToPath(import.meta.url)) === invokedPath) {
  main();
}

function baseRenameMap(base) {
  const res = git(["diff", "--name-status", "-z", "-M", base]);
  if (res.error || res.status !== 0) {
    const detail = (res.stderr || res.error?.message || "git diff failed").trim().split(/\r?\n/)[0];
    console.error(`dup-check: cannot detect renames against base ${base}: ${detail}`);
    process.exit(2);
  }
  const map = new Map();
  const parts = res.stdout.split("\0");
  let i = 0;
  while (i < parts.length) {
    const rawStatus = parts[i];
    if (!rawStatus) {
      i += 1;
      continue;
    }
    const status = rawStatus[0];
    if (status === "R" || status === "C") {
      const oldPath = parts[i + 1];
      const newPath = parts[i + 2];
      i += 3;
      if (status === "R" && oldPath && newPath) map.set(newPath, oldPath);
    } else {
      i += 2;
    }
  }
  return map;
}

function definesInSource(source, name) {
  if (!source) return false;
  const escaped = name.replace(/[$]/g, '\\$');
  const definition = new RegExp(
    `(^|\\n)\\s*(?:export\\s+)?(?:default\\s+)?(?:pub(?:\\s*\\([^)]*\\))?\\s+)?(?:(?:const|async|unsafe)\\s+)*(?:function|fn|const|let|struct|enum|trait|type|interface|class)\\s+${escaped}\\b`,
  );
  return definition.test(source);
}

function headDefines(relPath, name) {
  // function property, not a module-level const: main() runs before the end of the module
  const headSourceCache = (headDefines.cache ??= new Map());
  if (!headSourceCache.has(relPath)) {
    const res = spawnSync('git', ['show', `HEAD:${relPath}`], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
    headSourceCache.set(relPath, res.status === 0 ? res.stdout : null);
  }
  return definesInSource(headSourceCache.get(relPath), name);
}

function baseDefines(base, relPath, name) {
  const cache = (baseDefines.cache ??= new Map());
  const key = `${base}\0${relPath}`;
  if (!cache.has(key)) {
    const res = spawnSync('git', ['show', `${base}:${relPath}`], {
      cwd: ROOT,
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
    });
    cache.set(key, res.status === 0 ? res.stdout : null);
  }
  return definesInSource(cache.get(key), name);
}
