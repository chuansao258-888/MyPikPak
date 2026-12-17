// Incremental post-tool gate for changed files under ui/src/features and crates/*/src.
// Reads only; returns short actionable messages and never edits or logs file content.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { TextDecoder } from 'node:util';
import {
  STOP_WORDS,
  isTestLikePath,
  rustTestSpans,
  splitWords,
} from '../reuse-catalog.mjs';

const MAX_FILES = 64;
const MAX_FILE_BYTES = 1024 * 1024;
const MAX_TOTAL_BYTES = 6 * 1024 * 1024;
const MAX_CATALOG_BYTES = 8 * 1024 * 1024;
const TIME_BUDGET_MS = 900;
const GIT_TIMEOUT_MS = 1200;

const SHARED_CONTROL_TAGS = new Set([
  'Button',
  'IconButton',
  'SegmentedControl',
  'Select',
  'MenuTrigger',
  'SortMenu',
  'FilterChips',
  'HeaderActionButton',
]);

const SHARED_CONTROL_CLASS_PREFIXES = [
  'mp-btn',
  'mp-icon-button',
  'mp-segmented',
  'mp-select-trigger',
  'mp-sort-trigger',
  'mp-menu-trigger',
  'mp-filter-chips',
  'mp-filter-chip',
  'mp-toolbar-action',
  'mp-toolbar-more',
];

const CSS_SHARED_SELECTOR_PATTERNS = SHARED_CONTROL_CLASS_PREFIXES.map(
  (prefix) => new RegExp(`\\.${prefix}(?![\\w])`),
);

const INLINE_GUARDED_PROPERTY =
  /^(height|min-height|max-height|font|font-size|font-weight|font-family|line-height|letter-spacing|box-shadow)$|^(padding|border|background)/;
const CSS_GUARDED_PROPERTY =
  /^(height|min-height|max-height|font-size|font-weight|box-shadow)$|^(padding|border|background)/;

const RAW_CONTROL_HINTS = {
  button: 'Button (or IconButton for icon-only actions) from ui/src/components/index.ts',
  input: 'Input (Checkbox/Radio/Toggle/Slider) from ui/src/components/index.ts',
  select: 'Select from ui/src/components/index.ts',
  textarea: 'Textarea from ui/src/components/index.ts',
  img: 'Thumb or CoverImage from ui/src/components/index.ts',
  dialog: 'Dialog or ConfirmDialog from ui/src/components/index.ts',
};

