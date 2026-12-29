#!/usr/bin/env node
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const BACKEND_BASELINE_REL = 'tools/guards/backend-baseline.json';
const UI_BASELINE_REL = 'tools/guards/ui-baseline.json';
const RETRY_INVENTORY_REL = 'crates/desktop/tests/fixtures/bef_retry_inventory.json';
const SHRINK_FIX = 'node tools/guards/foundation-gate.mjs --shrink';

// Plan-named entry points (docs/plans/backend-foundation.md section R; same
// table as ENTRY_PATHS in crates/desktop/tests/backend_foundation.rs, kept in
// sync by a test). Only these exact files may hold their rule's pattern.
export const BACKEND_ENTRY_PATHS = {
  'BE-R1': ['crates/domain/src/http.rs', 'crates/provider-pikpak/src/transport/classify.rs', 'crates/scrape/src/http.rs'],
  'BE-R2': ['crates/domain/src/retry.rs', 'crates/core/src/shared/retry.rs', 'crates/core/src/retry.rs', 'crates/provider-pikpak/src/transport/sleeper.rs'],
  'BE-R4': ['crates/core/src/shared/tasks.rs', 'crates/core/src/tasks.rs', 'crates/desktop/src/wiring/mod.rs'],
  'BE-R7': ['crates/desktop/src/platform/clock.rs', 'crates/provider-pikpak/src/platform/clock.rs', 'crates/provider-pikpak/src/platform/random.rs', 'crates/core/src/shared/ids.rs', 'crates/core/src/shared/clock.rs', 'crates/storage-sqlite/src/store/mod.rs'],
  'BE-R9': ['crates/provider-pikpak/src/transport/planes/client.rs', 'crates/scrape/src/http.rs'],
  'BE-R10': ['crates/domain/src/limits.rs', 'crates/core/src/limits.rs', 'crates/provider-fake/src/limits.rs', 'crates/desktop/src/limits.rs', 'crates/provider-pikpak/src/transport/tuning.rs', 'crates/domain/src/retry_policy.rs'],
};

// UI entry points (docs/plans/ui-foundation.md R; same exemptions as the vitest
// guards in ui/tests/unit/guards/). Only these files may hold their pattern.
export const UI_ENTRY_PATHS = {
  'UI-R20': ['ui/src/components/styles/tokens.css', 'ui/src/components/styles/motion-reduced.css', 'ui/src/components/motion.ts'],
};

function isUiEntryPath(ruleId, rel) {
  return (UI_ENTRY_PATHS[ruleId] ?? []).some((entry) => (entry.endsWith('/') ? rel.startsWith(entry) : rel === entry));
}

function isBackendEntryPath(ruleId, rel) {
  return (BACKEND_ENTRY_PATHS[ruleId] ?? []).includes(rel);
}

const BACKEND_RULES = [
  {
    id: 'BE-R1',
    patterns: [
      String.raw`\bstatus(\(\))?\s*(==|!=|>=|<=|>|<)\s*\d{3}\b`,
      String.raw`StatusCode::[A-Z_]+`,
      String.raw`\(400\.\.500\)|400\.\.=499`,
    ],
    fix: 'planned home crates/provider-pikpak/src/transport/error_classifier.rs and crates/scrape/src/error_classifier.rs: route HTTP status + body through the one classifier per transport; do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R2',
    patterns: [
      String.raw`tokio::time::sleep\(`,
      String.raw`std::thread::sleep\(`,
      String.raw`\battempts?\s*(\+=|<|>=)`,
    ],
    fix: 'planned home crates/core/src/shared/retry.rs: use the single bounded retry helper (ERR-03); do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R3',
    patterns: [
      String.raw`spawn_blocking\(`,
      String.raw`map_err\(\|_\|\s*IpcError`,
    ],
    scope: (rel) => rel.startsWith('crates/desktop/src/commands/'),
    fix: 'planned home crates/desktop/src/wiring/command.rs: route each #[tauri::command] body through the one command wrapper; do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R4',
    patterns: [
      String.raw`tokio::spawn\(`,
      String.raw`async_runtime::spawn\(`,
      String.raw`std::thread::spawn\(`,
      String.raw`thread::Builder::new`,
      String.raw`tokio::time::interval\(`,
    ],
    fix: 'planned home crates/desktop/src/wiring/tasks.rs: start work through the one task launcher (cancellation, shutdown, account-switch fence, idle stop); do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R5',
    patterns: [
      String.raw`"\s*(SELECT|INSERT INTO|UPDATE|DELETE FROM|CREATE TABLE)\s`,
    ],
    scope: (rel) => !rel.startsWith('crates/storage-sqlite/'),
    fix: 'entry point crates/storage-sqlite/src/store/mod.rs (SqliteTransferStore and store modules): call the store API instead of embedding SQL; do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R6',
    patterns: [String.raw`\b(println|eprintln|print|eprint|dbg)!\(`],
    fix: 'entry point crates/desktop/src/wiring/mod.rs diag_log(DiagLogLevel::Info, "target", "message") (BE-R6 logging with fixed fields and redactor)',
  },
  {
    id: 'BE-R7',
    patterns: [
      String.raw`SystemTime::now\(`,
      String.raw`Utc::now\(`,
      String.raw`OffsetDateTime::now_utc\(`,
      String.raw`Uuid::new_v4\(`,
    ],
    fix: 'entry point Clock port in crates/core/ports (inject the port; see crates/core/src/transfers/ports.rs Clock) and the one id generator; planned home crates/core/src/shared/clock.rs; do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R8',
    patterns: [
      String.raw`\.unwrap\(\)`,
      String.raw`\.expect\(`,
      String.raw`\bpanic!\(`,
      String.raw`\bunreachable!\(`,
      String.raw`\btodo!\(`,
      String.raw`\bunimplemented!\(`,
    ],
    fix: 'entry point crates/domain/src/error.rs DomainError: return a typed Result<_, DomainError> instead of panicking (BE-R8)',
  },
  {
    id: 'BE-R9',
    patterns: [
      String.raw`reqwest::Client::new\(`,
      String.raw`Client::builder\(\)`,
      String.raw`ClientBuilder::new\(`,
    ],
    fix: 'entry point crates/provider-pikpak/src/transport/planes/client.rs (Planes) and crates/scrape/src/http.rs (ReqwestScrapeHttp::new): obtain the shared client factory; do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'BE-R10',
    patterns: [
      String.raw`Duration::from_[A-Za-z0-9_]+\(\s*\d`,
      String.raw`\b(?:timeout|sleep)\(\s*\d`,
    ],
    // R10 exemption = exact BACKEND_ENTRY_PATHS files only (N03).
    fix: 'entry point: one limits module per crate (crates/<crate>/src/limits.rs): define the named limit/timeout constant there and import it; do not write literal duration/timeout numbers outside limits modules (BE-R10)',
  },
  {
    id: 'BE-G6',
    patterns: [
      String.raw`Err\(String`,
      String.raw`Result<\s*_,\s*String\s*>`,
      String.raw`\banyhow!`,
      String.raw`Box<dyn\s+(?:std::error::)?Error`,
      String.raw`map_err\(\|e\|\s*e\.to_string\(\)\)`,
    ],
    fix: 'entry points crates/domain/src/error.rs DomainError and crates/desktop/src/ipc/error.rs IpcError: use stable error codes instead of string errors (G6)',
  },
];

const UI_RULES = [
  {
    id: 'UI-R17',
    patterns: [String.raw`toast\(|showToast\(`],
    fix: 'planned home ui/src/domain/reportOutcome.ts: call reportOutcome({ kind, messageKey }) instead of toast()/showToast(); do not write a parallel helper; ask the orchestrator',
  },
  {
    id: 'UI-R20',
    patterns: [],
    fix: 'entry point ui/src/components/styles/tokens.css (--motion-* tokens) and ui/src/components/motion.ts: use var(--motion-*); @keyframes live only in ui/src/components/styles/**',
  },
  {
    id: 'UI-G6',
    patterns: [],
    fix: 'entry point ui/src/ipc/client.ts and ui/src/domain/portError.ts (parsePortError / typed PortErrorShape): compare error codes only in ui/src/ipc/** and throw via the shared error shape, not throw new Error (G6)',
  },
];

function compileRule(rule) {
  return {
    ...rule,
    regexes: (rule.patterns || []).map((pattern) => new RegExp(pattern, 'g')),
  };
}

const BACKEND_COMPILED = BACKEND_RULES.map(compileRule);
const UI_COMPILED = UI_RULES.map(compileRule);
const FIX_BY_RULE = new Map(
  [...BACKEND_COMPILED, ...UI_COMPILED].map((rule) => [rule.id, rule.fix])
);

const FIX_G13 =
  'tests: keep assertions and skips visible in the test file; a skip/assertion change needs commit line GATE-WAIVER: user YYYY-MM-DD "<user\'s words>"; test helpers live in ui/tests/unit/guards/guard-helpers.ts and crates/desktop/tests/ipc_common; do not write a parallel helper; ask the orchestrator';
const FIX_G14 =
  'entry point: run cargo test -p mypikpak-desktop --test architecture_boundaries -- --ignored regenerate_specta_bindings, then stage ui/src/ipc/generated/bindings.ts together with the IPC/command change';
const FIX_G15 =
  'entry point crates/storage-sqlite/migrations/: add a new contiguous NNNN_name.sql migration and register it in crates/storage-sqlite/src/migrations.rs; never modify or delete an existing migration';
const FIX_G16 =
  'entry point Cargo.toml / package.json: pin the new dependency exactly ("=x.y.z" in Cargo.toml, "x.y.z" in package.json) and add commit line DEP-WAIVER: <name>@<version> <reason>';
const FIX_G17 =
  'SEC-01 entry point: sanitize fixtures with synthetic values (example.invalid addresses, fake tokens, relative paths) before staging; never commit machine paths, emails, bearer/access/refresh/captcha tokens or device ids';
const FIX_G18 =
  'entry point README.md <-> README.zh-CN.md and CHANGELOG.md <-> CHANGELOG.zh-CN.md: edit and stage both files of the pair in the same commit (DOC-01)';
const FIX_G19 =
  'entry point tools/guards/hooks/: ensure node and tools/guards/foundation-gate.mjs are present and valid; a hook crash is always a FAIL, never a pass';
const FIX_WAIVER =
  'guarded baseline increase needs commit line GATE-WAIVER: user YYYY-MM-DD "<user\'s words>"; shrinks need no waiver';

function parseArgs(argv) {
  const flags = {
    check: false,
    writeBaseline: false,
    shrink: false,
    staged: false,
    warn: false,
    hook: null,
    hookArg: '',
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--check') flags.check = true;
    else if (arg === '--write-baseline') flags.writeBaseline = true;
    else if (arg === '--shrink') flags.shrink = true;
    else if (arg === '--staged') flags.staged = true;
    else if (arg === '--warn') flags.warn = true;
    else if (arg === '--hook') {
      const value = argv[i + 1];
      if (!value) {
        console.error('Missing value for --hook');
        process.exit(2);
      }
      flags.hook = value;
      i += 1;
      if (value === 'commit-msg') {
        flags.hookArg = argv[i + 1] || '';
        if (argv[i + 1]) i += 1;
      }
    } else {
      console.error(`Unknown argument: ${arg}`);
      process.exit(2);
    }
  }
  return flags;
}

function git(args, cwd, encoding = 'utf8') {
  return spawnSync('git', ['-C', cwd, ...args], {
    encoding,
    maxBuffer: 64 * 1024 * 1024,
  });
}

function findRepoRoot(startDir) {
  const res = git(['rev-parse', '--show-toplevel'], startDir);
  if (res.status === 0 && res.stdout.trim()) {
    return res.stdout.trim();
  }
  return startDir;
}

function isTestOnlyRustBasename(rel) {
  const base = rel.slice(rel.lastIndexOf('/') + 1);
  return base === 'tests.rs' || base.endsWith('_tests.rs') || base.endsWith('_perf.rs');
}

function isCandidatePath(rel) {
  const parts = rel.split('/');
  if (parts.length < 4) return false;
  if (parts[0] !== 'crates') return false;
  if (!rel.startsWith(`crates/${parts[1]}/src/`)) return false;
  if (!rel.endsWith('.rs')) return false;
  const dirs = parts.slice(0, -1);
  if (dirs.includes('tests') || dirs.includes('benches')) return false;
  if (isTestOnlyRustBasename(rel)) return false;
  return true;
}

function isUiCandidatePath(rel) {
  if (!rel.startsWith('ui/src/')) return false;
  if (rel.startsWith('ui/src/ipc/generated/')) return false;
  if (rel.startsWith('ui/preview/')) return false;
  if (!/\.(ts|tsx|css)$/.test(rel)) return false;
  const base = rel.slice(rel.lastIndexOf('/') + 1);
  if (/\.(?:test|spec)\./.test(base)) return false;
  return true;
}

function walkRsFiles(root) {
  const cratesDir = path.join(root, 'crates');
  const files = [];
  if (!existsSync(cratesDir)) return files;
  const walk = (dir, relPrefix) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      const rel = `${relPrefix}/${entry.name}`;
      if (entry.isDirectory()) {
        if (entry.name === 'tests' || entry.name === 'benches') continue;
        walk(full, rel);
      } else if (entry.isFile() && entry.name.endsWith('.rs')) {
        files.push(rel);
      }
    }
  };
  for (const entry of readdirSync(cratesDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const srcDir = path.join(cratesDir, entry.name, 'src');
    if (!existsSync(srcDir)) continue;
    walk(srcDir, `crates/${entry.name}/src`);
  }
  files.sort();
  return files;
}

function walkUiFiles(root) {
  const srcDir = path.join(root, 'ui', 'src');
  const files = [];
  if (!existsSync(srcDir)) return files;
  const walk = (dir, relPrefix) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      const rel = `${relPrefix}/${entry.name}`;
      if (entry.isDirectory()) {
        if (rel === 'ui/src/ipc/generated') continue;
        walk(full, rel);
      } else if (entry.isFile() && /\.(ts|tsx|css)$/.test(entry.name)) {
        if (isUiCandidatePath(rel)) files.push(rel);
      }
    }
  };
  walk(srcDir, 'ui/src');
  files.sort();
  return files;
}

function normalizedLine(line) {
  return line.trim().replace(/\s+/g, ' ');
}

function skipRustCommentOrString(content, i) {
  const ch = content[i];
  if (ch === '/' && content[i + 1] === '/') {
    const nl = content.indexOf('\n', i + 2);
    return nl === -1 ? content.length : nl;
  }
  if (ch === '/' && content[i + 1] === '*') {
    let depth = 1;
    let j = i + 2;
    while (j < content.length && depth > 0) {
      if (content[j] === '/' && content[j + 1] === '*') {
        depth += 1;
        j += 2;
      } else if (content[j] === '*' && content[j + 1] === '/') {
        depth -= 1;
        j += 2;
      } else {
        j += 1;
      }
    }
    return j;
  }
  let j = i;
  if (content[j] === 'b' || content[j] === 'c') j += 1;
  if (content[j] === 'r') {
    let k = j + 1;
    let hashes = 0;
    while (content[k] === '#') {
      hashes += 1;
      k += 1;
    }
    if (content[k] === '"') {
      const close = `"${'#'.repeat(hashes)}`;
      const end = content.indexOf(close, k + 1);
      return end === -1 ? content.length : end + close.length;
    }
  }
  if (content[i] === '"') {
    let k = i + 1;
    while (k < content.length) {
      if (content[k] === '\\') k += 2;
      else if (content[k] === '"') return k + 1;
      else k += 1;
    }
    return content.length;
  }
  if (content[i] === "'") {
    if (content[i + 1] === '\\') {
      let k = i + 2;
      if (content[k] === 'x') k += 4;
      else if (content[k] === 'u' && content[k + 1] === '{') {
        const end = content.indexOf('}', k + 2);
        k = end === -1 ? content.length : end + 1;
      } else {
        k += 2;
      }
      if (content[k] === "'") return k + 1;
      return -1;
    }
    if (content[i + 2] === "'" && content[i + 1] !== '\n') return i + 3;
    return -1;
  }
  return -1;
}

function matchAttributeEnd(content, start) {
  let i = start + 1;
  while (
    i < content.length &&
    (content[i] === ' ' || content[i] === '\t' || content[i] === '\r' || content[i] === '\n')
  ) {
    i += 1;
  }
  if (content[i] !== '[') return -1;
  let depth = 0;
  let j = i;
  while (j < content.length) {
    const skipped = skipRustCommentOrString(content, j);
    if (skipped > j) {
      j = skipped;
      continue;
    }
    if (content[j] === '[') depth += 1;
    else if (content[j] === ']') {
      depth -= 1;
      if (depth === 0) return j + 1;
    }
    j += 1;
  }
  return -1;
}

function isCfgTestAttrAt(content, start) {
  const end = matchAttributeEnd(content, start);
  if (end === -1) return false;
  const inner = content
    .slice(start, end)
    .replace(/^#\s*\[/, '')
    .replace(/\]$/, '')
    .trim();
  return /^cfg\s*\(\s*test\s*\)$/.test(inner);
}

function findRustItemEnd(content, pos) {
  let i = pos;
  while (i < content.length) {
    const skipped = skipRustCommentOrString(content, i);
    if (skipped > i) {
      i = skipped;
      continue;
    }
    if (/\s/.test(content[i])) {
      i += 1;
      continue;
    }
    if (content[i] === '#') {
      const end = matchAttributeEnd(content, i);
      if (end !== -1) {
        i = end;
        continue;
      }
    }
    break;
  }
  let j = i;
  while (j < content.length) {
    const skipped = skipRustCommentOrString(content, j);
    if (skipped > j) {
      j = skipped;
      continue;
    }
    const ch = content[j];
    if (ch === '{') {
      let depth = 0;
      let k = j;
      while (k < content.length) {
        const sk = skipRustCommentOrString(content, k);
        if (sk > k) {
          k = sk;
          continue;
        }
        if (content[k] === '{') depth += 1;
        else if (content[k] === '}') {
          depth -= 1;
          if (depth === 0) return k + 1;
        }
        k += 1;
      }
      return content.length;
    }
    if (ch === ';') return j + 1;
    if (ch === '}') return j;
    j += 1;
  }
  return content.length;
}

function blankSpan(text) {
  return text.replace(/[^\n]/g, ' ');
}

function stripCfgTestSpans(content) {
  if (/(?:^|\n)[ \t]*#!\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/.test(content)) {
    return blankSpan(content);
  }
  let out = '';
  let i = 0;
  while (i < content.length) {
    const skipped = skipRustCommentOrString(content, i);
    if (skipped > i) {
      out += content.slice(i, skipped);
      i = skipped;
      continue;
    }
    if (content[i] === '#' && content[i + 1] !== '!' && isCfgTestAttrAt(content, i)) {
      const attrEnd = matchAttributeEnd(content, i);
      const itemEnd = findRustItemEnd(content, attrEnd);
      out += blankSpan(content.slice(i, itemEnd));
      i = itemEnd;
      continue;
    }
    out += content[i];
    i += 1;
  }
  return out;
}

function countInLine(regex, line) {
  regex.lastIndex = 0;
  let count = 0;
  let match = regex.exec(line);
  while (match !== null) {
    count += 1;
    if (match.index === regex.lastIndex) regex.lastIndex += 1;
    match = regex.exec(line);
  }
  return count;
}

function lineNumberAt(content, index) {
  let line = 1;
  for (let i = 0; i < index && i < content.length; i += 1) {
    if (content[i] === '\n') line += 1;
  }
  return line;
}

function offsetsToResult(content, offsets) {
  const lines = content.split(/\r?\n/);
  const lineNos = [...new Set(offsets.map((offset) => lineNumberAt(content, offset)))].sort(
    (a, b) => a - b
  );
  return {
    total: offsets.length,
    matchedLines: lineNos.map((n) => `L${n}: ${(lines[n - 1] || '').trim()}`),
    sites: offsets.map((offset) =>
      normalizedLine(lines[lineNumberAt(content, offset) - 1] || '')
    ),
  };
}

function scanRuleLines(rule, lines) {
  let total = 0;
  const matchedLines = [];
  const sites = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    let lineMatches = 0;
    for (const regex of rule.regexes) {
      lineMatches += countInLine(regex, line);
    }
    if (lineMatches > 0) {
      total += lineMatches;
      matchedLines.push(`L${i + 1}: ${line.trim()}`);
      const norm = normalizedLine(line);
      for (let k = 0; k < lineMatches; k += 1) sites.push(norm);
    }
  }
  return { total, matchedLines, sites };
}

function scanContentPatterns(content, patterns, flags = 'g') {
  const offsets = [];
  for (const pattern of patterns) {
    const regex = new RegExp(pattern, flags);
    let match = regex.exec(content);
    while (match !== null) {
      offsets.push(match.index);
      if (match.index === regex.lastIndex) regex.lastIndex += 1;
      match = regex.exec(content);
    }
  }
  return offsetsToResult(content, offsets);
}