const RUST_RULES = [
  {
    id: 'BE-R4',
    patterns: [
      /tokio::spawn\(/,
      /async_runtime::spawn\(/,
      /std::thread::spawn\(/,
      /thread::Builder::new\b/,
      /tokio::time::interval\(/,
      /(?:std::)?process::Command::new\(/,
    ],
    hint: 'use the shared task launcher (crates/core/src/tasks.rs or crates/desktop/src/platform/tasks.rs)',
  },
  {
    id: 'BE-R8',
    patterns: [
      /\.unwrap\(\)/,
      /\.expect\(/,
      /\bpanic!\(/,
      /\bunreachable!\(/,
      /\btodo!\(/,
      /\bunimplemented!\(/,
    ],
    hint: 'return Result<_, DomainError> from crates/domain/src/error.rs instead of panicking',
  },
  {
    id: 'BE-R6',
    patterns: [/\b(?:println|eprintln|print|eprint|dbg)!\(/],
    hint: 'use diag_log(DiagLogLevel::Info, "target", "message") in crates/desktop/src/wiring/mod.rs',
  },
  {
    id: 'BE-R9',
    patterns: [
      /reqwest::Client::new\(/,
      /Client::builder\(\)/,
      /ClientBuilder::new\(/,
      /reqwest::get\(/,
    ],
    hint: 'use the shared HTTP client factory in crates/provider-pikpak/src/transport/planes/client.rs or crates/scrape/src/http.rs',
  },
  {
    id: 'BE-R1',
    patterns: [
      /\bstatus\(\)?\s*(?:==|!=|>=|<=|>|<)\s*\d{3}\b/,
      /\bStatusCode::[A-Z_]+/,
      /\(400\.\.500\)|400\.\.=499/,
    ],
    hint: 'route HTTP status/body through the one classifier in crates/domain/src/http.rs',
  },
];

const UTF8 = new TextDecoder('utf-8', { fatal: true });

function relativeInsideRoot(rootAbs, targetAbs) {
  let rel = path.relative(rootAbs, targetAbs);
  if (
    rel &&
    !path.isAbsolute(rel) &&
    rel !== '..' &&
    !rel.startsWith(`..${path.sep}`) &&
    !rel.startsWith('../') &&
    !rel.startsWith('..\\')
  ) {
    return rel.split(path.sep).join('/').split('\\').join('/');
  }
  if (process.platform === 'win32') {
    const root = rootAbs.replace(/[\\/]+$/, '');
    if (
      targetAbs.length > root.length &&
      targetAbs.slice(0, root.length).toLowerCase() === root.toLowerCase() &&
      (targetAbs[root.length] === '\\' || targetAbs[root.length] === '/')
    ) {
      return targetAbs.slice(root.length + 1).split(/[\\/]+/).join('/');
    }
  }
  return null;
}

function isRelevantPath(rel) {
  if (!rel || isTestLikePath(rel)) return false;
  if (/(^|\/)__tests__\//.test(rel)) return false;
  if (/^ui\/src\/features\/.+\.(?:ts|tsx|js|jsx|css)$/.test(rel)) return true;
  if (/^crates\/[^/]+\/src\/.+\.rs$/.test(rel)) return true;
  return false;
}

function hasSymlinkComponent(rootAbs, rel) {
  let cur = rootAbs;
  for (const part of rel.split('/')) {
    if (!part || part === '.') continue;
    cur = path.join(cur, part);
    let st;
    try {
      st = fs.lstatSync(cur);
    } catch {
      return true;
    }
    if (st.isSymbolicLink()) return true;
  }
  return false;
}

function isBinaryBuffer(buf) {
  for (let i = 0; i < buf.length; i += 1) {
    if (buf[i] === 0) return true;
  }
  return false;
}

function readCandidate(rootAbs, rel, abs) {
  if (hasSymlinkComponent(rootAbs, rel)) return null;
  let st;
  try {
    st = fs.lstatSync(abs);
  } catch {
    return null;
  }
  if (!st.isFile() || st.isSymbolicLink()) return null;
  if (st.size > MAX_FILE_BYTES) return null;
  let buf;
  try {
    buf = fs.readFileSync(abs);
  } catch {
    return null;
  }
  if (buf.length > MAX_FILE_BYTES || isBinaryBuffer(buf)) return null;
  let content;
  try {
    content = UTF8.decode(buf);
  } catch {
    return null;
  }
  if (content.charCodeAt(0) === 0xfeff) content = content.slice(1);
  return { content, bytes: buf.length };
}

function lineStartsOf(text) {
  const starts = [0];
  for (let i = 0; i < text.length; i += 1) {
    if (text[i] === '\n') starts.push(i + 1);
  }
  return starts;
}

function lineAtOffset(starts, offset) {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = Math.ceil((lo + hi) / 2);
    if (starts[mid] <= offset) lo = mid;
    else hi = mid - 1;
  }
  return lo + 1;
}

function allLineSet(content) {
  const set = new Set();
  let line = 1;
  set.add(line);
  for (let i = 0; i < content.length; i += 1) {
    if (content[i] === '\n') {
      line += 1;
      set.add(line);
    }
  }
  return set;
}

function scrubbedEnv() {
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!/^GIT_/i.test(key)) env[key] = value;
  }
  return env;
}

function git(root, args, timeoutMs) {
  const timeout = Math.max(50, Math.min(GIT_TIMEOUT_MS, timeoutMs));
  try {
    return spawnSync('git', ['-C', root, ...args], {
      encoding: 'utf8',
      maxBuffer: 16 * 1024 * 1024,
      timeout,
      env: scrubbedEnv(),
      windowsHide: true,
    });
  } catch {
    return { error: true, status: null, stdout: '', stderr: '' };
  }
}

function unquoteGitPath(value) {
  if (!(value.startsWith('"') && value.endsWith('"'))) return value;
  const inner = value.slice(1, -1);
  return inner.replace(/\\([\\"tn])/g, (_, ch) => {
    if (ch === 't') return '\t';
    if (ch === 'n') return '\n';
    return ch;
  });
}

function parseAddedLinesFromDiff(output) {
  const added = new Map();
  let current = null;
  let newLine = 0;
  for (const raw of String(output ?? '').split(/\r?\n/)) {
    if (raw.startsWith('+++ ')) {
      let target = raw.slice(4).trim();
      if (target === '/dev/null') {
        current = null;
        continue;
      }
      target = unquoteGitPath(target);
      if (target.startsWith('b/')) {
        current = target.slice(2);
        if (!added.has(current)) added.set(current, new Set());
        continue;
      }
    }
    if (raw.startsWith('--- ')) continue;
    const hunk = /^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(raw);
    if (hunk) {
      newLine = Number(hunk[1]);
      continue;
    }
    if (!current) continue;
    if (raw.startsWith('+')) {
      added.get(current).add(newLine);
      newLine += 1;
    } else if (raw.startsWith(' ')) {
      newLine += 1;
    }
  }
  return added;
}

function computeChanged(rootAbs, candidates, deadline) {
  const result = new Map();
  const remaining = deadline - Date.now();
  if (remaining <= 0) return result;
  const rels = candidates.map((item) => item.rel);
  const ls = git(rootAbs, ['ls-files', '-z', '--', ...rels], remaining);
  if (ls.error || ls.status !== 0) {
    for (const item of candidates) {
      result.set(item.rel, {
        tracked: false,
        added: allLineSet(item.content),
      });
    }
    return result;
  }
  const inIndex = new Set(String(ls.stdout ?? '').split('\0').filter(Boolean));
  const trackedRels = rels.filter((rel) => inIndex.has(rel));
  let inHead = new Set();
  if (trackedRels.length > 0) {
    const rem = deadline - Date.now();
    if (rem > 0) {
      const tree = git(
        rootAbs,
        ['ls-tree', '-r', '-z', '--name-only', 'HEAD', '--', ...trackedRels],
        rem,
      );
      if (!tree.error && tree.status === 0) {
        inHead = new Set(String(tree.stdout ?? '').split('\0').filter(Boolean));
      }
    }
  }
  const existingRels = trackedRels.filter((rel) => inHead.has(rel));
  const addedByFile = new Map();
  if (existingRels.length > 0) {
    const rem = deadline - Date.now();
    if (rem > 0) {
      const diff = git(
        rootAbs,
        [
          '-c',
          'core.quotepath=false',
          'diff',
          '--no-renames',
          '--unified=0',
          '--no-color',
          '--no-ext-diff',
          '--',
          ...existingRels,
        ],
        rem,
      );
      if (!diff.error && diff.status === 0) {
        for (const [rel, lines] of parseAddedLinesFromDiff(diff.stdout)) {
          addedByFile.set(rel, lines);
        }
      }
    }
  }
  for (const item of candidates) {
    if (!inIndex.has(item.rel) || !inHead.has(item.rel)) {
      result.set(item.rel, { tracked: false, added: allLineSet(item.content) });
    } else {
      const tracked = inIndex.has(item.rel);
      result.set(item.rel, {
        tracked,
        added: addedByFile.get(item.rel) ?? new Set(),
      });
    }
  }
  return result;
}

function skipQuoted(text, start, quote) {
  let i = start + 1;
  while (i < text.length) {
    const ch = text[i];
    if (ch === '\\') {
      i += 2;
      continue;
    }
    if (ch === quote) return i + 1;
    i += 1;
  }
  return text.length;
}

function skipBalancedBraces(text, start) {
  let i = start;
  let depth = 0;
  while (i < text.length) {
    const ch = text[i];
    const next = text[i + 1];
    if (ch === '"' || ch === "'" || ch === '`') {
      i = skipQuoted(text, i, ch);
      continue;
    }
    if (ch === '/' && next === '/' && (i === 0 || /\s/.test(text[i - 1]))) {
      const nl = text.indexOf('\n', i + 2);
      i = nl === -1 ? text.length : nl;
      continue;
    }
    if (ch === '/' && next === '*') {
      const end = text.indexOf('*/', i + 2);
      i = end === -1 ? text.length : end + 2;
      continue;
    }
    if (ch === '{') depth += 1;
    else if (ch === '}') {
      depth -= 1;
      if (depth === 0) return i + 1;
    }
    i += 1;
  }
  return text.length;
}

function scanJsxOpeningTags(content) {
  const tags = [];
  const n = content.length;
  let i = 0;
  while (i < n) {
    const ch = content[i];
    const next = content[i + 1];
    if (ch === '/' && next === '/' && (i === 0 || /\s/.test(content[i - 1]))) {
      const nl = content.indexOf('\n', i + 2);
      i = nl === -1 ? n : nl;
      continue;
    }
    if (ch === '/' && next === '*') {
      const end = content.indexOf('*/', i + 2);
      i = end === -1 ? n : end + 2;
      continue;
    }
    if (ch === '<' && i + 1 < n && /[A-Za-z]/.test(content[i + 1])) {
      let j = i + 1;
      while (j < n && /[\w.$:-]/.test(content[j])) j += 1;
      if (j >= n || !/[\s/>]/.test(content[j])) {
        i += 1;
        continue;
      }
      const name = content.slice(i + 1, j);
      let k = j;
      let brace = 0;
      let end = -1;
      while (k < n) {
        const c = content[k];
        const n1 = content[k + 1];
        if (c === '"' || c === "'" || c === '`') {
          k = skipQuoted(content, k, c);
          continue;
        }
        if (c === '/' && n1 === '/' && (k === 0 || /\s/.test(content[k - 1]))) {
          const nl = content.indexOf('\n', k + 2);
          k = nl === -1 ? n : nl;
          continue;
        }
        if (c === '/' && n1 === '*') {
          const e = content.indexOf('*/', k + 2);
          k = e === -1 ? n : e + 2;
          continue;
        }
        if (c === '{') {
          brace += 1;
          k += 1;
          continue;
        }
        if (c === '}') {
          if (brace > 0) brace -= 1;
          k += 1;
          continue;
        }
        if (brace === 0 && c === '>') {
          end = k + 1;
          break;
        }
        k += 1;
      }
      if (end !== -1) {
        tags.push({ name, start: i, text: content.slice(i, end) });
        i = end;
        continue;
      }
    }
    i += 1;
  }
  return tags;
}

function parseTagAttributes(tagText) {
  const attrs = new Map();
  const len = tagText.length;
  let i = 1;
  while (i < len && /[\w.$:-]/.test(tagText[i])) i += 1;
  while (i < len) {
    while (i < len && /\s/.test(tagText[i])) i += 1;
    if (i >= len) break;
    if (tagText[i] === '/' || tagText[i] === '>') {
      i += 1;
      continue;
    }
    if (tagText[i] === '{') {
      i = skipBalancedBraces(tagText, i);
      continue;
    }
    const nameStart = i;
    while (i < len && /[A-Za-z0-9_$:.-]/.test(tagText[i])) i += 1;
    if (i === nameStart) {
      i += 1;
      continue;
    }
    const name = tagText.slice(nameStart, i);
    while (i < len && /\s/.test(tagText[i])) i += 1;
    if (tagText[i] !== '=') {
      attrs.set(name, { kind: 'bool', nameStart, valueStart: i, value: '' });
      continue;
    }
    i += 1;
    while (i < len && /\s/.test(tagText[i])) i += 1;
    if (tagText[i] === '"' || tagText[i] === "'") {
      const quote = tagText[i];
      const start = i + 1;
      i += 1;
      let value = '';
      while (i < len && tagText[i] !== quote) {
        if (tagText[i] === '\\' && i + 1 < len) {
          value += tagText[i + 1];
          i += 2;
          continue;
        }
        value += tagText[i];
        i += 1;
      }
      if (i < len) i += 1;
      attrs.set(name, { kind: 'string', nameStart, valueStart: start, value });
    } else if (tagText[i] === '{') {
      const exprStart = i + 1;
      const end = skipBalancedBraces(tagText, i);
      const inner = tagText.slice(exprStart, Math.max(exprStart, end - 1));
      attrs.set(name, { kind: 'expr', nameStart, valueStart: exprStart, value: inner });
      i = end;
    } else {
      const start = i;
      while (i < len && !/[\s>]/.test(tagText[i])) i += 1;
      attrs.set(name, { kind: 'token', nameStart, valueStart: start, value: tagText.slice(start, i) });
    }
  }
  return attrs;
}

function classNameTokens(attr) {
  if (!attr) return [];
  if (attr.kind === 'string') return attr.value.split(/\s+/).filter(Boolean);
  if (attr.kind === 'token') return attr.value.split(/\s+/).filter(Boolean);
  if (attr.kind === 'expr') {
    const tokens = [];
    const re = /`([^`]*)`|"([^"]*)"|'([^']*)'/g;
    let match;
    while ((match = re.exec(attr.value))) {
      const value = match[1] ?? match[2] ?? match[3] ?? '';
      for (const token of value.split(/\s+/)) {
        if (token) tokens.push(token);
      }
    }
    return tokens;
  }
  return [];
}

function isSharedClassToken(token) {
  return SHARED_CONTROL_CLASS_PREFIXES.some(
    (prefix) => token === prefix || token.startsWith(`${prefix}-`),
  );
}

function toKebabCase(name) {
  if (name.startsWith('--')) return name;
  return name.replace(/[A-Z]/g, (ch) => `-${ch.toLowerCase()}`).toLowerCase();
}

function isInlineGuarded(name) {
  const normalized = toKebabCase(name).replace(/^-(?:webkit|moz|ms|o)-/, '');
  return INLINE_GUARDED_PROPERTY.test(normalized);
}

function collectLocalObjects(content) {
  const locals = new Map();
  const re = /\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*(?::[^=;\n]+)?=\s*/g;
  let match;
  while ((match = re.exec(content))) {
    const start = re.lastIndex;
    if (content[start] !== '{') continue;
    const end = skipBalancedBraces(content, start);
    if (end <= start) continue;
    const list = locals.get(match[1]) ?? [];
    list.push({ offset: start, text: content.slice(start, end) });
    locals.set(match[1], list);
  }
  return locals;
}

function inspectStyleExpression(exprText, baseOffset, starts, locals, tagStart, seen, out) {
  const trimmed = exprText.trim();
  if (!trimmed || trimmed === 'undefined' || trimmed === 'null') return;
  const lead = exprText.indexOf(trimmed);
  const base = baseOffset + Math.max(0, lead);
  const idMatch = trimmed.match(
    /^([A-Za-z_$][\w$]*)(?:\s+(?:as|satisfies)\s+[\s\S]*)?$/,
  );
  if (idMatch) {
    const name = idMatch[1];
    if (name === 'undefined' || name === 'null') return;
    const entries = locals.get(name);
    if (entries) {
      const before = entries.filter((entry) => entry.offset <= tagStart);
      const chosen = before.length > 0 ? before[before.length - 1] : entries[entries.length - 1];
      if (chosen && !seen.has(name)) {
        const next = new Set(seen);
        next.add(name);
        inspectStyleExpression(chosen.text, chosen.offset, starts, locals, tagStart, next, out);
        return;
      }
    }
    out.push({ prop: 'style', line: lineAtOffset(starts, base) });
    return;
  }

  const keyRe =
    /(?:^|[,{}\s])(?:"([A-Za-z][\w-]*)"|'([A-Za-z][\w-]*)'|([A-Za-z_$][\w$]*))\s*:/g;
  let match;
  while ((match = keyRe.exec(trimmed))) {
    const key = match[1] ?? match[2] ?? match[3] ?? '';
    if (!isInlineGuarded(key)) continue;
    const keyOffset = match[0].indexOf(key);
    const line = lineAtOffset(starts, base + match.index + keyOffset);
    out.push({ prop: toKebabCase(key), line });
  }

  const spreadRe = /\.\.\.\s*([A-Za-z_$][\w$]*)/g;
  while ((match = spreadRe.exec(trimmed))) {
    const name = match[1];
    const entries = locals.get(name);
    let resolved = false;
    if (entries && !seen.has(name)) {
      const before = entries.filter((entry) => entry.offset <= tagStart);
      const chosen = before.length > 0 ? before[before.length - 1] : entries[entries.length - 1];
      if (chosen) {
        const next = new Set(seen);
        next.add(name);
        inspectStyleExpression(chosen.text, chosen.offset, starts, locals, tagStart, next, out);
        resolved = true;
      }
    }
    if (!resolved) {
      out.push({
        prop: '<spread>',
        line: lineAtOffset(starts, base + match.index),
      });
    }
  }

  if (out.length === 0) {
    const objectish = trimmed.includes('{') || /\b(?:undefined|null)\b/.test(trimmed);
    if (!objectish) {
      out.push({ prop: 'style', line: lineAtOffset(starts, base) });
    }
  }
}

function styleViolations(attr, tagStart, starts, locals) {
  const violations = [];
  if (!attr || attr.kind !== 'expr') return violations;
  const raw = [];
  inspectStyleExpression(
    attr.value ?? '',
    tagStart + attr.valueStart,
    starts,
    locals,
    tagStart,
    new Set(),
    raw,
  );
  const seen = new Set();
  for (const item of raw) {
    const id = `${item.line}:${item.prop}`;
    if (seen.has(id)) continue;
    seen.add(id);
    violations.push(item);
  }
  return violations;
}

function sanitizeTsLine(line) {
  let out = '';
  let state = 'normal';
  let quote = '';
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    const next = line[i + 1];
    if (state === 'normal') {
      if (ch === '/' && next === '/' && (i === 0 || /\s/.test(line[i - 1]))) break;
      if (ch === '/' && next === '*') {
        state = 'block';
        out += '  ';
        i += 1;
        continue;
      }
      if (ch === '"' || ch === "'" || ch === '`') {
        state = 'quote';
        quote = ch;
        out += ' ';
        continue;
      }
      out += ch;
    } else if (state === 'block') {
      if (ch === '*' && next === '/') {
        state = 'normal';
        out += '  ';
        i += 1;
      } else {
        out += ' ';
      }
    } else {
      if (ch === '\\') {
        out += '  ';
        i += 1;
      } else if (ch === quote) {
        state = 'normal';
        out += ' ';
      } else {
        out += ' ';
      }
    }
  }
  return out;
}

function sanitizeRustLine(line) {
  let out = '';
  let inString = false;
  let inChar = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    const next = line[i + 1];
    if (inString) {
      if (ch === '\\') {
        out += '  ';
        i += 1;
      } else if (ch === '"') {
        inString = false;
        out += ' ';
      } else {
        out += ' ';
      }
      continue;
    }
    if (inChar) {
      if (ch === '\\') {
        out += '  ';
        i += 1;
      } else if (ch === "'") {
        inChar = false;
        out += ' ';
      } else {
        out += ' ';
      }
      continue;
    }
    if (ch === '/' && next === '/') break;
    if (ch === '/' && next === '*') {
      const end = line.indexOf('*/', i + 2);
      if (end === -1) break;
      out += ' '.repeat(end + 2 - i);
      i = end + 1;
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ' ';
      continue;
    }
    if (ch === "'") {
      if (line[i + 2] === "'" || (next === '\\' && line.indexOf("'", i + 2) !== -1)) {
        inChar = true;
        out += ' ';
        continue;
      }
    }
    out += ch;
  }
  return out;
}

function hasReuseIgnore(lines, idx) {
  for (let j = idx - 1; j >= Math.max(0, idx - 20); j -= 1) {
    const t = lines[j].trim();
    if (/^\/\/\s*reuse-ignore:\s*(.*)$/.test(t)) return true;
    if (t === '') break;
    if (
      t.startsWith('//') ||
      t.startsWith('/*') ||
      t.startsWith('*') ||
      t.endsWith('*/') ||
      t.startsWith('#[')
    ) {
      continue;
    }
    break;
  }
  return false;
}

function isInformativeName(name) {
  return splitWords(name).some((token) => token.length >= 2 && !STOP_WORDS.has(token));
}

function normalizedName(name) {
  return splitWords(name).join('');
}

function languageFamily(rel) {
  if (rel.endsWith('.rs')) return 'rust';
  if (/\.(?:ts|tsx|js|jsx)$/.test(rel)) return 'ts';
  return 'unknown';
}

function camelToSnake(name) {
  return name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase();
}

function definitionsInSource(source, name) {
  if (!source || !name) return false;
  const escaped = name.replace(/[$]/g, '\\$');
  const snake = camelToSnake(name).replace(/[$]/g, '\\$');
  const names = escaped === snake ? escaped : `${escaped}|${snake}`;
  const re = new RegExp(
    `(^|\\n)\\s*(?:export\\s+)?(?:default\\s+)?(?:pub(?:\\s*\\([^)]*\\))?\\s+)?(?:(?:const|async|unsafe|extern)\\s+)*(?:function|fn|const|let|struct|enum|trait|type|interface|class)\\s+(?:${names})\\b`,
  );
  return re.test(source);
}

function loadCatalog(rootAbs) {
  const catalogAbs = path.join(rootAbs, 'tools', 'guards', 'reuse-catalog.json');
  try {
    const st = fs.lstatSync(catalogAbs);
    if (!st.isFile() || st.isSymbolicLink() || st.size > MAX_CATALOG_BYTES) return [];
    const parsed = JSON.parse(fs.readFileSync(catalogAbs, 'utf8'));
    const entries = Array.isArray(parsed) ? parsed : parsed?.entries;
    if (!Array.isArray(entries)) return [];
    return entries
      .filter(
        (entry) =>
          entry &&
          typeof entry.name === 'string' &&
          typeof entry.path === 'string',
      )
      .map((entry) => ({
        ...entry,
        line: Number.isFinite(entry.line) ? entry.line : 1,
      }));
  } catch {
    return [];
  }
}

function buildReuseIndex(entries) {
  const index = new Map();
  for (const entry of entries) {
    if (!isInformativeName(entry.name)) continue;
    const family = languageFamily(entry.path);
    if (family === 'unknown') continue;
    const key = normalizedName(entry.name);
    if (!key) continue;
    const list = index.get(key) ?? [];
    list.push({ ...entry, family });
    index.set(key, list);
  }
  return index;
}

function kindPreferences(family, kind) {
  if (family === 'rust') {
    if (kind === 'struct' || kind === 'type') return ['rust-struct'];
    if (kind === 'enum') return ['rust-enum'];
    if (kind === 'trait') return ['rust-trait'];
    return ['rust-fn'];
  }
  if (kind === 'component') return ['ts-component'];
  if (kind === 'class') return ['ts-class', 'ts-component'];
  return ['ts-function', 'ts-hook', 'ts-const', 'ts-component'];
}

function pickReuseEntry(index, rel, family, name, kind) {
  const list = index.get(normalizedName(name));
  if (!list || list.length === 0) return null;
  const prefs = kindPreferences(family, kind);
  const candidates = list.filter((entry) => entry.family === family && entry.path !== rel);
  if (candidates.length === 0) return null;
  candidates.sort((a, b) => {
    const exactA = a.name === name ? 0 : 1;
    const exactB = b.name === name ? 0 : 1;
    if (exactA !== exactB) return exactA - exactB;
    const kindA = prefs.includes(a.kind) ? 0 : 1;
    const kindB = prefs.includes(b.kind) ? 0 : 1;
    if (kindA !== kindB) return kindA - kindB;
    if (a.path !== b.path) return a.path < b.path ? -1 : 1;
    return a.line - b.line;
  });
  return candidates[0];
}

function isFunctionLikeRhs(content, eqOffset) {
  const slice = content.slice(eqOffset + 1, eqOffset + 1 + 600).trimStart();
  if (/^(?:async\s+)?function\b/.test(slice)) return true;
  if (/^(?:React\.)?(?:memo|forwardRef)\s*(?:<[^>]*>)?\s*\(/.test(slice)) return true;
  if (/^(?:async\s*)?(?:<[^>]*>\s*)?\(/.test(slice)) {
    return /=>/.test(slice.slice(0, 400));
  }
  if (/^(?:async\s+)?[A-Za-z_$][\w$]*\s*=>/.test(slice)) return true;
  return false;
}

function detectTsDefinition(line, content, lineOffset, rel) {
  if (/^\s/.test(line)) return null;
  const text = sanitizeTsLine(line);
  let match = text.match(
    /^(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\b/,
  );
  if (match) {
    const name = match[1];
    const kind = /\.(tsx|jsx)$/.test(rel) && /^[A-Z]/.test(name) ? 'component' : 'function';
    return { name, kind, label: kind };
  }
  match = text.match(
    /^(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?class\s+([A-Za-z_$][\w$]*)\b/,
  );
  if (match) {
    return { name: match[1], kind: 'class', label: 'class' };
  }
  match = text.match(/^(?:export\s+)?(?:declare\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\b/);
  if (!match) return null;
  const name = match[1];
  const eqIdx = text.indexOf('=', match[0].length - 1);
  if (eqIdx === -1) return null;
  if (!isFunctionLikeRhs(content, lineOffset + eqIdx)) return null;
  const kind = /\.(tsx|jsx)$/.test(rel) && /^[A-Z]/.test(name) ? 'component' : 'function';
  return { name, kind, label: kind };
}

function detectRustDefinition(line) {
  const text = sanitizeRustLine(line);
  const match = text.match(
    /^\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:(?:const|async|unsafe|extern\s+"[^"]*")\s+)*(fn|struct|enum|trait|union|type)\s+([A-Za-z_][A-Za-z0-9_]*)\b/,
  );
  if (!match) return null;
  const keyword = match[1];
  const name = match[2];
  const kind = keyword === 'fn' ? 'function' : keyword === 'union' ? 'struct' : keyword;
  const label = keyword === 'fn' ? 'function' : keyword === 'type' ? 'type' : kind;
  return { name, kind, label };
}

function tsxFindings(rel, content, starts, lines, added, push) {
  const isTsx = /\.(?:tsx|jsx)$/.test(rel);
  if (isTsx) {
    for (const lineNo of added) {
      const raw = lines[lineNo - 1];
      if (raw === undefined) continue;
      const trimmed = raw.trim();
      if (
        trimmed.startsWith('//') ||
        trimmed.startsWith('*') ||
        trimmed.startsWith('/*') ||
        trimmed.startsWith('{/*')
      ) {
        continue;
      }
      const sanitized = sanitizeTsLine(raw);
      const re = /<([a-z][\w-]*)(?=[\s/>]|$)/g;
      const seen = new Set();
      let match;
      while ((match = re.exec(sanitized))) {
        const tag = match[1];
        const hint = RAW_CONTROL_HINTS[tag];
        if (!hint || seen.has(tag)) continue;
        seen.add(tag);
        push(
          rel,
          lineNo,
          10,
          `G7 ${rel}:${lineNo} raw <${tag}> - use ${hint}`,
        );
      }
    }
    const tags = scanJsxOpeningTags(content);
    const locals = tags.length > 0 ? collectLocalObjects(content) : new Map();
    for (const tag of tags) {
      const attrs = parseTagAttributes(tag.text);
      const classes = classNameTokens(attrs.get('className') ?? attrs.get('class'));
      const sharedClass = classes.find(isSharedClassToken);
      if (!SHARED_CONTROL_TAGS.has(tag.name) && !sharedClass) continue;
      const styleAttr = attrs.get('style');
      if (!styleAttr) continue;
      const element = sharedClass && !SHARED_CONTROL_TAGS.has(tag.name) ? `${tag.name}.${sharedClass}` : tag.name;
      for (const violation of styleViolations(styleAttr, tag.start, starts, locals)) {
        if (!added.has(violation.line)) continue;
        push(
          rel,
          violation.line,
          15,
          `CONS-R16 ${rel}:${violation.line} ${element} inline style ${violation.prop} - use shared control props/variants from ui/src/components/index.ts instead of inline geometry`,
        );
      }
    }
  }
}

function cssFindings(rel, content, starts, added, push) {
  const cleaned = content.replace(/\/\*[\s\S]*?\*\//g, (match) =>
    match.replace(/[^\n]/g, ' '),
  );
  const ruleRe = /([^{}]*)\{([^{}]*)\}/g;
  let match;
  while ((match = ruleRe.exec(cleaned))) {
    const selectorRaw = match[1];
    const selector = selectorRaw.trim();
    if (!selector || selector.startsWith('@')) continue;
    if (!CSS_SHARED_SELECTOR_PATTERNS.some((pattern) => pattern.test(selector))) continue;
    const selectorStart = match.index + Math.max(0, selectorRaw.search(/\S/));
    const selectorLine = lineAtOffset(starts, selectorStart);
    const bodyStart = match.index + match[1].length + 1;
    const body = match[2];
    let offsetInBody = 0;
    for (const part of body.split(';')) {
      const partStart = bodyStart + offsetInBody;
      offsetInBody += part.length + 1;
      const decl = part.trim();
      if (!decl || decl.startsWith('@')) continue;
      const colon = decl.indexOf(':');
      if (colon <= 0) continue;
      const prop = decl.slice(0, colon).trim().toLowerCase();
      if (!CSS_GUARDED_PROPERTY.test(prop)) continue;
      const propOffset = partStart + part.indexOf(decl.slice(0, colon).trim());
      const line = lineAtOffset(starts, propOffset);
      if (!added.has(line) && !added.has(selectorLine)) continue;
      push(
        rel,
        line,
        20,
        `CONS-R16 ${rel}:${line} ${selector} overrides ${prop} - keep shared control geometry in ui/src/components/styles/components; feature CSS is layout-only`,
      );
    }
  }
}

function rustFindings(rel, content, starts, lines, added, push) {
  const testSpans = content.includes('cfg') ? rustTestSpans(content) : [];
  for (const lineNo of added) {
    const raw = lines[lineNo - 1];
    if (raw === undefined) continue;
    const offset = starts[lineNo - 1] ?? 0;
    if (testSpans.some(([start, end]) => offset >= start && offset < end)) continue;
    const trimmed = raw.trim();
    if (trimmed.startsWith('//') || trimmed.startsWith('*') || trimmed.startsWith('/*')) continue;
    const sanitized = sanitizeRustLine(raw);
    for (const rule of RUST_RULES) {
      let matched = null;
      for (const pattern of rule.patterns) {
        const found = sanitized.match(pattern);
        if (found) {
          matched = found[0].trim();
          break;
        }
      }
      if (!matched) continue;
      push(
        rel,
        lineNo,
        30,
        `${rule.id} ${rel}:${lineNo} ${matched} - ${rule.hint}`,
      );
    }
  }
}

function reuseFindings(rel, content, starts, lines, added, options, push) {
  const family = languageFamily(rel);
  if (family === 'unknown') return;
  const { deadline } = options;
  const spans = family === 'rust' && content.includes('cfg') ? rustTestSpans(content) : [];
  for (let index = 0; index < added.length; index += 1) {
    if ((index & 63) === 0 && Date.now() > deadline) break;
    const lineNo = added[index];
    const raw = lines[lineNo - 1];
    if (raw === undefined) continue;
    const trimmed = raw.trim();
    if (trimmed.startsWith('//') || trimmed.startsWith('*') || trimmed.startsWith('/*')) continue;
    const offset = starts[lineNo - 1] ?? 0;
    if (spans.some(([start, end]) => offset >= start && offset < end)) continue;
    const def =
      family === 'rust'
        ? detectRustDefinition(raw)
        : detectTsDefinition(raw, content, offset, rel);
    if (!def || !isInformativeName(def.name)) continue;
    if (hasReuseIgnore(lines, lineNo - 1)) continue;
    if (options.baselineCache.has(rel)) {
      const base = options.baselineCache.get(rel);
      if (base && definitionsInSource(base, def.name)) continue;
    } else {
      let base = null;
      if (options.tracked.has(rel)) {
        const remaining = deadline - Date.now();
        if (remaining > 0) {
          const res = git(options.rootAbs, ['show', `:${rel}`], remaining);
          if (!res.error && res.status === 0) base = res.stdout;
        }
      }
      options.baselineCache.set(rel, base);
      if (base && definitionsInSource(base, def.name)) continue;
    }
    if (!options.catalogLoaded) {
      options.catalogLoaded = true;
      options.reuseIndex = buildReuseIndex(loadCatalog(options.rootAbs));
    }
    const entry = pickReuseEntry(options.reuseIndex, rel, family, def.name, def.kind);
    if (!entry) continue;
    push(
      rel,
      lineNo,
      40,
      `REUSE G10 new ${def.label} ${def.name} (${rel}:${lineNo}) repeats ${entry.name} (${entry.path}:${entry.line}) - reuse it or add // reuse-ignore: <reason>`,
    );
  }
}

async function checkEditsInternal(root, paths) {
  if (typeof root !== 'string' || !root.trim()) return [];
  const started = Date.now();
  const deadline = started + TIME_BUDGET_MS;
  const rootAbs = path.resolve(root);
  const input =
    typeof paths === 'string'
      ? [paths]
      : paths && typeof paths[Symbol.iterator] === 'function'
        ? [...paths]
        : [];
  if (input.length === 0) return [];

  const candidates = [];
  const seen = new Set();
  let totalBytes = 0;
  for (const raw of input) {
    if (Date.now() > deadline) break;
    if (typeof raw !== 'string' || !raw || raw.includes('\0')) continue;
    const abs = path.isAbsolute(raw) ? path.normalize(raw) : path.resolve(rootAbs, raw);
    const rel = relativeInsideRoot(rootAbs, abs);
    if (!rel || !isRelevantPath(rel)) continue;
    const key = process.platform === 'win32' ? rel.toLowerCase() : rel;
    if (seen.has(key)) continue;
    seen.add(key);
    const file = readCandidate(rootAbs, rel, abs);
    if (!file) continue;
    if (totalBytes + file.bytes > MAX_TOTAL_BYTES) break;
    totalBytes += file.bytes;
    const lines = file.content.split(/\r?\n/);
    candidates.push({
      rel,
      abs,
      content: file.content,
      lines,
      starts: lineStartsOf(file.content),
    });
    if (candidates.length >= MAX_FILES) break;
  }
  if (candidates.length === 0) return [];

  const changed = computeChanged(rootAbs, candidates, deadline);
  const findings = [];
  const push = (rel, line, order, msg) => {
    findings.push({ rel, line, order, msg });
  };
  const tracked = new Set();
  for (const item of candidates) {
    if (changed.get(item.rel)?.tracked) tracked.add(item.rel);
  }
  const options = {
    rootAbs,
    deadline,
    tracked,
    catalogLoaded: false,
    reuseIndex: null,
    baselineCache: new Map(),
  };

  for (const item of candidates) {
    if (Date.now() > deadline) break;
    const info = changed.get(item.rel);
    if (!info || info.added.size === 0) continue;
    const added = [...info.added].sort((a, b) => a - b);
    try {
      if (item.rel.endsWith('.css')) {
        cssFindings(item.rel, item.content, item.starts, new Set(added), push);
      } else if (item.rel.endsWith('.rs')) {
        rustFindings(item.rel, item.content, item.starts, item.lines, added, push);
        reuseFindings(item.rel, item.content, item.starts, item.lines, added, options, push);
      } else {
        tsxFindings(item.rel, item.content, item.starts, item.lines, new Set(added), push);
        reuseFindings(item.rel, item.content, item.starts, item.lines, added, options, push);
      }
    } catch {
      // A malformed/unreadable file must never break the post-tool gate.
    }
  }

  findings.sort((a, b) => {
    if (a.rel !== b.rel) return a.rel < b.rel ? -1 : 1;
    if (a.line !== b.line) return a.line - b.line;
    if (a.order !== b.order) return a.order - b.order;
    if (a.msg !== b.msg) return a.msg < b.msg ? -1 : 1;
    return 0;
  });
  const out = [];
  const emitted = new Set();
  for (const finding of findings) {
    if (emitted.has(finding.msg)) continue;
    emitted.add(finding.msg);
    out.push(finding.msg);
  }
  return out;
}

export async function checkEdits(root, paths) {
  try {
    return await checkEditsInternal(root, paths);
  } catch {
    return [];
  }
}