function scanSql(content) {
  const regex =
    /(?:r#*)?"\s*(?:select\s+(?:\*|[A-Za-z_][\w.]*(?:\s*,|\s+from\b|\s+where\b|\s+as\b|\s+join\b))|insert\s+into\b|update\s+[A-Za-z_][\w.]*\s+set\b|delete\s+from\b|create\s+(?:table|index|view|trigger)\b|alter\s+(?:table|index)\b|drop\s+(?:table|index|view|trigger)\b|replace\s+into\b|attach\s+(?:database\b|'|"))/gi;
  const offsets = [];
  let match = regex.exec(content);
  while (match !== null) {
    offsets.push(match.index);
    if (match.index === regex.lastIndex) regex.lastIndex += 1;
    match = regex.exec(content);
  }
  return offsetsToResult(content, offsets);
}

function createAccumulator() {
  return { counts: {}, lines: {}, sites: {} };
}

function recordRule(acc, ruleId, rel, result) {
  if (result.total <= 0) return;
  if (!acc.counts[ruleId]) acc.counts[ruleId] = {};
  acc.counts[ruleId][rel] = result.total;
  if (!acc.lines[ruleId]) acc.lines[ruleId] = {};
  acc.lines[ruleId][rel] = result.matchedLines;
  if (!acc.sites[ruleId]) acc.sites[ruleId] = {};
  acc.sites[ruleId][rel] = [...result.sites].sort();
}

function scanBackendContent(rel, content, acc) {
  const production = stripCfgTestSpans(content);
  for (const rule of BACKEND_COMPILED) {
    if (rule.scope && !rule.scope(rel)) continue;
    if (isBackendEntryPath(rule.id, rel)) continue;
    let result;
    if (rule.id === 'BE-R5') {
      result = scanSql(production);
    } else {
      result = scanRuleLines(rule, production.split(/\r?\n/));
    }
    recordRule(acc, rule.id, rel, result);
  }
}

function scanUiR20(rel, content) {
  if (!rel.endsWith('.css')) return { total: 0, matchedLines: [], sites: [] };
  const offsets = [];
  for (const pattern of [
    'transition[^;{}]*\\d+(?:\\.\\d+)?m?s',
    'animation[^;{}]*\\d+(?:\\.\\d+)?m?s',
  ]) {
    const regex = new RegExp(pattern, 'g');
    let match = regex.exec(content);
    while (match !== null) {
      if (!match[0].includes('var(--motion')) offsets.push(match.index);
      if (match.index === regex.lastIndex) regex.lastIndex += 1;
      match = regex.exec(content);
    }
  }
  if (!rel.startsWith('ui/src/components/styles/')) {
    const keyframes = /@keyframes\b/g;
    let match = keyframes.exec(content);
    while (match !== null) {
      offsets.push(match.index);
      match = keyframes.exec(content);
    }
  }
  return offsetsToResult(content, offsets);
}

function scanUiG6(rel, content) {
  const offsets = [];
  const add = (regex) => {
    let match = regex.exec(content);
    while (match !== null) {
      offsets.push(match.index);
      if (match.index === regex.lastIndex) regex.lastIndex += 1;
      match = regex.exec(content);
    }
  };
  if (rel.startsWith('ui/src/features/')) {
    add(/throw new Error\(/g);
  }
  if (!rel.startsWith('ui/src/ipc/')) {
    add(/\bcode\s*(?:===|!==|==|!=)\s*["'][A-Za-z_][A-Za-z0-9_-]*["']/g);
    add(/["'][A-Za-z_][A-Za-z0-9_-]*["']\s*(?:===|!==|==|!=)\s*[^=;\n]*\bcode\b/g);
  }
  return offsetsToResult(content, offsets);
}

function scanUiContent(rel, content, acc) {
  for (const rule of UI_COMPILED) {
    if (rule.scope && !rule.scope(rel)) continue;
    if (isUiEntryPath(rule.id, rel)) continue;
    let result;
    if (rule.id === 'UI-R20') result = scanUiR20(rel, content);
    else if (rule.id === 'UI-G6') result = scanUiG6(rel, content);
    else result = scanRuleLines(rule, content.split(/\r?\n/));
    recordRule(acc, rule.id, rel, result);
  }
}

function scanTree(root) {
  const acc = createAccumulator();
  for (const rel of walkRsFiles(root)) {
    if (!isCandidatePath(rel)) continue;
    const content = readFileSync(path.join(root, rel), 'utf8');
    scanBackendContent(rel, content, acc);
  }
  return acc;
}

function scanUiTree(root) {
  const acc = createAccumulator();
  for (const rel of walkUiFiles(root)) {
    const content = readFileSync(path.join(root, rel), 'utf8');
    scanUiContent(rel, content, acc);
  }
  return acc;
}

function scanWorkspace(root) {
  return { backend: scanTree(root), ui: scanUiTree(root) };
}

function scanStaged(root) {
  // A rename is a delete plus an add here: the old path leaves with no sites, so
  // allowance that stays behind for it is stale.
  const staged = [];
  const removed = [];
  const changes = gitLines(
    root,
    ['diff', '--cached', '--no-renames', '--name-status'],
    'git diff --cached failed'
  );
  for (const line of changes) {
    const [status, rel] = line.split('\t');
    (status === 'D' ? removed : staged).push(rel);
  }
  staged.sort();
  const backendFiles = staged.filter(isCandidatePath);
  const uiFiles = staged.filter(isUiCandidatePath);
  const backend = createAccumulator();
  backend.stagedFiles = new Set([...backendFiles, ...removed.filter(isCandidatePath)]);
  for (const rel of backendFiles) {
    const show = git(['show', `:${rel}`], root);
    if (show.status !== 0 || show.error) throw gitFailure(`git show :${rel} failed`, show);
    scanBackendContent(rel, show.stdout, backend);
  }
  const ui = createAccumulator();
  ui.stagedFiles = new Set([...uiFiles, ...removed.filter(isUiCandidatePath)]);
  for (const rel of uiFiles) {
    const show = git(['show', `:${rel}`], root);
    if (show.status !== 0 || show.error) throw gitFailure(`git show :${rel} failed`, show);
    scanUiContent(rel, show.stdout, ui);
  }
  return { backend, ui };
}

function parseBaselineText(text, label) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch (err) {
    throw new Error(`${label} is not valid JSON: ${err.message}`);
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(`${label} must be a JSON object`);
  }
  return parsed;
}

function loadJsonBaseline(root, rel) {
  const p = path.join(root, rel);
  if (!existsSync(p)) return null;
  return parseBaselineText(readFileSync(p, 'utf8'), rel);
}

function loadJsonBaselineFromIndex(root, rel) {
  const res = git(['show', `:${rel}`], root);
  if (res.status !== 0 || res.error) {
    const detail = (res.stderr || res.error?.message || 'git show failed').trim();
    throw new Error(
      `baseline missing or unreadable in git index at ${rel}: ${detail}; fix: git add ${rel}`
    );
  }
  return parseBaselineText(res.stdout, `index:${rel}`);
}

function extractUiBaseline(parsed, label) {
  if (parsed === null) return {};
  if (parsed.ui && typeof parsed.ui === 'object' && !Array.isArray(parsed.ui)) {
    return parsed.ui;
  }
  if (Object.keys(parsed).some((key) => key.startsWith('UI-'))) return parsed;
  if (Object.keys(parsed).length === 0) return {};
  throw new Error(`${label} has no ui baseline section`);
}

function loadBackendBaseline(root) {
  return loadJsonBaseline(root, BACKEND_BASELINE_REL);
}

function loadUiBaseline(root) {
  return extractUiBaseline(loadJsonBaseline(root, UI_BASELINE_REL), UI_BASELINE_REL);
}

function loadBackendBaselineFromIndex(root) {
  return loadJsonBaselineFromIndex(root, BACKEND_BASELINE_REL);
}

function loadUiBaselineFromIndex(root) {
  return extractUiBaseline(
    loadJsonBaselineFromIndex(root, UI_BASELINE_REL),
    `index:${UI_BASELINE_REL}`
  );
}

function normalizeSites(acc, rules) {
  const out = {};
  for (const rule of rules) {
    const byFile = acc.sites[rule.id];
    if (!byFile) continue;
    const files = {};
    for (const file of Object.keys(byFile).sort()) {
      const list = [...byFile[file]].sort();
      if (list.length > 0) files[file] = list;
    }
    if (Object.keys(files).length > 0) out[rule.id] = files;
  }
  return out;
}

function baselineSites(value, ruleId, file) {
  if (value === undefined || value === null) return [];
  if (!Array.isArray(value)) {
    throw new Error(
      `baseline ${ruleId} ${file} must be an array of site strings; regenerate the baseline`
    );
  }
  return value.map((item) => String(item));
}

function countSites(sites) {
  const counts = new Map();
  for (const site of sites) counts.set(site, (counts.get(site) || 0) + 1);
  return counts;
}

function evaluateFamily(rules, current, baseline, restrictToFiles) {
  const fails = [];
  const shrinks = [];
  const summaries = [];
  const ruleIds = rules.map((rule) => rule.id);
  if (!restrictToFiles) {
    for (const ruleId of Object.keys(baseline)) {
      if (!ruleIds.includes(ruleId)) ruleIds.push(ruleId);
    }
  }
  for (const ruleId of ruleIds) {
    const baseByFile = baseline[ruleId] || {};
    const nowByFile = current.sites[ruleId] || {};
    const files = restrictToFiles
      ? [...restrictToFiles].sort()
      : [...new Set([...Object.keys(baseByFile), ...Object.keys(nowByFile)])].sort();
    let baseTotal = 0;
    let nowTotal = 0;
    let failCount = 0;
    let shrinkCount = 0;
    for (const file of files) {
      const baseList = baselineSites(baseByFile[file], ruleId, file);
      const nowList = nowByFile[file] || [];
      const baseCounts = countSites(baseList);
      const nowCounts = countSites(nowList);
      const added = [];
      for (const [text, count] of nowCounts) {
        const before = baseCounts.get(text) || 0;
        for (let i = 0; i < count - before; i += 1) added.push(text);
      }
      baseTotal += baseList.length;
      nowTotal += nowList.length;
      if (added.length > 0) {
        failCount += 1;
        fails.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: nowList.length,
          added: added.sort(),
          lines: current.lines[ruleId]?.[file] || [],
          fix: FIX_BY_RULE.get(ruleId) || FIX_G19,
        });
      } else if (nowList.length < baseList.length) {
        shrinkCount += 1;
        shrinks.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: nowList.length,
        });
      }
    }
    summaries.push(
      `GATE SUMMARY ${ruleId}: baseline ${baseTotal} now ${nowTotal} fail ${failCount} shrink ${shrinkCount}`
    );
  }
  return { fails, shrinks, summaries };
}

function formatShrink(entry) {
  return `GATE SHRINK ${entry.rule} ${entry.file}: baseline ${entry.base} → now ${entry.now}`;
}

function formatStale(entry, prefix = 'GATE FAIL') {
  return [
    `${prefix} ${entry.rule} ${entry.file}: baseline ${entry.base} → now ${entry.now} is stale`,
    `  fix: ${SHRINK_FIX}`,
  ].join('\n');
}

function formatFail(entry, prefix = 'GATE FAIL') {
  const head = `${prefix} ${entry.rule} ${entry.file}: baseline ${entry.base} → now ${entry.now}`;
  const detail = [];
  for (const text of entry.added || []) detail.push(`  added site: ${text}`);
  for (const line of entry.lines) detail.push(`  ${line}`);
  if (entry.fix) detail.push(`  fix: ${entry.fix}`);
  return [head, ...detail].join('\n');
}

function formatFinding(finding, prefix = 'GATE FAIL') {
  const head = `${prefix} ${finding.rule}${finding.file ? ` ${finding.file}` : ''}: ${finding.message}`;
  const out = [head];
  if (finding.lines) for (const line of finding.lines) out.push(`  ${line}`);
  if (finding.fix) out.push(`  fix: ${finding.fix}`);
  return out.join('\n');
}

function writeJsonFile(root, rel, value) {
  const p = path.join(root, rel);
  mkdirSync(path.dirname(p), { recursive: true });
  writeFileSync(p, `${JSON.stringify(value, null, 2)}\n`, 'utf8');
}

function entriesCount(baseline) {
  return Object.values(baseline).reduce(
    (sum, files) => sum + Object.keys(files || {}).length,
    0
  );
}

function shrinkBaseline(existing, current, rules, label) {
  const shrunk = {};
  let changed = 0;
  for (const ruleId of Object.keys(existing).sort()) {
    const baseByFile = existing[ruleId] || {};
    const kept = {};
    for (const file of Object.keys(baseByFile).sort()) {
      const baseList = baselineSites(baseByFile[file], ruleId, file);
      const nowList = current.sites?.[ruleId]?.[file] || [];
      const baseCounts = countSites(baseList);
      const nowCounts = countSites(nowList);
      const keptList = [];
      for (const text of [...baseCounts.keys()].sort()) {
        const keep = Math.min(baseCounts.get(text), nowCounts.get(text) || 0);
        for (let i = 0; i < keep; i += 1) keptList.push(text);
      }
      keptList.sort();
      if (keptList.length < baseList.length) {
        changed += 1;
        console.log(
          formatShrink({
            rule: ruleId,
            file,
            base: baseList.length,
            now: keptList.length,
          })
        );
      }
      if (keptList.length > 0) kept[file] = keptList;
    }
    if (Object.keys(kept).length > 0) {
      shrunk[ruleId] = {};
      for (const file of Object.keys(kept).sort()) shrunk[ruleId][file] = kept[file];
    }
  }
  return { shrunk, changed };
}

function runWriteBaseline(root, flags) {
  const backendExists = existsSync(path.join(root, BACKEND_BASELINE_REL));
  const uiExists = existsSync(path.join(root, UI_BASELINE_REL));
  if ((backendExists || uiExists) && !flags.shrink) {
    console.error(
      `GATE REFUSE: baseline already exists; use --shrink to lower it (${BACKEND_BASELINE_REL}, ${UI_BASELINE_REL})`
    );
    return 1;
  }
  if (!backendExists && !uiExists) {
    if (flags.shrink && !flags.writeBaseline) {
      console.error('GATE REFUSE: baseline does not exist; run --write-baseline');
      return 1;
    }
    const backend = normalizeSites(scanTree(root), BACKEND_COMPILED);
    writeJsonFile(root, BACKEND_BASELINE_REL, backend);
    const ui = normalizeSites(scanUiTree(root), UI_COMPILED);
    writeJsonFile(root, UI_BASELINE_REL, { ui });
    console.log(
      `Baseline written: ${BACKEND_BASELINE_REL} (${entriesCount(backend)} entries)`
    );
    console.log(`Baseline written: ${UI_BASELINE_REL} (${entriesCount(ui)} entries)`);
    return 0;
  }
  let changed = 0;
  if (backendExists) {
    const existing = loadJsonBaseline(root, BACKEND_BASELINE_REL);
    const result = shrinkBaseline(existing, scanTree(root), BACKEND_COMPILED);
    writeJsonFile(root, BACKEND_BASELINE_REL, result.shrunk);
    changed += result.changed;
  } else if (flags.writeBaseline) {
    const backend = normalizeSites(scanTree(root), BACKEND_COMPILED);
    writeJsonFile(root, BACKEND_BASELINE_REL, backend);
    console.log(`Baseline written: ${BACKEND_BASELINE_REL} (${entriesCount(backend)} entries)`);
  }
  if (uiExists) {
    const existingUi = loadUiBaseline(root);
    const result = shrinkBaseline(existingUi, scanUiTree(root), UI_COMPILED);
    writeJsonFile(root, UI_BASELINE_REL, { ui: result.shrunk });
    changed += result.changed;
  } else if (flags.writeBaseline) {
    const ui = normalizeSites(scanUiTree(root), UI_COMPILED);
    writeJsonFile(root, UI_BASELINE_REL, { ui });
    console.log(`Baseline written: ${UI_BASELINE_REL} (${entriesCount(ui)} entries)`);
  }
  console.log(`Baseline shrunk: ${changed} lowered`);
  return 0;
}

function evaluateStagedWorkspace(root) {
  const backendBaseline = loadBackendBaselineFromIndex(root);
  const uiBaseline = loadUiBaselineFromIndex(root);
  const current = scanStaged(root);
  const backendEval = evaluateFamily(
    BACKEND_COMPILED,
    current.backend,
    backendBaseline,
    current.backend.stagedFiles
  );
  const uiEval = evaluateFamily(
    UI_COMPILED,
    current.ui,
    uiBaseline,
    current.ui.stagedFiles
  );
  return {
    current,
    backendEval,
    uiEval,
    fails: [...backendEval.fails, ...uiEval.fails],
    shrinks: [...backendEval.shrinks, ...uiEval.shrinks],
    summaries: [...backendEval.summaries, ...uiEval.summaries],
  };
}

function runCheck(root, flags) {
  let backendBaseline;
  let uiBaseline;
  if (flags.staged) {
    backendBaseline = loadBackendBaselineFromIndex(root);
    uiBaseline = loadUiBaselineFromIndex(root);
  } else {
    backendBaseline = loadBackendBaseline(root);
    if (backendBaseline === null) {
      console.error(
        `GATE FAIL: baseline missing at ${BACKEND_BASELINE_REL}; run --write-baseline\n  fix: ${FIX_G19}`
      );
      return 1;
    }
    uiBaseline = loadUiBaseline(root);
  }
  let backendEval;
  let uiEval;
  if (flags.staged) {
    const current = scanStaged(root);
    backendEval = evaluateFamily(
      BACKEND_COMPILED,
      current.backend,
      backendBaseline,
      current.backend.stagedFiles
    );
    uiEval = evaluateFamily(UI_COMPILED, current.ui, uiBaseline, current.ui.stagedFiles);
  } else {
    backendEval = evaluateFamily(
      BACKEND_COMPILED,
      scanTree(root),
      backendBaseline,
      null
    );
    uiEval = evaluateFamily(UI_COMPILED, scanUiTree(root), uiBaseline, null);
  }
  const fails = [...backendEval.fails, ...uiEval.fails];
  const shrinks = [...backendEval.shrinks, ...uiEval.shrinks];
  const summaries = [...backendEval.summaries, ...uiEval.summaries];
  for (const shrink of shrinks) console.log(formatShrink(shrink));
  const prefix = flags.warn ? 'GATE WARN' : 'GATE FAIL';
  for (const shrink of shrinks) console.log(formatStale(shrink, prefix));
  for (const fail of fails) console.log(formatFail(fail, prefix));
  for (const summary of summaries) console.log(summary);
  if (fails.length > 0 || shrinks.length > 0) {
    if (flags.warn) {
      console.log('GATE WARN: failures downgraded by --warn');
      return 0;
    }
    return 1;
  }
  console.log('GATE OK');
  return 0;
}

function currentBranch(root) {
  const res = git(['symbolic-ref', '--short', 'HEAD'], root);
  return res.status === 0 ? res.stdout.trim() : '';
}

function isProtectedBranch(branch) {
  return branch === 'master' || branch === 'main' || branch.startsWith('int/');
}

function gitFailure(prefix, res) {
  const detail = (res.stderr || res.error?.message || 'git failed').trim();
  return new Error(`${prefix}: ${detail}`);
}

function getStagedEntries(root) {
  const res = git(['diff', '--cached', '--name-status', '-z'], root);
  if (res.status !== 0 || res.error) {
    throw gitFailure('git diff --cached --name-status failed', res);
  }
  const parts = res.stdout.split('\0');
  const entries = [];
  let i = 0;
  while (i < parts.length) {
    const rawStatus = parts[i];
    if (!rawStatus) {
      i += 1;
      continue;
    }
    const status = rawStatus[0];
    if (status === 'R' || status === 'C') {
      const oldPath = parts[i + 1];
      const newPath = parts[i + 2];
      i += 3;
      if (newPath) entries.push({ status, rawStatus, oldPath, path: newPath });
    } else {
      const p = parts[i + 1];
      i += 2;
      if (p) entries.push({ status, rawStatus, path: p });
    }
  }
  return entries;
}

function headContent(root, rel) {
  const tree = git(['ls-tree', '-z', 'HEAD', '--', rel], root);
  if (tree.status !== 0 || tree.error) {
    throw gitFailure('git ls-tree HEAD failed', tree);
  }
  if (!tree.stdout) return null;
  const res = git(['show', `HEAD:${rel}`], root);
  if (res.status !== 0 || res.error) {
    throw gitFailure(`git show HEAD:${rel} failed`, res);
  }
  return res.stdout;
}

function indexContent(root, rel) {
  const listed = git(['ls-files', '-z', '--', rel], root);
  if (listed.status !== 0 || listed.error) {
    throw gitFailure('git ls-files failed', listed);
  }
  if (!listed.stdout) return null;
  const res = git(['show', `:${rel}`], root);
  if (res.status !== 0 || res.error) {
    throw gitFailure(`git show :${rel} failed`, res);
  }
  return res.stdout;
}

function parseGateWaiver(message) {
  return /^GATE-WAIVER:\s*user\s+(\d{4}-\d{2}-\d{2})\s+"([^"]+)"/m.exec(message);
}

function parseDepWaivers(message) {
  const out = [];
  const regex = /^DEP-WAIVER:\s*([^\s@]+)@(\S+)\s+(\S.+)$/gm;
  let match = regex.exec(message);
  while (match !== null) {
    out.push({ name: match[1], version: match[2], reason: match[3].trim() });
    match = regex.exec(message);
  }
  return out;
}

function countRegex(content, regex) {
  regex.lastIndex = 0;
  let count = 0;
  let match = regex.exec(content);
  while (match !== null) {
    count += 1;
    if (match.index === regex.lastIndex) regex.lastIndex += 1;
    match = regex.exec(content);
  }
  return count;
}

function isUiTestPath(rel) {
  return (
    /^ui\/tests\/.*\.(?:ts|tsx|js|jsx)$/.test(rel) ||
    /^ui\/src\/.*\.(?:test|spec)\.[jt]sx?$/.test(rel)
  );
}

function isRustSourcePath(rel) {
  return /^crates\/.*\.rs$/.test(rel);
}

function isDedicatedRustTestPath(rel) {
  return (
    /^crates\/[^/]+\/(?:tests|benches)\//.test(rel) ||
    /_tests?\.rs$/.test(rel) ||
    /\/tests?\.rs$/.test(rel) ||
    /\/tests\//.test(rel)
  );
}

function rustTestRegion(rel, content) {
  if (isDedicatedRustTestPath(rel)) return content;
  // The test region is a `#[cfg(test)] mod …` block; a `#[cfg(test)]` helper
  // fn/impl in production code holds no assertions (its lock `.expect(` is not one).
  const lines = content.split(/\r?\n/);
  const idx = lines.findIndex((line, i) => {
    if (!line.includes('#[cfg(test)]')) return false;
    if (/#\[cfg\(test\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\b/.test(line)) return true;
    for (let j = i + 1; j < lines.length; j += 1) {
      const next = lines[j].trim();
      if (next === '' || next.startsWith('#[') || next.startsWith('//')) continue;
      return /^(?:pub(?:\([^)]*\))?\s+)?mod\b/.test(next);
    }
    return false;
  });
  return idx === -1 ? '' : lines.slice(idx).join('\n');
}

function testMetrics(rel, content) {
  if (isUiTestPath(rel)) {
    return {
      only: countRegex(content, /\.only\(/g),
      skips: countRegex(content, /\.skip\(|\.todo\(|test\.fixme/g),
      assertions: countRegex(content, /\bexpect\(|\bassert\b/g),
    };
  }
  return {
    only: countRegex(content, /\.only\(/g),
    skips: countRegex(content, /#\[ignore\b/g),
    assertions: countRegex(rustTestRegion(rel, content), /\bexpect\(|\bassert/g),
  };
}

// Rust: `#[ignore]` weakens coverage only when it lands on a test that already
// existed un-ignored. A NEW test that is ignored by design (release-profile
// benchmark, at-scale query-plan measurement) adds coverage and is allowed.
function rustIgnoredFnNames(content) {
  const names = new Set();
  const lines = content.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    if (!/#\[ignore\b/.test(lines[i])) continue;
    for (let j = i; j < Math.min(lines.length, i + 12); j += 1) {
      const fn = /\bfn\s+(\w+)/.exec(lines[j]);
      if (fn) {
        names.add(fn[1]);
        break;
      }
    }
  }
  return names;
}

function rustFnNames(content) {
  return new Set([...content.matchAll(/\bfn\s+(\w+)/g)].map((m) => m[1]));
}

function rustNewlyIgnoredExistingTests(oldContent, newContent) {
  const before = rustIgnoredFnNames(oldContent);
  const existed = rustFnNames(oldContent);
  return [...rustIgnoredFnNames(newContent)].filter((name) => !before.has(name) && existed.has(name));
}

function testWeakeningFindings(entries) {
  const findings = [];
  for (const entry of entries) {
    const rel = entry.path;
    const oldRel = entry.oldPath || entry.path;
    const relevant =
      isUiTestPath(rel) || isRustSourcePath(rel) || isUiTestPath(oldRel) || isRustSourcePath(oldRel);
    if (!relevant) continue;
    const oldContent = entry.oldContent ?? '';
    const newContent = entry.newContent ?? '';
    const oldMetrics = testMetrics(rel, oldContent);
    const newMetrics = testMetrics(rel, newContent);
    if (newMetrics.only > 0) {
      findings.push({
        rule: 'G13',
        file: rel,
        message: '.only( always fails; remove it',
        fix: FIX_G13,
        always: true,
      });
    }
    const rustSkipWeakens = isRustSourcePath(rel)
      ? rustNewlyIgnoredExistingTests(oldContent, newContent).length > 0
      : true;
    if (newMetrics.skips > oldMetrics.skips && rustSkipWeakens) {
      findings.push({
        rule: 'G13',
        file: rel,
        message: `skip/todo/ignore count increased ${oldMetrics.skips} → ${newMetrics.skips}; needs GATE-WAIVER`,
        fix: FIX_G13,
        waivable: true,
      });
    }
    if (newMetrics.assertions < oldMetrics.assertions) {
      findings.push({
        rule: 'G13',
        file: rel,
        message: `assertion count dropped ${oldMetrics.assertions} → ${newMetrics.assertions}; needs GATE-WAIVER`,
        fix: FIX_G13,
        waivable: true,
      });
    }
  }
  return findings;
}

function scanTestWeakening(root, entries) {
  const prepared = entries.map((entry) => ({
    ...entry,
    oldPath: entry.oldPath || entry.path,
    oldContent: entry.status === 'A' ? '' : headContent(root, entry.oldPath || entry.path) ?? '',
    newContent: entry.status === 'D' ? '' : indexContent(root, entry.path) ?? '',
  }));
  return testWeakeningFindings(prepared);
}

// G14: a `pub fn` line is contract surface only when that function carries
// #[tauri::command] in the given file text (attributes/docs directly above it);
// a `pub field:` line only inside ipc/dto/** (the specta DTO home).
function isCommandFnLine(fileText, line) {
  if (!fileText) return true;
  const lines = fileText.split(/\r?\n/);
  const at = lines.findIndex((candidate) => candidate === line);
  if (at < 0) return true;
  for (let i = at - 1; i >= 0; i -= 1) {
    const above = lines[i].trim();
    if (above.startsWith('#[tauri::command')) return true;
    if (above.startsWith('#[') || above.startsWith('///') || above.startsWith('//')) continue;
    break;
  }
  return false;
}

function linesHaveContractSurface(lines, fileText = null, rel = '') {
  for (const line of lines) {
    if (/^\s*pub(?:\s*\([^)]*\))?\s+(?:async\s+)?fn\b/.test(line) && isCommandFnLine(fileText, line)) return true;
    if (/^\s*pub\s+[A-Za-z_][A-Za-z0-9_]*\s*:/.test(line) && /^crates\/desktop\/src\/ipc\/dto(?:\.rs$|\/)/.test(rel)) return true;
  }
  // Attribute lines only: doc comments that mention `#[tauri::command]` are not surface.
  const attributes = lines.filter((line) => /^\s*#\[/.test(line)).join('\n');
  if (/#\[tauri::command/.test(attributes)) return true;
  if (/#\[specta/.test(attributes)) return true;
  if (/derive\s*\([^)]*\bType\b/.test(attributes)) return true;
  return false;
}

function stagedDiffLines(root, rel) {
  const res = git(['diff', '--cached', '--unified=0', '--no-color', '--', rel], root);
  if (res.status !== 0 || res.error) {
    throw gitFailure(`git diff --cached -- ${rel} failed`, res);
  }
  const added = [];
  const removed = [];
  for (const raw of res.stdout.split(/\r?\n/)) {
    if (raw.startsWith('+++') || raw.startsWith('---')) continue;
    if (raw.startsWith('+')) added.push(raw.slice(1));
    else if (raw.startsWith('-')) removed.push(raw.slice(1));
  }
  return { added, removed };
}

function findG14(root, entries) {
  const changed = entries.filter((entry) =>
    [entry.path, entry.oldPath].some(
      (p) => p && /^crates\/desktop\/src\/(?:ipc|commands)\//.test(p)
    )
  );
  if (changed.length === 0) return [];
  const bindingsStaged = entries.some(
    (entry) => entry.path === 'ui/src/ipc/generated/bindings.ts' && entry.status !== 'D'
  );
  if (bindingsStaged) return [];
  const findings = [];
  for (const entry of changed) {
    const file = entry.oldPath || entry.path;
    let contractChange = false;
    if (entry.status !== 'M') {
      // Added / deleted / renamed: scan the whole new and old text with the same surface rules.
      const newText = entry.status === 'D' ? null : indexContent(root, entry.path);
      const oldText = entry.status === 'A' ? null : headContent(root, entry.oldPath || entry.path);
      contractChange =
        (newText !== null && linesHaveContractSurface(newText.split(/\r?\n/), newText, entry.path)) ||
        (oldText !== null && linesHaveContractSurface(oldText.split(/\r?\n/), oldText, entry.oldPath || entry.path));
    } else {
      const { added, removed } = stagedDiffLines(root, entry.path);
      contractChange =
        linesHaveContractSurface(added, indexContent(root, entry.path), entry.path) ||
        linesHaveContractSurface(removed, headContent(root, entry.path), entry.path);
    }
    if (!contractChange) continue;
    findings.push({
      rule: 'G14',
      file,
      message:
        'desktop IPC/commands contract surface changed without a staged ui/src/ipc/generated/bindings.ts',
      fix: FIX_G14,
    });
  }
  return findings;
}

function findG15(root, entries) {
  const findings = [];
  const prefix = 'crates/storage-sqlite/migrations/';
  const headRes = git(['ls-tree', '-r', '--name-only', 'HEAD', '--', prefix], root);
  if (headRes.status !== 0 || headRes.error) {
    throw gitFailure('git ls-tree HEAD migrations failed', headRes);
  }
  const headFiles = headRes.stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.endsWith('.sql'));
  const headSet = new Set(headFiles);
  for (const entry of entries) {
    const oldPath = entry.oldPath || entry.path;
    if (!oldPath.startsWith(prefix)) continue;
    if (headSet.has(oldPath) && entry.status !== 'A') {
      const how = entry.status === 'D' ? 'deleted' : 'modified';
      findings.push({
        rule: 'G15',
        file: oldPath,
        message: `existing migration ${how}; migrations are append-only`,
        fix: FIX_G15,
      });
    }
  }
  const idxRes = git(['ls-files', '--cached', '--', prefix], root);
  if (idxRes.status !== 0 || idxRes.error) {
    throw gitFailure('git ls-files migrations failed', idxRes);
  }
  const idxFiles = idxRes.stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.endsWith('.sql'));
  const numbers = [];
  const seen = new Map();
  for (const file of idxFiles) {
    const base = file.slice(file.lastIndexOf('/') + 1);
    const match = /^(\d{4})_[A-Za-z0-9_\-]+\.sql$/.exec(base);
    if (!match) {
      if (!headSet.has(file)) {
        findings.push({
          rule: 'G15',
          file,
          message: 'new migration must be named NNNN_name.sql',
          fix: FIX_G15,
        });
      }
      continue;
    }
    const num = Number(match[1]);
    if (seen.has(num)) {
      findings.push({
        rule: 'G15',
        file,
        message: `duplicate migration number ${match[1]}`,
        fix: FIX_G15,
      });
    } else {
      seen.set(num, file);
      numbers.push(num);
    }
  }
  numbers.sort((a, b) => a - b);
  for (let i = 0; i < numbers.length; i += 1) {
    if (numbers[i] !== i + 1) {
      const expected = String(i + 1).padStart(4, '0');
      const actual = String(numbers[i]).padStart(4, '0');
      findings.push({
        rule: 'G15',
        file: seen.get(numbers[i]) || prefix,
        message: `migration numbers are not contiguous from 0001 (expected ${expected}, found ${actual})`,
        fix: FIX_G15,
      });
      break;
    }
  }
  return findings;
}

function stripTomlComment(line) {
  let out = '';
  let inQuote = false;
  let escaped = false;
  for (const ch of line) {
    if (inQuote) {
      out += ch;
      if (escaped) escaped = false;
      else if (ch === '\\') escaped = true;
      else if (ch === '"') inQuote = false;
    } else if (ch === '"') {
      inQuote = true;
      out += ch;
    } else if (ch === '#') {
      break;
    } else {
      out += ch;
    }
  }
  return out;
}

function isCargoDepSection(section) {
  return /(?:^|\.)(?:dependencies|dev-dependencies|build-dependencies)$/.test(section);
}

function parseCargoDeps(text) {
  const deps = {};
  let section = '';
  const lines = text.split(/\r?\n/);
  for (const rawLine of lines) {
    const line = stripTomlComment(rawLine);
    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed.startsWith('[') && trimmed.endsWith(']')) {
      section = trimmed.slice(1, -1).trim();
      continue;
    }
    if (!isCargoDepSection(section)) continue;
    if (/^\s/.test(line)) continue;
    const dotted = /^([A-Za-z0-9_-]+)\.workspace\s*=\s*true\b/.exec(trimmed);
    if (dotted) {
      deps[dotted[1]] = { workspace: true };
      continue;
    }
    const entry = /^([A-Za-z0-9_-]+)\s*=\s*(.*)$/.exec(trimmed);
    if (!entry) continue;
    const name = entry[1];
    const value = entry[2].trim();
    if (value.startsWith('"')) {
      const m = /^"([^"]*)"/.exec(value);
      deps[name] = { version: m ? m[1] : '', workspace: false };
      continue;
    }
    if (value.startsWith('{')) {
      const versionMatch = /version\s*=\s*"([^"]*)"/.exec(value);
      const workspace = /workspace\s*=\s*true/.test(value);
      const pathMatch = /path\s*=\s*"([^"]*)"/.exec(value);
      deps[name] = {
        version: versionMatch ? versionMatch[1] : undefined,
        workspace,
        path: pathMatch ? pathMatch[1] : undefined,
      };
      continue;
    }
    deps[name] = { version: value, workspace: false };
  }
  return deps;
}

function parsePackageDeps(text) {
  if (!text) return {};
  const parsed = JSON.parse(text);
  const deps = {};
  for (const section of [
    'dependencies',
    'devDependencies',
    'optionalDependencies',
    'peerDependencies',
  ]) {
    const group = parsed[section];
    if (!group || typeof group !== 'object' || Array.isArray(group)) continue;
    for (const name of Object.keys(group)) {
      deps[name] = { version: String(group[name]) };
    }
  }
  return deps;
}

const CARGO_EXACT_RE = /^=\s*\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$/;
const NPM_EXACT_RE = /^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.+-]+)?$/;

function normalizeVersion(version) {
  return String(version || '')
    .trim()
    .replace(/^=\s*/, '');
}

function workspaceCargoDeps(root) {
  let text = indexContent(root, 'Cargo.toml');
  if (text === null) text = headContent(root, 'Cargo.toml');
  if (text === null) {
    const p = path.join(root, 'Cargo.toml');
    text = existsSync(p) ? readFileSync(p, 'utf8') : '';
  }
  return parseCargoDeps(text);
}

function newDependencyFindings(rel, isCargo, oldText, newText, wsDeps) {
  const findings = [];
  let oldDeps;
  let newDeps;
  try {
    oldDeps = isCargo ? parseCargoDeps(oldText) : parsePackageDeps(oldText);
    newDeps = isCargo ? parseCargoDeps(newText) : parsePackageDeps(newText);
  } catch (err) {
    findings.push({
      rule: 'G16',
      file: rel,
      message: `cannot parse manifest: ${err.message}`,
      fix: FIX_G16,
    });
    return findings;
  }
  for (const name of Object.keys(newDeps)) {
    if (Object.prototype.hasOwnProperty.call(oldDeps, name)) continue;
    const spec = newDeps[name];
    let version = spec.version;
    let pinned;
    if (isCargo) {
      if (version === undefined && spec.workspace) {
        const ws = wsDeps[name];
        if (ws && ws.version !== undefined) {
          version = ws.version;
          pinned = CARGO_EXACT_RE.test(version);
        } else if (ws && ws.path) {
          version = ws.path;
          pinned = true;
        } else {
          version = 'workspace';
          pinned = false;
        }
      } else if (version === undefined || version === '') {
        if (spec.path) {
          version = spec.path;
          pinned = true;
        } else {
          version = 'unspecified';
          pinned = false;
        }
      } else {
        pinned = CARGO_EXACT_RE.test(version);
      }
    } else {
      pinned = NPM_EXACT_RE.test(version);
    }
    findings.push({
      rule: 'G16',
      file: rel,
      message: `new dependency ${name}@${normalizeVersion(version)}`,
      fix: FIX_G16,
      depName: name,
      depVersion: normalizeVersion(version),
      pinned,
    });
  }
  return findings;
}

function findG16(root, entries) {
  const findings = [];
  const wsDeps = workspaceCargoDeps(root);
  for (const entry of entries) {
    const rel = entry.path;
    const base = rel.slice(rel.lastIndexOf('/') + 1);
    const isCargo = base === 'Cargo.toml';
    const isPackage = base === 'package.json';
    if (!isCargo && !isPackage) continue;
    if (entry.status === 'D') continue;
    const oldRel = entry.oldPath || rel;
    const oldText = headContent(root, oldRel) ?? '';
    const newText = indexContent(root, rel) ?? '';
    findings.push(...newDependencyFindings(rel, isCargo, oldText, newText, wsDeps));
  }
  return findings;
}

function scanSecretsForLines(addedLines) {
  const findings = [];
  const machine = /(?:C:\\Users\\|C:\/Users\/|\/c\/Users\/)/i;
  const email = /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+/;
  const bearer = /Bearer\s+[A-Za-z0-9._~+/=-]{12,}/;
  const jwt = /eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{4,}/;
  const keyed =
    /["']?(?:access[_-]?token|refresh[_-]?token|captcha[_-]?token|device[_-]?id|accessToken|refreshToken|captchaToken)["']?\s*[:=]\s*["']([^"']{12,})["']/i;
  const placeholder = /^(?:synthetic|fake|test|dummy|placeholder|example|redacted|\$\{|<)/i;
  for (const item of addedLines) {
    const categories = new Set();
    if (machine.test(item.text)) categories.add('machine path');
    if (email.test(item.text)) categories.add('email address');
    if (bearer.test(item.text)) categories.add('bearer token');
    if (jwt.test(item.text)) categories.add('token value');
    const km = keyed.exec(item.text);
    if (km && !placeholder.test(km[1])) categories.add('token/device id value');
    for (const category of categories) {
      findings.push({
        rule: 'G17',
        file: item.file,
        message: `staged text contains ${category} at added line L${item.line}; sanitize fixtures (SEC-01)`,
        fix: FIX_G17,
        always: true,
      });
    }
  }
  return findings;
}

function stagedAddedLines(root) {
  const res = git(
    ['diff', '--cached', '--unified=0', '--no-color', '--diff-filter=ACMR'],
    root
  );
  if (res.status !== 0 || res.error) {
    throw gitFailure('git diff --cached failed', res);
  }
  const out = [];
  let currentFile = null;
  let newLine = 0;
  for (const line of res.stdout.split(/\r?\n/)) {
    if (line.startsWith('+++ b/')) {
      currentFile = line.slice(6);
      continue;
    }
    if (line.startsWith('+++ /dev/null')) {
      currentFile = null;
      continue;
    }
    if (line.startsWith('--- ') || line.startsWith('diff --git') || line.startsWith('index ')) {
      continue;
    }
    const hunk = /^@@ .* \+(\d+)/.exec(line);
    if (hunk) {
      newLine = Number(hunk[1]);
      continue;
    }
    if (!currentFile) continue;
    if (line.startsWith('+')) {
      out.push({ file: currentFile, line: newLine, text: line.slice(1) });
      newLine += 1;
    } else if (line.startsWith(' ')) {
      newLine += 1;
    }
  }
  return out;
}

function findG17(root) {
  return scanSecretsForLines(stagedAddedLines(root));
}

function findG18(entries) {
  const touched = new Set();
  for (const entry of entries) {
    touched.add(entry.path);
    if (entry.oldPath) touched.add(entry.oldPath);
  }
  const pairs = [
    ['README.md', 'README.zh-CN.md'],
    ['CHANGELOG.md', 'CHANGELOG.zh-CN.md'],
  ];
  const findings = [];
  for (const [a, b] of pairs) {
    const hasA = touched.has(a);
    const hasB = touched.has(b);
    if (hasA === hasB) continue;
    const missing = hasA ? b : a;
    const changed = hasA ? a : b;
    findings.push({
      rule: 'G18',
      file: changed,
      message: `${a} and ${b} must change together; missing ${missing}`,
      fix: FIX_G18,
    });
  }
  return findings;
}

function stableStringify(value) {
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(',')}]`;
  if (value && typeof value === 'object') {
    const keys = Object.keys(value).sort();
    return `{${keys.map((k) => `${JSON.stringify(k)}:${stableStringify(value[k])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function summarizeEntryList(items) {
  const map = new Map();
  for (const item of items) {
    let keyValue = item;
    let amount = 1;
    if (item && typeof item === 'object' && typeof item.count === 'number') {
      amount = item.count;
      const copy = { ...item };
      delete copy.count;
      keyValue = copy;
    }
    const key = stableStringify(keyValue);
    const prev = map.get(key) || { entries: 0, total: 0 };
    prev.entries += 1;
    prev.total += amount;
    map.set(key, prev);
  }
  return map;
}

// Structured entry comparison for baseline/allowlist arrays, including the
// Rust allowlist shape (rule/path/snippet/snippet_hash/category/reason/consent
// strings): an added entry, a duplicate or a changed string field is an
// unseen key and needs GATE-WAIVER; removals are shrinks.
function entryListHasIncrease(oldList, newList) {
  if (!Array.isArray(newList)) return false;
  const oldMap = summarizeEntryList(Array.isArray(oldList) ? oldList : []);
  const newMap = summarizeEntryList(newList);
  for (const [key, now] of newMap) {
    const before = oldMap.get(key) || { entries: 0, total: 0 };
    if (now.entries > before.entries || now.total > before.total) return true;
  }
  return false;
}

function isRetryInventoryPath(rel) {
  return rel === RETRY_INVENTORY_REL;
}

function inventoryEntryKey(item) {
  if (!item || typeof item !== 'object') return `raw\u0000${stableStringify(item)}`;
  return `${String(item.site ?? '')}\u0000${String(item.class ?? '')}`;
}

function inventoryEntryPlanned(item) {
  return Boolean(item && typeof item === 'object' && item.planned === true);
}

// G26-R1: retry inventory identity is site + class. Binding a planned entry
// (drop planned, set its test) or removing an entry is a tightening; a new
// site+class, a class change, a re-added planned flag, re-binding an already
// bound entry's test or a duplicate entry is an increase.
function inventoryHasIncrease(oldList, newList) {
  if (!Array.isArray(newList)) return false;
  const oldItems = Array.isArray(oldList) ? oldList : [];
  const groupByKey = (items) => {
    const map = new Map();
    for (const item of items) {
      const key = inventoryEntryKey(item);
      if (!map.has(key)) map.set(key, []);
      map.get(key).push(item);
    }
    return map;
  };
  const oldGroups = groupByKey(oldItems);
  const newGroups = groupByKey(newList);
  for (const [key, newItems] of newGroups) {
    const oldItemsForKey = oldGroups.get(key) || [];
    if (newItems.length > oldItemsForKey.length) return true;
    const used = new Set();
    for (const newItem of newItems) {
      const newTest = String(newItem && typeof newItem === 'object' ? newItem.test ?? '' : '');
      let oldIndex = oldItemsForKey.findIndex(
        (item, index) =>
          !used.has(index) &&
          String(item && typeof item === 'object' ? item.test ?? '' : '') === newTest
      );
      if (oldIndex === -1) oldIndex = oldItemsForKey.findIndex((_, index) => !used.has(index));
      if (oldIndex === -1) return true;
      used.add(oldIndex);
      const oldItem = oldItemsForKey[oldIndex];
      const oldPlanned = inventoryEntryPlanned(oldItem);
      const newPlanned = inventoryEntryPlanned(newItem);
      if (newPlanned && !oldPlanned) return true;
      const oldTest = String(oldItem && typeof oldItem === 'object' ? oldItem.test ?? '' : '');
      if (oldTest !== newTest && !oldPlanned) return true;
    }
  }
  return false;
}

function isEmptyStructured(value) {
  if (value === null || value === undefined) return true;
  if (typeof value === 'string') return value.length === 0;
  if (Array.isArray(value)) return value.length === 0;
  if (typeof value === 'object') return Object.keys(value).length === 0;
  return false;
}

function structuredHasIncrease(oldVal, newVal) {
  if (Array.isArray(newVal)) {
    return entryListHasIncrease(Array.isArray(oldVal) ? oldVal : [], newVal);
  }
  if (newVal && typeof newVal === 'object') {
    if (!oldVal || typeof oldVal !== 'object' || Array.isArray(oldVal)) {
      for (const key of Object.keys(newVal)) {
        if (structuredHasIncrease(undefined, newVal[key])) return true;
      }
      return false;
    }
    for (const key of Object.keys(newVal)) {
      if (!Object.prototype.hasOwnProperty.call(oldVal, key)) {
        if (structuredHasIncrease(undefined, newVal[key])) return true;
      } else if (structuredHasIncrease(oldVal[key], newVal[key])) {
        return true;
      }
    }
    return false;
  }
  if (typeof newVal === 'number') {
    if (typeof oldVal === 'number') return newVal > oldVal;
    return newVal > 0;
  }
  if (typeof newVal === 'string') {
    if (typeof oldVal !== 'string') return newVal.length > 0;
    return newVal !== oldVal;
  }
  if (typeof newVal === 'boolean') {
    if (typeof oldVal !== 'boolean') return newVal;
    return newVal && !oldVal;
  }
  return false;
}

// eslint-gate baseline identity (UP2-04): identity is (file, ruleId, tag) where
// tag is the stable rule tag each restricted message carries, e.g. (G7) or
// (UI-R30). Legacy full-message entries map to the tag they contain so a
// baseline format migration or a message reword is not growth; real per-tag
// count increases still fail.
const ESLINT_TAG_CORE_RE = /^(?:G\d+|(?:UI|FE|CONS)-[A-Z0-9]+(?:-[A-Z0-9]+)*)$/;
const ESLINT_TAG_TOKEN_SOURCE = String.raw`\(\s*((?:G\d+|(?:UI|FE|CONS)-[A-Z0-9]+(?:-[A-Z0-9]+)*)(?:\s*\/\s*(?:G\d+|(?:UI|FE|CONS)-[A-Z0-9]+(?:-[A-Z0-9]+)*))*)\s*\)`;

function eslintEntryRaw(entry) {
  if (typeof entry === 'string') return entry;
  if (entry && typeof entry === 'object') {
    if (typeof entry.tag === 'string') return entry.tag;
    if (typeof entry.text === 'string') return entry.text;
  }
  return String(entry ?? '');
}

export function eslintMessageTags(message) {
  const out = [];
  const regex = new RegExp(ESLINT_TAG_TOKEN_SOURCE, 'g');
  let match = regex.exec(String(message ?? ''));
  while (match !== null) {
    for (const part of match[1].split('/')) {
      const tag = part.trim();
      if (ESLINT_TAG_CORE_RE.test(tag)) out.push(tag);
    }
    match = regex.exec(String(message ?? ''));
  }
  return out;
}

function pickEslintTag(tags) {
  if (tags.length === 0) return null;
  return tags.find((tag) => !/^G\d+$/.test(tag)) ?? tags[0];
}

export function eslintEntryIdentity(entry) {
  const trimmed = eslintEntryRaw(entry).trim();
  if (ESLINT_TAG_CORE_RE.test(trimmed)) return trimmed;
  const whole = /^\(\s*([^()]+)\s*\)$/.exec(trimmed);
  if (whole) {
    const parts = whole[1]
      .split('/')
      .map((part) => part.trim())
      .filter(Boolean);
    if (parts.length > 0 && parts.every((part) => ESLINT_TAG_CORE_RE.test(part))) {
      return pickEslintTag(parts);
    }
  }
  const tags = eslintMessageTags(trimmed);
  if (tags.length > 0) return pickEslintTag(tags);
  return trimmed.replace(/\s+/g, ' ').trim();
}

export function validateEslintRestrictedMessages(config) {
  const errors = [];
  const restricted = new Set([
    'no-restricted-syntax',
    'no-restricted-imports',
    'no-restricted-properties',
  ]);
  const checkMessage = (ruleName, message, where) => {
    if (typeof message !== 'string' || !message.trim()) {
      errors.push(`${ruleName}${where}: restricted rule message is missing`);
      return;
    }
    const tags = eslintMessageTags(message);
    if (tags.length !== 1) {
      errors.push(
        `${ruleName}${where}: message must carry exactly one rule tag (e.g. (G7), (UI-R30)); found ${tags.length}`
      );
    }
  };
  if (!Array.isArray(config)) return ['eslint config must be an array of flat config objects'];
  for (const entry of config) {
    const rules = entry && typeof entry === 'object' ? entry.rules : null;
    if (!rules || typeof rules !== 'object') continue;
    for (const [ruleName, ruleConf] of Object.entries(rules)) {
      if (!restricted.has(ruleName) || !Array.isArray(ruleConf)) continue;
      const options = ruleConf.slice(1);
      if (ruleName === 'no-restricted-syntax') {
        options.forEach((option, index) => {
          if (typeof option === 'string') {
            errors.push(
              `no-restricted-syntax[${index}]: restricted selector needs a message with one tag`
            );
            return;
          }
          checkMessage(ruleName, option?.message, `[${index}]`);
        });
      } else if (ruleName === 'no-restricted-imports') {
        options.forEach((option, index) => {
          if (!option || typeof option !== 'object') return;
          for (const group of ['paths', 'patterns']) {
            const list = option[group];
            if (!Array.isArray(list)) continue;
            list.forEach((item, itemIndex) => {
              const message = typeof item === 'string' ? undefined : item?.message;
              checkMessage(ruleName, message, `[${index}].${group}[${itemIndex}]`);
            });
          }
        });
      } else if (ruleName === 'no-restricted-properties') {
        options.forEach((option, index) =>
          checkMessage(ruleName, option?.message, `[${index}]`)
        );
      }
    }
  }
  return errors;
}

function eslintBaselineCounts(value) {
  let parsed = value;
  if (typeof value === 'string') {
    parsed = value.trim() ? JSON.parse(value) : {};
  }
  const counts = new Map();
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return counts;
  for (const [ruleId, byFile] of Object.entries(parsed)) {
    if (!byFile || typeof byFile !== 'object' || Array.isArray(byFile)) continue;
    for (const [file, list] of Object.entries(byFile)) {
      if (!Array.isArray(list)) continue;
      for (const item of list) {
        const identity = eslintEntryIdentity(item);
        const key = `${ruleId}\u0000${file}\u0000${identity}`;
        counts.set(key, (counts.get(key) ?? 0) + 1);
      }
    }
  }
  return counts;
}

const ESLINT_SITE_KEY_RE = /^\(\s*[^()]+\s*\)\s*site:([0-9a-f]{24})$/;

function eslintEntrySiteKey(entry) {
  const match = ESLINT_SITE_KEY_RE.exec(eslintEntryRaw(entry).trim());
  return match ? match[1] : null;
}

function eslintBaselineBuckets(value) {
  let parsed = value;
  if (typeof value === 'string') {
    parsed = value.trim() ? JSON.parse(value) : {};
  }
  const buckets = new Map();
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return buckets;
  for (const [ruleId, byFile] of Object.entries(parsed)) {
    if (!byFile || typeof byFile !== 'object' || Array.isArray(byFile)) continue;
    for (const [file, list] of Object.entries(byFile)) {
      if (!Array.isArray(list)) continue;
      const key = `${ruleId}\u0000${file}`;
      if (!buckets.has(key)) buckets.set(key, []);
      for (const item of list) {
        buckets.get(key).push({ tag: eslintEntryIdentity(item), site: eslintEntrySiteKey(item) });
      }
    }
  }
  return buckets;
}

function incrementCount(map, key) {
  map.set(key, (map.get(key) ?? 0) + 1);
}

export function eslintBaselineHasIncrease(oldValue, newValue) {
  const before = eslintBaselineCounts(oldValue);
  const now = eslintBaselineCounts(newValue);
  for (const [key, count] of now) {
    if (count > (before.get(key) ?? 0)) return true;
  }
  // G26-R3: a new site-keyed entry is growth even when the per-tag count is
  // unchanged (substitution), unless it narrows a legacy tag-only entry of the
  // same tag within the old count.
  const oldBuckets = eslintBaselineBuckets(oldValue);
  const newBuckets = eslintBaselineBuckets(newValue);
  for (const [bucket, newItems] of newBuckets) {
    // Widening a site key back to its bare tag would let the slot cover any site.
    const bare = (items) => {
      const counts = new Map();
      for (const item of items) if (item.site === null) incrementCount(counts, item.tag);
      return counts;
    };
    const bareBefore = bare(oldBuckets.get(bucket) || []);
    for (const [tag, count] of bare(newItems)) {
      if (count > (bareBefore.get(tag) ?? 0)) return true;
    }
    const oldItems = oldBuckets.get(bucket) || [];
    const oldLegacy = new Map();
    const newLegacy = new Map();
    const oldSites = new Map();
    const newSites = new Map();
    for (const item of oldItems) {
      if (item.site === null) incrementCount(oldLegacy, item.tag);
      else incrementCount(oldSites, `${item.tag}\u0000${item.site}`);
    }
    for (const item of newItems) {
      if (item.site === null) incrementCount(newLegacy, item.tag);
      else incrementCount(newSites, `${item.tag}\u0000${item.site}`);
    }
    const unseenByTag = new Map();
    for (const [tagSite, count] of newSites) {
      const extra = count - (oldSites.get(tagSite) ?? 0);
      if (extra <= 0) continue;
      const tag = tagSite.slice(0, tagSite.indexOf('\u0000'));
      unseenByTag.set(tag, (unseenByTag.get(tag) ?? 0) + extra);
    }
    for (const [tag, unseen] of unseenByTag) {
      const legacyBudget = Math.max(
        0,
        (oldLegacy.get(tag) ?? 0) - (newLegacy.get(tag) ?? 0)
      );
      if (unseen > legacyBudget) return true;
    }
  }
  return false;
}

function hasIncrease(oldText, newText, rel = '') {
  let oldJson = null;
  if (oldText) {
    try {
      oldJson = JSON.parse(oldText);
    } catch (err) {
      throw new Error(`old baseline is not valid JSON: ${err.message}`);
    }
  }
  const newJson = JSON.parse(newText);
  if (Array.isArray(newJson)) {
    return isRetryInventoryPath(rel)
      ? inventoryHasIncrease(oldJson, newJson)
      : entryListHasIncrease(oldJson, newJson);
  }
  if (newJson && typeof newJson === 'object') return structuredHasIncrease(oldJson, newJson);
  if (typeof newJson === 'number') {
    return oldJson === null ? newJson > 0 : newJson > oldJson;
  }
  if (typeof newJson === 'string') return newJson.length > 0;
  return false;
}

function isGuardedBaselinePath(rel) {
  if (rel === BACKEND_BASELINE_REL || rel === UI_BASELINE_REL) return true;
  if (isRetryInventoryPath(rel)) return true;
  if (/^crates\/desktop\/tests\/[^/]*allowlist[^/]*\.json$/.test(rel)) return true;
  if (/^ui\/tests\/unit\/guards\/.*\.json$/.test(rel)) return true;
  if (rel === 'tools/guards/reuse-catalog.json') return false;
  const base = rel.slice(rel.lastIndexOf('/') + 1);
  if (/\.json$/i.test(base) && /(?:baseline|allowlist|inventory|waiver)/i.test(base)) return true;
  return false;
}

// UI allowlists split per folder (UIF Phase 2): ui/tests/unit/guards/allowlists/<rule>/<folder>.json.
// The guarded quantity is the rule's union, compared with the rule's previous union (or the
// pre-split root file ui/tests/unit/guards/<rule>-*.json), with renamed source paths mapped.
const UI_ALLOWLIST_DIR_RE = /^ui\/tests\/unit\/guards\/allowlists\/([^/]+)\/[^/]+\.json$/;

function gitLines(root, args, what) {
  const res = git(args, root);
  if (res.status !== 0 || res.error) throw gitFailure(what, res);
  return res.stdout.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
}

function parseAllowlistItems(text) {
  if (!text) return [];
  const value = JSON.parse(text);
  if (Array.isArray(value)) return value;
  if (value && typeof value === 'object') {
    return Object.values(value).flatMap((inner) => (Array.isArray(inner) ? inner : []));
  }
  return [];
}

function stagedRenameMap(root) {
  const map = new Map();
  for (const line of gitLines(root, ['diff', '--cached', '-M', '--name-status'], 'git diff --cached -M failed')) {
    const [status, from, to] = line.split('\t');
    if (status && status.startsWith('R') && from && to) map.set(from, to);
  }
  return map;
}

// Not part of an entry's identity: prose, `via` (checked against code by the
// rule's guard) and the source snippet — an allowlisted line edited in place
// keeps its slot; a second entry for the same file still counts (per-file
// ratchet, as G0).
const UI_ALLOWLIST_NON_IDENTITY_FIELDS = ['reason', 'ruling', 'via', 'snippet'];

function stripUiAllowlistProse(item) {
  if (!item || typeof item !== 'object' || Array.isArray(item)) return item;
  const copy = { ...item };
  for (const field of UI_ALLOWLIST_NON_IDENTITY_FIELDS) delete copy[field];
  return copy;
}

function remapAllowlistItem(item, renames) {
  if (!item || typeof item !== 'object') return item;
  const copy = { ...item };
  for (const key of ['file', 'path']) {
    const value = copy[key];
    if (typeof value !== 'string') continue;
    for (const prefix of ['', 'ui/src/', 'ui/']) {
      const target = renames.get(prefix + value);
      if (target && target.startsWith(prefix)) {
        copy[key] = target.slice(prefix.length);
        break;
      }
    }
  }
  return copy;
}

function findUiAllowlistGroupIncreases(root, entries) {
  const rules = new Set();
  for (const entry of entries) {
    const match = UI_ALLOWLIST_DIR_RE.exec(entry.path) || (entry.oldPath && UI_ALLOWLIST_DIR_RE.exec(entry.oldPath));
    if (match) rules.add(match[1]);
  }
  if (rules.size === 0) return [];
  const renames = stagedRenameMap(root);
  const increases = [];
  for (const rule of rules) {
    const dir = `ui/tests/unit/guards/allowlists/${rule}`;
    const newItems = gitLines(root, ['ls-files', '--', dir], 'git ls-files failed')
      .flatMap((rel) => parseAllowlistItems(indexContent(root, rel)));
    let oldFiles = gitLines(root, ['ls-tree', '-r', '--name-only', 'HEAD', '--', dir], 'git ls-tree HEAD failed');
    if (oldFiles.length === 0) {
      oldFiles = gitLines(root, ['ls-tree', '--name-only', 'HEAD', '--', 'ui/tests/unit/guards/'], 'git ls-tree HEAD failed')
        .filter((rel) => rel.startsWith(`ui/tests/unit/guards/${rule}-`) && rel.endsWith('.json'));
    }
    const oldItems = oldFiles
      .flatMap((rel) => parseAllowlistItems(headContent(root, rel)))
      .map((item) => remapAllowlistItem(item, renames));
    // Growth = a new identity or a higher count (see UI_ALLOWLIST_NON_IDENTITY_FIELDS).
    const identity = (item) => stripUiAllowlistProse(item);
    if (entryListHasIncrease(oldItems.map(identity), newItems.map(identity))) increases.push(dir);
  }
  return increases;
}

// Baselines keyed by repo path (e.g. ui-baseline.json): staged file renames move their
// keys, so the old baseline is compared under the new names (CPD-MOVE family).
function remapBaselineKeys(value, renames) {
  if (Array.isArray(value)) return value.map((item) => remapBaselineKeys(item, renames));
  if (value && typeof value === 'object') {
    const out = {};
    for (const [key, inner] of Object.entries(value)) {
      out[renames.get(key) ?? key] = remapBaselineKeys(inner, renames);
    }
    return out;
  }
  return value;
}

const UX01_REGISTER_REL = 'ui/tests/unit/guards/ux01-confirm-register.ts';
const BACKEND_FOUNDATION_REL = 'crates/desktop/tests/backend_foundation.rs';

function countUx01RegisterKinds(text) {
  if (!text) return { showsAnswer: 0, toRepair: 0 };
  const showsAnswer = (text.match(/\bkind\s*:\s*["']shows-answer["']/g) ?? []).length;
  const toRepair = (text.match(/\bkind\s*:\s*["']to-repair["']/g) ?? []).length;
  return { showsAnswer, toRepair };
}

function parseSyncCommandList(text, constName = 'SYNC_MEMORY_COMMANDS') {
  if (!text) return [];
  const re = new RegExp(`const\\s+${constName}\\s*:\\s*&\\[&str\\]\\s*=\\s*&\\[([\\s\\S]*?)\\];`);
  const match = re.exec(text);
  if (!match) return [];
  return [...match[1].matchAll(/"([A-Za-z0-9_]+)"/g)].map((m) => m[1]).sort();
}

function stripRustCommentsAndStrings(content) {
  let out = '';
  let i = 0;
  while (i < content.length) {
    const skipped = skipRustCommentOrString(content, i);
    if (skipped > i) {
      out += blankSpan(content.slice(i, skipped));
      i = skipped;
      continue;
    }
    out += content[i];
    i += 1;
  }
  return out;
}

function isTauriCommandAttr(inner) {
  return /^(?:tauri::)?command(?:\s*\(|$)/.test(inner.trim());
}

function findSyncCommandViolations(content, allowedNames) {
  const production = stripRustCommentsAndStrings(stripCfgTestSpans(content));
  const violations = [];
  let i = 0;
  while (i < production.length) {
    if (production[i] === '#' && production[i + 1] !== '!') {
      const attrEnd = matchAttributeEnd(production, i);
      if (attrEnd === -1) {
        i += 1;
        continue;
      }
      const inner = production
        .slice(i, attrEnd)
        .replace(/^#\s*\[/, '')
        .replace(/\]$/, '');
      if (isTauriCommandAttr(inner)) {
        let j = attrEnd;
        while (j < production.length) {
          if (/\s/.test(production[j])) {
            j += 1;
            continue;
          }
          if (production[j] === '#' && production[j + 1] !== '!') {
            const nextEnd = matchAttributeEnd(production, j);
            if (nextEnd !== -1) {
              j = nextEnd;
              continue;
            }
          }
          break;
        }
        const sigMatch = /^(?:pub(?:\s*\([^)]*\))?\s+)?(?:(async)\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/.exec(
          production.slice(j)
        );
        if (sigMatch && !sigMatch[1] && !allowedNames.has(sigMatch[2])) {
          violations.push(sigMatch[2]);
        }
        i = j;
        continue;
      }
      i = attrEnd;
      continue;
    }
    i += 1;
  }
  return violations;
}

function findUx01SyncCommandViolations(root, entries) {
  const rustEntries = entries.filter(
    (entry) => entry.status !== 'D' && /^crates\/desktop\/src\/.*\.rs$/.test(entry.path)
  );
  if (rustEntries.length === 0) return [];
  const backendText =
    indexContent(root, BACKEND_FOUNDATION_REL) ?? headContent(root, BACKEND_FOUNDATION_REL) ?? '';
  const allowedNames = new Set([
    ...parseSyncCommandList(backendText, 'SYNC_MEMORY_COMMANDS'),
    ...parseSyncCommandList(backendText, 'SYNC_DUPLICATES_PENDING_ASYNC'),
  ]);
  const findings = [];
  for (const entry of rustEntries) {
    const content = indexContent(root, entry.path);
    if (!content) continue;
    for (const name of findSyncCommandViolations(content, allowedNames)) {
      findings.push({
        rule: 'LC-126',
        file: entry.path,
        message: `synchronous command "${name}" is not in SYNC_MEMORY_COMMANDS or SYNC_DUPLICATES_PENDING_ASYNC`,
        fix: 'make the command async and use run_blocking/timed_command',
        always: true,
        waivable: false,
        category: 'lc126-sync-command',
      });
    }
  }
  return findings;
}

function findUx01ToRepairIncreases(root, entries) {
  const touched = entries.some((entry) => entry.path === UX01_REGISTER_REL);
  if (!touched) return [];
  const oldText = headContent(root, UX01_REGISTER_REL);
  // The commit that brings the register sets its counts; a removed register fails its own guard.
  if (!oldText) return [];
  const oldCounts = countUx01RegisterKinds(oldText);
  const newCounts = countUx01RegisterKinds(indexContent(root, UX01_REGISTER_REL));
  if (newCounts.toRepair > oldCounts.toRepair) {
    return [{
      rule: 'LC-126',
      file: UX01_REGISTER_REL,
      message: `to-repair count increased ${oldCounts.toRepair} → ${newCounts.toRepair}; to-repair may never grow`,
      fix: 'close the surface in the same frame and register it as steps-aside with a G3 test',
      always: true,
      waivable: false,
      category: 'ux01-to-repair',
    }];
  }
  return [];
}

function findBaselineIncreases(root, entries) {
  const increases = findUiAllowlistGroupIncreases(root, entries);
  const renames = entries.some((entry) => isGuardedBaselinePath(entry.path))
    ? stagedRenameMap(root)
    : new Map();
  for (const entry of entries) {
    const rel = entry.path;
    if (UI_ALLOWLIST_DIR_RE.test(rel)) continue;
    if (rel === UX01_REGISTER_REL && entry.status !== 'D') {
      const oldText = headContent(root, entry.oldPath || rel);
      if (!oldText) continue;
      const oldCounts = countUx01RegisterKinds(oldText);
      const newCounts = countUx01RegisterKinds(indexContent(root, rel));
      if (newCounts.showsAnswer > oldCounts.showsAnswer) increases.push(`${rel}#shows-answer`);
      continue;
    }
    if (rel === BACKEND_FOUNDATION_REL && entry.status !== 'D') {
      const oldText = headContent(root, entry.oldPath || rel);
      const newText = indexContent(root, rel);
      for (const constName of ['SYNC_MEMORY_COMMANDS', 'SYNC_DUPLICATES_PENDING_ASYNC']) {
        if (oldText?.includes(`const ${constName}`) && entryListHasIncrease(parseSyncCommandList(oldText, constName), parseSyncCommandList(newText, constName))) {
          increases.push(`${rel}#${constName}`);
        }
      }
      continue;
    }
    if (!isGuardedBaselinePath(rel)) continue;
    if (entry.status === 'D') continue;
    const oldText = headContent(root, entry.oldPath || rel);
    const newText = indexContent(root, rel);
    if (rel === 'tools/guards/cpd-baseline.json') {
      // CPD-MOVE: clone keys/line ranges are refreshed on moves and edits; only the pair count is guarded.
      const pairs = (text) => (text ? JSON.parse(text).clones?.length ?? 0 : 0);
      if (pairs(newText) > pairs(oldText)) increases.push(rel);
      continue;
    }
    const comparableOld =
      oldText && renames.size > 0
        ? JSON.stringify(remapBaselineKeys(JSON.parse(oldText), renames))
        : oldText;
    if (rel === 'tools/guards/eslint-baseline.json') {
      if (eslintBaselineHasIncrease(comparableOld, newText)) increases.push(rel);
      continue;
    }
    if (hasIncrease(comparableOld, newText, rel)) increases.push(rel);
  }
  return increases;
}

function collectStagedFindings(root, entries) {
  const staged = evaluateStagedWorkspace(root);
  const findings = [];
  for (const fail of staged.fails) {
    findings.push({
      rule: fail.rule,
      file: fail.file,
      message: `baseline ${fail.base} → now ${fail.now}`,
      lines: fail.lines,
      fix: fail.fix,
      waivable: true,
      category: 'baseline',
    });
  }
  for (const shrink of staged.shrinks) {
    findings.push({
      rule: shrink.rule,
      file: shrink.file,
      message: `baseline ${shrink.base} → now ${shrink.now} is stale; shrink it in this commit`,
      fix: SHRINK_FIX,
      waivable: false,
      category: 'baseline-stale',
    });
  }
  findings.push(...scanTestWeakening(root, entries));
  findings.push(...findUx01ToRepairIncreases(root, entries));
  findings.push(...findUx01SyncCommandViolations(root, entries));
  findings.push(...findG14(root, entries));
  findings.push(...findG15(root, entries));
  findings.push(...findG17(root));
  findings.push(...findG18(entries));
  return {
    findings,
    shrinks: staged.shrinks,
    summaries: staged.summaries,
  };
}

function hookSummaryLines(findings) {
  const ruleIds = ['G13', 'G14', 'G15', 'G16', 'G17', 'G18', 'WAIVER'];
  const lines = [];
  for (const ruleId of ruleIds) {
    const count = findings.filter((finding) => finding.rule === ruleId).length;
    if (ruleId === 'WAIVER') {
      if (count > 0) lines.push(`GATE SUMMARY ${ruleId}: findings ${count}`);
    } else {
      lines.push(`GATE SUMMARY ${ruleId}: findings ${count}`);
    }
  }
  return lines;
}

function runHookPreCommit(root) {
  const branch = currentBranch(root);
  const protectedBranch = isProtectedBranch(branch);
  const entries = getStagedEntries(root);
  const collected = collectStagedFindings(root, entries);
  const findings = collected.findings;
  for (const shrink of collected.shrinks) console.log(formatShrink(shrink));
  for (const summary of collected.summaries) console.log(summary);
  for (const summary of hookSummaryLines(findings)) console.log(summary);
  const always = findings.filter((finding) => finding.always);
  if (always.length > 0) {
    for (const finding of findings) console.log(formatFinding(finding, 'GATE FAIL'));
    return 1;
  }
  if (protectedBranch) {
    const hard = findings.filter((finding) => !finding.waivable);
    if (hard.length > 0) {
      for (const finding of findings) console.log(formatFinding(finding, 'GATE FAIL'));
      return 1;
    }
    for (const finding of findings) console.log(formatFinding(finding, 'GATE WARN'));
    return 0;
  }
  for (const finding of findings) console.log(formatFinding(finding, 'GATE WARN'));
  if (findings.length > 0) {
    console.log(
      'GATE NOTE: lane pre-commit reports WARN; commit-msg enforces FAIL unless subject starts wip('
    );
  }
  return 0;
}

function runHookCommitMsg(root, msgFile) {
  if (!msgFile) throw new Error('commit-msg hook requires the commit message file path');
  const message = readFileSync(msgFile, 'utf8');
  const firstLine = message.split(/\r?\n/).find((line) => !line.startsWith('#')) || '';
  const subject = firstLine.trim();
  const branch = currentBranch(root);
  const protectedBranch = isProtectedBranch(branch);
  const warnMode = !protectedBranch && /^wip\(/.test(subject);
  const waiver = parseGateWaiver(message);
  const depWaivers = parseDepWaivers(message);
  const entries = getStagedEntries(root);
  const collected = collectStagedFindings(root, entries);
  const depFindings = findG16(root, entries);
  const increases = findBaselineIncreases(root, entries);
  const finalFindings = [];
  let waivedCount = 0;
  for (const finding of collected.findings) {
    if (finding.always) {
      finalFindings.push(finding);
    } else if (finding.waivable) {
      if (waiver) waivedCount += 1;
      else finalFindings.push(finding);
    } else {
      finalFindings.push(finding);
    }
  }
  for (const rel of increases) {
    if (waiver) {
      waivedCount += 1;
    } else {
      finalFindings.push({
        rule: 'WAIVER',
        file: rel,
        message: 'guarded baseline increase without GATE-WAIVER',
        fix: FIX_WAIVER,
      });
    }
  }
  for (const dep of depFindings) {
    if (dep.depName === undefined) {
      finalFindings.push(dep);
      continue;
    }
    if (!dep.pinned) {
      finalFindings.push({
        ...dep,
        message: `new dependency ${dep.depName}@${dep.depVersion} is not exact-pinned; needs an exact pin and DEP-WAIVER`,
      });
      continue;
    }
    const accepted = depWaivers.some(
      (w) => w.name === dep.depName && normalizeVersion(w.version) === dep.depVersion
    );
    if (!accepted) {
      finalFindings.push({
        ...dep,
        message: `new dependency ${dep.depName}@${dep.depVersion} needs DEP-WAIVER: ${dep.depName}@${dep.depVersion} <reason>`,
      });
    }
  }
  for (const shrink of collected.shrinks) console.log(formatShrink(shrink));
  if (waivedCount > 0) console.log(`GATE WAIVER accepted (${waivedCount} finding(s))`);
  for (const finding of finalFindings) {
    const prefix = warnMode && !finding.always ? 'GATE WARN' : 'GATE FAIL';
    console.log(formatFinding(finding, prefix));
  }
  for (const summary of collected.summaries) console.log(summary);
  for (const summary of hookSummaryLines(finalFindings)) console.log(summary);
  if (finalFindings.length > 0) {
    if (warnMode && !finalFindings.some((finding) => finding.always)) {
      console.log('GATE WARN: wip( snapshot on lane branch; failing checks downgraded to warnings');
      return 0;
    }
    return 1;
  }
  console.log('GATE OK');
  return 0;
}

function runHookPreMergeCommit(root) {
  return runCheck(root, { staged: false, warn: false });
}

function main() {
  const flags = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());
  if (flags.hook) {
    if (flags.hook === 'pre-commit') process.exitCode = runHookPreCommit(root);
    else if (flags.hook === 'commit-msg') process.exitCode = runHookCommitMsg(root, flags.hookArg);
    else if (flags.hook === 'pre-merge-commit') process.exitCode = runHookPreMergeCommit(root);
    else {
      console.error(`Unknown hook: ${flags.hook}`);
      process.exitCode = 2;
    }
    return;
  }
  if (flags.writeBaseline || flags.shrink) {
    process.exitCode = runWriteBaseline(root, flags);
    return;
  }
  process.exitCode = runCheck(root, flags);
}

const isDirect =
  process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url;
if (isDirect) {
  try {
    main();
  } catch (err) {
    console.error(`GATE FAIL: ${err.message}\n  fix: ${FIX_G19}`);
    process.exitCode = 1;
  }
}

export {
  BACKEND_RULES,
  UI_RULES,
  scanTree,
  scanUiTree,
  scanWorkspace,
  loadBackendBaseline,
  loadUiBaseline,
  isProtectedBranch,
  testMetrics,
  testWeakeningFindings,
  isUiTestPath,
  isRustSourcePath,
  isDedicatedRustTestPath,
  rustNewlyIgnoredExistingTests,
  scanSecretsForLines,
  newDependencyFindings,
  parseCargoDeps,
  parsePackageDeps,
  hasIncrease,
  entryListHasIncrease,
  inventoryHasIncrease,
  structuredHasIncrease,
  isGuardedBaselinePath,
  UI_ALLOWLIST_DIR_RE,
  parseAllowlistItems,
  stripUiAllowlistProse,
  remapAllowlistItem,
  countUx01RegisterKinds,
  parseSyncCommandList,
  findSyncCommandViolations,
  FIX_G13,
  FIX_G16,
  FIX_G17,
  FIX_WAIVER,
};



