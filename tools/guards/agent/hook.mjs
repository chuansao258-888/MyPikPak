#!/usr/bin/env node
import { readFileSync, realpathSync } from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const BLOCK = {
  noVerify: 'blocked: git --no-verify / -n is not allowed',
  hooks: 'blocked: modifying git hooks is not allowed',
  config: 'blocked: modifying git config / core.hooksPath is not allowed',
  coreHooks: 'blocked: modifying core.hooksPath is not allowed',
  husky: 'blocked: disabling hooks via HUSKY=0 is not allowed',
  skipGate: 'blocked: release -SkipGate is not allowed',
  agentConfig: 'blocked: modifying agent hook config is not allowed',
};

const AGENT_DIRS = new Set(['.claude', '.qwen', '.qoder', '.gemini', '.codex', '.grok', '.agents', '.zcode', '.agent-workflow']);
const AGENT_CONFIG_NAMES = new Set(['settings.json', 'settings.local.json', 'hooks.json', 'hooks.toml', 'config.toml', 'config.json', 'settings.toml']);
const PATH_KEYS = new Set(['file_path', 'path', 'filePath', 'target_file']);
const ESCAPABLE = new Set([' ', '\t', '\n', '\r', '"', "'", '`', '$', ';', '&', '|', '<', '>', '(', ')', '{', '}', '[', ']', '*', '?', '~', '!', '#', '-']);

function cleanGitEnv() {
  const env = { ...process.env };
  for (const key of Object.keys(env)) if (/^GIT_/i.test(key)) delete env[key];
  return env;
}

function runGit(args, cwd) {
  return spawnSync('git', args, { cwd, encoding: 'utf8', env: cleanGitEnv(), windowsHide: true });
}

// Expand Windows 8.3 short names (RUNNER~1 style segments) and links on the nearest existing
// ancestor, so a short-name cwd and git's long-name output compare equal (fail closed).
function canonicalPath(p) {
  let head = path.resolve(p);
  const tail = [];
  for (;;) {
    try {
      return path.join(realpathSync.native(head), ...tail);
    } catch {
      const parent = path.dirname(head);
      if (parent === head) return path.resolve(p);
      tail.unshift(path.basename(head));
      head = parent;
    }
  }
}

function buildContext(input) {
  const ti = input && typeof input.tool_input === 'object' && input.tool_input ? input.tool_input : {};
  const cwd = canonicalPath(String(input?.cwd || ti.workdir || input?.workdir || process.cwd()));
  let root = cwd;
  let gitDir = path.join(root, '.git');
  let commonDir = gitDir;
  let gitHooks = path.join(gitDir, 'hooks');
  const top = runGit(['-C', cwd, 'rev-parse', '--show-toplevel'], cwd);
  if (top.status === 0) {
    const line = String(top.stdout || '').trim().split(/\r?\n/)[0];
    if (line) root = path.resolve(cwd, line);
    const res = runGit(['-C', root, 'rev-parse', '--git-dir', '--git-common-dir', '--git-path', 'hooks'], root);
    if (res.status === 0) {
      const lines = String(res.stdout || '').split(/\r?\n/).map((s) => s.trim());
      if (lines.length >= 3) {
        gitDir = path.resolve(root, lines[0] || '.git');
        commonDir = path.resolve(root, lines[1] || '.git');
        gitHooks = path.resolve(root, lines[2] || path.join('.git', 'hooks'));
      }
    }
  }
  const hooksDirs = new Set([
    path.join(root, '.git', 'hooks'),
    gitHooks,
    path.join(gitDir, 'hooks'),
    path.join(commonDir, 'hooks'),
  ].map((p) => path.resolve(p)));
  const cfg = runGit(['-C', root, 'config', '--get', 'core.hooksPath'], root);
  if (cfg.status === 0) {
    let hp = String(cfg.stdout || '').trim();
    if (hp) {
      if (hp === '~' || hp.startsWith('~/') || hp.startsWith('~\\')) hp = path.join(homedir(), hp.slice(1));
      hooksDirs.add(path.resolve(root, hp));
    }
  }
  const gitConfigFiles = new Set([
    path.join(root, '.git', 'config'),
    path.join(gitDir, 'config'),
    path.join(commonDir, 'config'),
  ].map((p) => path.resolve(p)));
  return { cwd, root, gitDir, commonDir, hooksDirs, gitConfigFiles };
}

function keyOf(p) {
  const n = canonicalPath(p);
  return process.platform === 'win32' ? n.toLowerCase() : n;
}

function isWithin(child, parent) {
  const c = keyOf(child);
  const p = keyOf(parent);
  if (c === p) return true;
  const rel = path.relative(p, c);
  return Boolean(rel) && rel !== '..' && !rel.startsWith('..' + path.sep) && !path.isAbsolute(rel);
}

function isHooksPathAbs(abs, ctx) {
  for (const h of ctx.hooksDirs) if (isWithin(abs, h)) return true;
  const f = abs.replace(/\\/g, '/');
  return /(^|\/)\.git\/(?:(?:modules|worktrees)\/[^/]+\/)?hooks(\/|$)/i.test(f);
}

function isAgentHookConfigAbs(abs) {
  if (/(?:^|[\\/])\.local[\\/]tools[\\/]guards(?:[\\/]|$)/i.test(abs)) return true;
  const segs = abs.replace(/\\/g, '/').toLowerCase().split('/').filter(Boolean);
  for (let i = 0; i < segs.length; i++) {
    if (!AGENT_DIRS.has(segs[i])) continue;
    const rest = segs.slice(i + 1);
    if (!rest.length) continue;
    if (rest.includes('hooks') || AGENT_CONFIG_NAMES.has(rest[rest.length - 1])) return true;
  }
  return false;
}

function protectedTargetReason(abs, ctx) {
  if (isHooksPathAbs(abs, ctx)) return BLOCK.hooks;
  for (const f of ctx.gitConfigFiles) if (keyOf(abs) === keyOf(f)) return BLOCK.config;
  if (isAgentHookConfigAbs(abs)) return BLOCK.agentConfig;
  return null;
}

function expandHome(p) {
  if (p === '~') return homedir();
  if (p.startsWith('~/') || p.startsWith('~\\')) return path.join(homedir(), p.slice(2));
  return p;
}

function pathCandidates(word, ctx, baseMode = 'both') {
  let raw = String(word).trim();
  if (!raw) return [];
  raw = expandHome(raw);
  const out = [];
  if (path.isAbsolute(raw)) out.push(path.resolve(raw));
  else if (baseMode === 'root') out.push(path.resolve(ctx.root, raw));
  else if (baseMode === 'cwd') out.push(path.resolve(ctx.cwd, raw));
  else {
    out.push(path.resolve(ctx.cwd, raw));
    const r = path.resolve(ctx.root, raw);
    if (keyOf(r) !== keyOf(out[0])) out.push(r);
  }
  return out;
}

function protectedWordReason(word, ctx, baseMode = 'both') {
  if (!word) return null;
  let w = String(word).trim();
  if (!w || w === '-' || w === '--') return null;
  const named = w.match(/^-(?:Path|LiteralPath|Destination|File|FilePath):(.+)$/i);
  if (named) w = named[1];
  if (!w || w.startsWith('-')) return null;
  for (const candidate of pathCandidates(w, ctx, baseMode)) {
    const reason = protectedTargetReason(candidate, ctx);
    if (reason) return reason;
  }
  return null;
}

function readParen(input, open) {
  let depth = 1;
  let i = open + 1;
  let quote = '';
  while (i < input.length && depth > 0) {
    const c = input[i];
    if (quote) {
      if (c === '\\' && quote === '"' && i + 1 < input.length) { i += 2; continue; }
      if (c === quote) quote = '';
      i++;
      continue;
    }
    if (c === "'" || c === '"') { quote = c; i++; continue; }
    if (c === '\\' && i + 1 < input.length) { i += 2; continue; }
    if (c === '(') depth++;
    else if (c === ')') depth--;
    i++;
  }
  return { inner: input.slice(open + 1, depth === 0 ? i - 1 : i), end: i };
}

function tokenizeShell(input) {
  const segments = [];
  const nested = [];
  let words = [];
  let redirs = [];
  let token = '';
  let hasToken = false;
  let expectingRedir = false;
  let redirOp = null;
  let pendingHeredocs = [];
  let i = 0;
  const n = input.length;

  function append(c) { token += c; hasToken = true; }

  function flushToken() {
    if (!hasToken) return;
    if (expectingRedir) {
      if (redirOp) redirs.push({ op: redirOp, target: token });
      if (redirOp && redirOp.startsWith('<<') && redirOp !== '<<<') {
        pendingHeredocs.push({ delim: token, strip: redirOp === '<<-' });
      }
      expectingRedir = false;
      redirOp = null;
    } else {
      words.push(token);
    }
    token = '';
    hasToken = false;
  }

  function flushSegment() {
    if (expectingRedir && !hasToken) { expectingRedir = false; redirOp = null; }
    flushToken();
    if (words.length || redirs.length) {
      segments.push({ words, redirs });
      words = [];
      redirs = [];
    }
  }

  function skipHeredocs() {
    for (const h of pendingHeredocs) {
      while (i < n) {
        const nl = input.indexOf('\n', i);
        const end = nl === -1 ? n : nl;
        let line = input.slice(i, end);
        if (h.strip) line = line.replace(/^\t+/, '');
        i = nl === -1 ? n : nl + 1;
        if (line === h.delim) break;
      }
    }
    pendingHeredocs = [];
  }

  function beginRedir(op) {
    if (hasToken) {
      if (/^\d+$/.test(token)) { token = ''; hasToken = false; }
      else flushToken();
    }
    redirOp = op;
    expectingRedir = true;
    i += op.length;
  }

  while (i < n) {
    const c = input[i];
    if (c === '\\' && input[i + 1] === '\n') { i += 2; continue; }
    if (c === ' ' || c === '\t' || c === '\r') { flushToken(); i++; continue; }
    if (c === '\n') {
      flushSegment();
      i++;
      if (pendingHeredocs.length) skipHeredocs();
      continue;
    }
    if (c === '#' && !hasToken) {
      while (i < n && input[i] !== '\n') i++;
      continue;
    }
    if (c === ';') { flushSegment(); i++; continue; }
    if (c === '&') {
      if (input[i + 1] === '&') { flushSegment(); i += 2; continue; }
      if (input[i + 1] === '>') {
        const op = input[i + 2] === '>' ? '&>>' : '&>';
        beginRedir(op);
        continue;
      }
      flushSegment();
      i++;
      continue;
    }
    if (c === '|') {
      flushSegment();
      i += input[i + 1] === '|' || input[i + 1] === '&' ? 2 : 1;
      continue;
    }
    if (c === '(' && !hasToken) { flushSegment(); i++; continue; }
    if (c === ')' && !hasToken) { flushSegment(); i++; continue; }
    if ((c === '{' || c === '}') && !hasToken) { flushSegment(); i++; continue; }
    if (c === '>' || c === '<') {
      let op = c;
      if (input[i + 1] === c) op = c === '>' ? '>>' : (input[i + 2] === '-' ? '<<-' : '<<');
      else if (input[i + 1] === '|' || input[i + 1] === '&') op += input[i + 1];
      if (c === '<' && op === '<<' && input[i + 2] === '<') op = '<<<';
      beginRedir(op);
      continue;
    }
    if (c === "'") {
      i++;
      hasToken = true;
      while (i < n && input[i] !== "'") { append(input[i]); i++; }
      if (i < n) i++;
      continue;
    }
    if (c === '"') {
      i++;
      hasToken = true;
      while (i < n && input[i] !== '"') {
        const ch = input[i];
        if (ch === '\\') {
          const nx = input[i + 1];
          if (nx === undefined) { append('\\'); i++; }
          else if (nx === '\n') i += 2;
          else if ('"$`\\'.includes(nx)) { append(nx); i += 2; }
          else { append('\\'); i++; }
          continue;
        }
        if (ch === '$' && input[i + 1] === '(') {
          const r = readParen(input, i + 1);
          nested.push(r.inner);
          i = r.end;
          continue;
        }
        if (ch === '`' && input[i + 1] !== undefined) {
          const nx = input[i + 1];
          if (nx === '"' || nx === '`' || ESCAPABLE.has(nx)) { append(nx); i += 2; continue; }
        }
        append(ch);
        i++;
      }
      if (i < n) i++;
      continue;
    }
    if (c === '$' && input[i + 1] === '(') {
      if (input[i + 2] === '(') {
        let depth = 1;
        i += 3;
        while (i < n && depth > 0) {
          if (input[i] === '(') depth++;
          else if (input[i] === ')') depth--;
          i++;
        }
        continue;
      }
      const r = readParen(input, i + 1);
      nested.push(r.inner);
      i = r.end;
      continue;
    }
    if (c === '`') {
      let j = i + 1;
      while (j < n && input[j] !== '`') {
        if (input[j] === '\\') j++;
        j++;
      }
      if (j < n) {
        nested.push(input.slice(i + 1, j));
        i = j + 1;
        continue;
      }
      if (i + 1 < n) { append(input[i + 1]); i += 2; }
      else { append('`'); i++; }
      continue;
    }
    if (c === '\\') {
      const nx = input[i + 1];
      if (nx === undefined) { append('\\'); i++; continue; }
      if (ESCAPABLE.has(nx)) { append(nx); i += 2; continue; }
      append('\\');
      i++;
      continue;
    }
    append(c);
    i++;
  }
  flushSegment();
  return { segments, nested };
}

function baseCmd(word) {
  return path.basename(String(word || '').replace(/\\/g, '/')).toLowerCase().replace(/\.exe$/, '');
}

function isGitCmd(word) {
  return baseCmd(word) === 'git';
}

function checkHuskyValue(val) {
  return String(val).trim().replace(/^['"]|['"]$/g, '') === '0';
}

function envAssignmentReason(name, val) {
  const n = String(name).toUpperCase();
  const v = String(val);
  if (n === 'HUSKY' && checkHuskyValue(v)) return BLOCK.husky;
  if (/^GIT_CONFIG_KEY_\d+$/.test(n) && v.trim().replace(/^['"]|['"]$/g, '').toLowerCase() === 'core.hookspath') return BLOCK.coreHooks;
  if (n === 'GIT_CONFIG_PARAMETERS' && /core\.hookspath/i.test(v)) return BLOCK.coreHooks;
  return null;
}

function checkAssignmentToken(tok) {
  const m = String(tok).match(/^([A-Za-z_][A-Za-z0-9_]*)=(.*)$/s);
  if (!m) {
    const pm = String(tok).match(/^\$env:([A-Za-z_][A-Za-z0-9_]*)=(.*)$/i);
    if (!pm) return null;
    return envAssignmentReason(pm[1], pm[2]);
  }
  return envAssignmentReason(m[1], m[2]);
}

function consumeEnvPrefix(arr) {
  let i = 0;
  while (i < arr.length) {
    const w = arr[i];
    if (w === '=' && i > 0) { i++; continue; }
    const basic = w.match(/^([A-Za-z_][A-Za-z0-9_]*)=(.*)$/s);
    if (basic) {
      const reason = envAssignmentReason(basic[1], basic[2]);
      if (reason) return { reason, i };
      i++;
      continue;
    }
    const penv = w.match(/^\$env:([A-Za-z_][A-Za-z0-9_]*)$/i);
    if (penv && arr[i + 1] === '=') {
      const val = arr[i + 2] ?? '';
      const reason = envAssignmentReason(penv[1], val);
      if (reason) return { reason, i };
      i += arr[i + 2] !== undefined ? 3 : 2;
      continue;
    }
    const penvEq = w.match(/^\$env:([A-Za-z_][A-Za-z0-9_]*)=(.*)$/i);
    if (penvEq) {
      const reason = envAssignmentReason(penvEq[1], penvEq[2]);
      if (reason) return { reason, i };
      i++;
      continue;
    }
    break;
  }
  return { reason: null, i };
}

function isLauncher(word) {
  return new Set([
    'pwsh', 'powershell', 'cmd', 'bash', 'sh', 'zsh', 'dash', 'ksh', 'mksh', 'node', 'npm', 'npx', 'pnpm', 'yarn',
    'deno', 'bun', 'env', 'sudo', 'command', 'exec', 'time', 'nohup', 'call', 'winpty', 'doas', 'xargs',
  ]).has(baseCmd(word));
}

function isReleaseToken(word) {
  return /^release(?:\.(?:ps1|mjs|js|sh|cmd|bat))?$/i.test(baseCmd(word));
}

function checkRelease(words) {
  let flagIdx = -1;
  for (let i = 0; i < words.length; i++) {
    if (/^[-/]skipgate(?::|=|$)/i.test(words[i])) { flagIdx = i; break; }
  }
  if (flagIdx === -1) return null;
  if (isReleaseToken(words[0])) return BLOCK.skipGate;
  if (!isLauncher(words[0])) return null;
  for (let i = 1; i < words.length; i++) {
    if (isReleaseToken(words[i])) return BLOCK.skipGate;
  }
  return null;
}

function checkRedirs(redirs, ctx) {
  for (const r of redirs) {
    if (!r.op.includes('>')) continue;
    const t = String(r.target || '');
    if (!t) continue;
    if ((r.op === '>&' || r.op === '<&') && /^(?:\d+-?|-)$/.test(t)) continue;
    if (t.startsWith('&')) continue;
    const reason = protectedWordReason(t, ctx, 'both');
    if (reason) return reason;
  }
  return null;
}

function checkShellWriteCommand(arr, ctx) {
  const cmd = baseCmd(arr[0]);
  const args = arr.slice(1);
  const allWrite = new Set([
    'tee', 'touch', 'rm', 'rmdir', 'unlink', 'del', 'erase', 'rd', 'shred',
    'remove-item', 'clear-content', 'set-content', 'add-content', 'out-file', 'set-item', 'new-item',
    'set-acl', 'icacls', 'chmod', 'chown', 'attrib', 'truncate', 'patch',
  ]);
  if (allWrite.has(cmd)) {
    for (const a of args) {
      if (a === '--' || a.startsWith('-') && !/^-(?:Path|LiteralPath|Destination|File|FilePath):/i.test(a)) continue;
      const reason = protectedWordReason(a, ctx, 'both');
      if (reason) return reason;
    }
    return null;
  }
  if (cmd === 'dd') {
    for (const a of args) {
      const m = String(a).match(/^of=(.*)$/i);
      if (m) {
        const reason = protectedWordReason(m[1], ctx, 'both');
        if (reason) return reason;
      }
    }
    return null;
  }
  if (['mv', 'move', 'move-item', 'ren', 'rename', 'rename-item'].includes(cmd)) {
    for (const a of args) {
      if (a === '--' || a.startsWith('-') && !/^-(?:Path|LiteralPath|Destination|File|FilePath):/i.test(a)) continue;
      const reason = protectedWordReason(a, ctx, 'both');
      if (reason) return reason;
    }
    return null;
  }
  if (['cp', 'copy', 'copy-item', 'install', 'ln'].includes(cmd)) {
    let dest = null;
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      if (/^(?:-t|--target-directory|-Destination)$/i.test(a)) { dest = args[i + 1] ?? dest; i++; continue; }
      const inline = a.match(/^(?:-t|--target-directory(?:=)?|-Destination[:=])(.+)$/i);
      if (inline) { dest = inline[1]; continue; }
    }
    if (!dest) {
      let vals = [];
      let skipNext = false;
      for (const a of args) {
        if (skipNext) { skipNext = false; continue; }
        if (a === '--') continue;
        if (a.startsWith('-')) {
          if (['-S', '--suffix', '-b', '--backup'].includes(a)) skipNext = true;
          continue;
        }
        vals.push(a);
      }
      dest = vals.length ? vals[vals.length - 1] : null;
    }
    if (dest) {
      const reason = protectedWordReason(dest, ctx, 'both');
      if (reason) return reason;
    }
    return null;
  }
  if (['sed', 'perl'].includes(cmd)) {
    const inPlace = args.some((a) => /^-[A-Za-z0-9]*i/.test(a) || /^--in-place(?:=|$)/.test(a));
    if (inPlace) {
      for (const a of args) {
        if (a === '--' || (a.startsWith('-') && !/^-(?:Path|LiteralPath|File|FilePath):/i.test(a))) continue;
        const reason = protectedWordReason(a, ctx, 'both');
        if (reason) return reason;
      }
    }
  }
  return null;
}

function analyzeGitConfig(args) {
  let i = 0;
  let actionRead = false;
  let actionWrite = false;
  const pos = [];
  while (i < args.length) {
    const a = args[i];
    if (a === '--') { pos.push(...args.slice(i + 1)); break; }
    if (a.startsWith('-') && a !== '-') {
      if (['-f', '--file', '--type', '--default', '--comment', '--blob'].includes(a)) { i += 2; continue; }
      if (/^--(?:file|type|default|comment|blob)=/.test(a)) { i++; continue; }
      if (['--get', '--get-all', '--get-regexp', '--get-urlmatch', '--get-color', '--get-colorbool', '-l', '--list'].includes(a)) actionRead = true;
      if (['--add', '--replace-all', '--unset', '--unset-all', '--set', '--rename-section', '--remove-section'].includes(a)) actionWrite = true;
      i++;
      continue;
    }
    pos.push(a);
    i++;
  }
  if (!pos.length) return null;
  const key = String(pos[0]).toLowerCase();
  if (key !== 'core.hookspath' && !key.startsWith('core.hookspath=')) return null;
  if (key.startsWith('core.hookspath=')) return BLOCK.coreHooks;
  if (actionRead && !actionWrite) return null;
  if (actionWrite) return BLOCK.coreHooks;
  return pos.length >= 2 ? BLOCK.coreHooks : null;
}

const LONG_OPT_ARG = new Set([
  '--message', '--file', '--reuse-message', '--reedit-message', '--template', '--author', '--date',
  '--cleanup', '--fixup', '--squash', '--trailer', '--pathspec-from-file', '--allow-empty-message',
]);
const SHORT_OPT_ARG = new Set(['m', 'F', 'C', 'c', 't']);

function analyzeGit(words) {
  let i = 0;
  while (i < words.length) {
    const a = words[i];
    if (a === '--') { i++; break; }
    if (a.startsWith('-') && a !== '-') {
      if (['-C', '--git-dir', '--work-tree', '--namespace', '--super-prefix', '--attr-source'].includes(a)) { i += 2; continue; }
      if (['-c', '--config-env'].includes(a)) {
        const val = words[i + 1] ?? '';
        if (/^core\.hookspath(?:=|$)/i.test(val)) return BLOCK.coreHooks;
        i += 2;
        continue;
      }
      if (/^-c/i.test(a) && a.length > 2) {
        if (/^core\.hookspath(?:=|$)/i.test(a.slice(2))) return BLOCK.coreHooks;
        i++;
        continue;
      }
      if (/^--config-env=/i.test(a)) {
        if (/^core\.hookspath=/i.test(a.slice('--config-env='.length))) return BLOCK.coreHooks;
        i++;
        continue;
      }
      if (/^--(?:git-dir|work-tree|namespace|super-prefix|attr-source)=/i.test(a)) { i++; continue; }
      i++;
      continue;
    }
    break;
  }
  if (i >= words.length) return null;
  const sub = String(words[i]).toLowerCase();
  i++;
  const args = words.slice(i);

  if (sub === 'config') return analyzeGitConfig(args);

  if (sub === 'commit') {
    for (let j = 0; j < args.length; j++) {
      const a = args[j];
      if (a === '--') break;
      if (a === '--no-verify' || a.startsWith('--no-verify=')) return BLOCK.noVerify;
      if (a.startsWith('--')) {
        if (!a.includes('=') && LONG_OPT_ARG.has(a)) j++;
        continue;
      }
      if (a.startsWith('-') && a.length > 1) {
        const chars = a.slice(1);
        for (let k = 0; k < chars.length; k++) {
          const ch = chars[k];
          if (ch === 'n') return BLOCK.noVerify;
          if (SHORT_OPT_ARG.has(ch)) {
            if (k === chars.length - 1) j++;
            break;
          }
        }
      }
    }
    return null;
  }

  const noVerifySubs = new Set(['merge', 'push', 'pull', 'rebase', 'cherry-pick', 'revert', 'am']);
  if (!noVerifySubs.has(sub)) return null;
  for (const a of args) {
    if (a === '--') break;
    if (a === '--no-verify' || a.startsWith('--no-verify=')) return BLOCK.noVerify;
  }
  return null;
}

function parsePatchPaths(text) {
  const out = [];
  const lines = String(text).split(/\r?\n/);
  let custom = false;
  const clean = (s) => {
    let p = String(s).trim();
    if ((p.startsWith('"') && p.endsWith('"')) || (p.startsWith("'") && p.endsWith("'"))) p = p.slice(1, -1);
    if (!p || /^(?:\/dev\/null|nul)$/i.test(p)) return null;
    return p;
  };
  for (const line of lines) {
    const m = line.match(/^\s*\*\*\* (?:Add|Update|Delete|Rename) File:\s*(.+?)\s*$/i);
    if (m) { const p = clean(m[1]); if (p) out.push(p); custom = true; continue; }
    const mv = line.match(/^\s*\*\*\* (?:Move to|Move from):\s*(.+?)\s*$/i);
    if (mv) { const p = clean(mv[1]); if (p) out.push(p); custom = true; }
  }
  if (custom) return out;
  for (const line of lines) {
    let m = line.match(/^diff --git a\/(.+?) b\/(.+)$/);
    if (m) {
      for (const cand of [m[1], m[2]]) { const p = clean(cand); if (p) out.push(p); }
      continue;
    }
    if (line.startsWith('+++ ') || line.startsWith('--- ')) {
      let rest = line.slice(4).split('\t')[0].trim();
      if (rest.startsWith('b/') || rest.startsWith('a/')) rest = rest.slice(2);
      const p = clean(rest);
      if (p) out.push(p);
      continue;
    }
    m = line.match(/^(?:rename|copy) (?:from|to) (.+)$/);
    if (m) { const p = clean(m[1]); if (p) out.push(p); }
  }
  return out;
}

function collectPathFields(value, out, depth = 0) {
  if (depth > 8 || value === null || value === undefined) return;
  if (Array.isArray(value)) {
    for (const v of value) collectPathFields(v, out, depth + 1);
    return;
  }
  if (typeof value !== 'object') return;
  for (const [k, v] of Object.entries(value)) {
    if (PATH_KEYS.has(k)) {
      if (typeof v === 'string' && v.trim()) out.push({ raw: v.trim(), base: 'cwd' });
      else if (Array.isArray(v)) for (const p of v) if (typeof p === 'string' && p.trim()) out.push({ raw: p.trim(), base: 'cwd' });
    } else if (v && typeof v === 'object') {
      collectPathFields(v, out, depth + 1);
    }
  }
}

function getPatchStrings(input) {
  const ti = input?.tool_input;
  const tool = String(input?.tool_name || '').toLowerCase();
  const out = [];
  const add = (s) => {
    if (typeof s !== 'string' || !s.trim()) return;
    if (tool.includes('patch') || /^\s*\*\*\* (?:Add|Update|Delete|Rename) File:/m.test(s) || /^\s*diff --git /m.test(s)) out.push(s);
  };
  if (typeof ti === 'string') add(ti);
  else if (ti && typeof ti === 'object') {
    add(ti.patch);
    add(ti.input);
  }
  return out;
}

function isShellToolName(name) {
  const n = String(name || '').toLowerCase();
  if (!n) return false;
  if (/^(?:bash|sh|shell|exec|exec_command|execute_command|command|terminal|run_shell_command|run_command|powershell|pwsh|cmd|local_shell|container\.exec)$/.test(n)) return true;
  return /(?:shell|bash|terminal|run_command)/.test(n);
}

function isReadToolName(name) {
  if (/^search_replace$/i.test(name)) return false;
  const n = String(name || '').toLowerCase();
  return /(?:^|[_.-])(?:read|view|glob|grep|list|ls|find|search|fetch|get_file)(?:[_.-]|$)/.test(n);
}

function isEditToolName(name) {
  const n = String(name || '').toLowerCase();
  return /edit|write|create|patch|replace|delete|remove|move|rename|notebook|insert|apply|str_replace|save/.test(n);
}

function getCommands(input) {
  const ti = input?.tool_input;
  let cmd;
  if (ti && typeof ti === 'object' && !Array.isArray(ti)) cmd = ti.command ?? ti.cmd;
  else if (typeof ti === 'string' && isShellToolName(input?.tool_name)) cmd = ti;
  if (cmd === undefined || cmd === null) cmd = input?.command ?? input?.cmd;
  if (typeof cmd === 'string') return cmd.trim() ? [cmd] : [];
  if (Array.isArray(cmd) && cmd.length) return [cmd.map((x) => String(x))];
  return [];
}

function rawEditEntries(input) {
  const ti = input?.tool_input;
  const entries = [];
  if (ti && typeof ti === 'object') collectPathFields(ti, entries);
  else if (typeof ti === 'string') {
    // apply_patch may pass the patch string directly as tool_input
    for (const p of parsePatchPaths(ti)) entries.push({ raw: p, base: 'root' });
  }
  if (!entries.length && input && typeof input === 'object') {
    for (const k of PATH_KEYS) {
      const v = input[k];
      if (typeof v === 'string' && v.trim()) entries.push({ raw: v.trim(), base: 'cwd' });
    }
  }
  for (const patch of getPatchStrings(input)) {
    for (const p of parsePatchPaths(patch)) entries.push({ raw: p, base: 'root' });
  }
  return entries;
}

function resolveEntry(raw, base, ctx, mode = 'protect') {
  let p = expandHome(String(raw));
  if (path.isAbsolute(p)) return [path.resolve(p)];
  if (base === 'root') return [path.resolve(ctx.root, p)];
  if (mode === 'output') return [path.resolve(ctx.cwd, p)];
  return pathCandidates(p, ctx, 'both');
}

function analyzePre(input) {
  const ctx = buildContext(input);
  const tool = input?.tool_name;
  const commands = getCommands(input);
  if (commands.length) {
    for (const cmd of commands) {
      const reason = analyzeCommand(cmd, ctx, 0);
      if (reason) return reason;
    }
  }
  if (isShellToolName(tool) && !commands.length) return null;
  const patches = getPatchStrings(input);
  const entries = rawEditEntries(input);
  const writeLike = !isReadToolName(tool) && (!isShellToolName(tool) || patches.length > 0) &&
    (isEditToolName(tool) || patches.length > 0 || entries.length > 0);
  if (!writeLike) return null;
  for (const entry of entries) {
    for (const abs of resolveEntry(entry.raw, entry.base, ctx, 'protect')) {
      const reason = protectedTargetReason(abs, ctx);
      if (reason) return reason;
    }
  }
  return null;
}

function getChangedPaths(input, ctx) {
  const tool = input?.tool_name;
  if (isShellToolName(tool) || isReadToolName(tool)) return [];
  const patches = getPatchStrings(input);
  if (!isEditToolName(tool) && !patches.length && !rawEditEntries(input).length) return [];
  const entries = rawEditEntries(input);
  const out = [];
  const seen = new Set();
  for (const entry of entries) {
    const resolved = resolveEntry(entry.raw, entry.base, ctx, 'output');
    for (const abs of resolved) {
      const k = keyOf(abs);
      if (!seen.has(k)) { seen.add(k); out.push(abs); }
    }
  }
  return out;
}

function analyzeWords(words, ctx, depth) {
  if (!words || !words.length || depth > 8) return null;
  const prefix = consumeEnvPrefix(words);
  if (prefix.reason) return prefix.reason;
  const arr = words.slice(prefix.i);
  if (!arr.length) return null;

  const first = arr[0];
  const cmd = baseCmd(first);
  const args = arr.slice(1);

  if (['export', 'declare', 'typeset', 'local', 'readonly'].includes(cmd)) {
    for (const a of args) {
      if (a === '--') continue;
      const r = checkAssignmentToken(a);
      if (r) return r;
    }
    return null;
  }
  if (cmd === 'set') {
    for (let i = 0; i < args.length; i++) {
      const r = checkAssignmentToken(args[i]);
      if (r) return r;
      if (args[i].toUpperCase() === 'HUSKY' && args[i + 1] === '=' && checkHuskyValue(args[i + 2] ?? '')) return BLOCK.husky;
    }
    return null;
  }
  if (cmd === 'setx') {
    if (String(args[0] || '').toUpperCase() === 'HUSKY' && checkHuskyValue(args[1] ?? '')) return BLOCK.husky;
    return null;
  }

  const release = checkRelease(arr);
  if (release) return release;

  const writeReason = checkShellWriteCommand(arr, ctx);
  if (writeReason) return writeReason;

  if (cmd === 'env') {
    let i = 0;
    while (i < args.length) {
      const a = args[i];
      if (a === '--') { i++; break; }
      if (['-u', '--unset', '-C', '--chdir'].includes(a)) { i += 2; continue; }
      if (a.startsWith('-')) { i++; continue; }
      const r = checkAssignmentToken(a);
      if (r) return r;
      if (/^[A-Za-z_][A-Za-z0-9_]*=/.test(a)) { i++; continue; }
      break;
    }
    const rest = args.slice(i);
    return rest.length ? analyzeWords(rest, ctx, depth + 1) : null;
  }

  if (cmd === 'pwsh' || cmd === 'powershell') {
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      if (/^-(?:c|co|com|comm|comma|comman|command)$/i.test(a)) {
        const inner = args.slice(i + 1).join(' ');
        const r = analyzeCommand(inner, ctx, depth + 1);
        if (r) return r;
        break;
      }
      if (/^-(?:e|ec|enc|encodedcommand)$/i.test(a)) {
        const b64 = args[i + 1];
        if (b64) {
          try {
            const decoded = Buffer.from(b64, 'base64').toString('utf16le');
            const r = analyzeCommand(decoded, ctx, depth + 1);
            if (r) return r;
          } catch {}
        }
        break;
      }
    }
    return null;
  }

  if (cmd === 'cmd') {
    for (let i = 0; i < args.length; i++) {
      if (/^\/[ck]$/i.test(args[i])) {
        const inner = args.slice(i + 1).join(' ');
        const r = analyzeCommand(inner, ctx, depth + 1);
        if (r) return r;
        break;
      }
    }
    return null;
  }

  if (['bash', 'sh', 'zsh', 'dash', 'ksh', 'mksh'].includes(cmd)) {
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      if (a === '--') break;
      if (/^-[A-Za-z]*c[A-Za-z]*$/.test(a)) {
        const next = args[i + 1];
        if (next !== undefined) {
          const r = analyzeCommand(next, ctx, depth + 1);
          if (r) return r;
        }
        break;
      }
    }
    return null;
  }

  if (cmd === 'sudo' || cmd === 'doas') {
    const withArg = new Set(['-u', '-g', '-h', '-p', '-C', '-D', '-r', '-t', '-T', '-U', '-a']);
    let i = 0;
    while (i < args.length) {
      const a = args[i];
      if (a === '--') { i++; break; }
      if (a.startsWith('-')) {
        if (withArg.has(a)) { i += 2; continue; }
        i++;
        continue;
      }
      break;
    }
    return args.length > i ? analyzeWords(args.slice(i), ctx, depth + 1) : null;
  }
  if (cmd === 'command') {
    let i = 0;
    while (i < args.length && args[i].startsWith('-')) {
      if (args[i] === '-v' || args[i] === '-V') return null;
      i++;
    }
    return args.length > i ? analyzeWords(args.slice(i), ctx, depth + 1) : null;
  }
  if (cmd === 'exec') {
    let i = 0;
    while (i < args.length) {
      if (args[i] === '-a') { i += 2; continue; }
      if (args[i] === '--') { i++; break; }
      if (args[i].startsWith('-')) { i++; continue; }
      break;
    }
    return args.length > i ? analyzeWords(args.slice(i), ctx, depth + 1) : null;
  }
  if (cmd === 'time' || cmd === 'nohup' || cmd === 'winpty' || cmd === 'setsid' || cmd === 'call') {
    let i = 0;
    while (i < args.length && args[i] === '-') { i++; }
    return args.length > i ? analyzeWords(args.slice(i), ctx, depth + 1) : null;
  }
  if (cmd === 'nice' || cmd === 'ionice' || cmd === 'timeout' || cmd === 'stdbuf' || cmd === 'xargs') {
    let i = 0;
    while (i < args.length && args[i].startsWith('-')) {
      const a = args[i];
      if (['-n', '-c', '-s', '-k', '-i', '-o', '-e', '-I', '-L', '-P', '-d'].includes(a)) { i += 2; continue; }
      i++;
    }
    if (cmd === 'timeout' && i < args.length) i++;
    return args.length > i ? analyzeWords(args.slice(i), ctx, depth + 1) : null;
  }

  if (isGitCmd(first)) return analyzeGit(args);
  return null;
}

function analyzeCommand(command, ctx, depth) {
  if (depth > 8) return null;
  if (Array.isArray(command)) return analyzeWords(command.map((x) => String(x)), ctx, depth);
  const { segments, nested } = tokenizeShell(String(command));
  for (const seg of segments) {
    const r = checkRedirs(seg.redirs, ctx);
    if (r) return r;
    const w = analyzeWords(seg.words, ctx, depth);
    if (w) return w;
  }
  for (const inner of nested) {
    const r = analyzeCommand(inner, ctx, depth + 1);
    if (r) return r;
  }
  return null;
}

async function main() {
  const argMode = String(process.argv[2] || '').toLowerCase();
  let input;
  try {
    const raw = readFileSync(0, 'utf8');
    if (!raw.trim()) return;
    input = JSON.parse(raw);
  } catch {
    return;
  }
  const event = String(input?.hook_event_name || input?.event || '').toLowerCase();
  const mode = argMode === 'post' || argMode === 'pre' ? argMode : (/post|after/.test(event) ? 'post' : 'pre');

  if (mode === 'pre') {
    const reason = analyzePre(input);
    if (reason) {
      process.stderr.write(reason + '\n');
      process.exitCode = 2;
    }
    return;
  }

  const ctx = buildContext(input);
  const paths = getChangedPaths(input, ctx);
  if (!paths.length) return;
  let feedback = [];
  try {
    const mod = await import('./edit.mjs');
    const checkEdits = mod.checkEdits || mod.default?.checkEdits;
    if (typeof checkEdits !== 'function') return;
    feedback = await checkEdits(ctx.root, paths);
  } catch {
    return;
  }
  const lines = Array.isArray(feedback)
    ? feedback.map((x) => String(x)).filter((x) => x.length)
    : typeof feedback === 'string' && feedback.length ? [feedback] : [];
  if (lines.length) {
    process.stderr.write(lines.join('\n') + '\n');
    process.exitCode = 2;
  }
}

const isMain = process.argv[1] && keyOf(path.resolve(process.argv[1])) === keyOf(fileURLToPath(import.meta.url));
if (isMain) {
  try {
    await main();
  } catch {
    // A malformed hook payload must never crash a tool call or leak its contents.
  }
}

export { analyzePre, getChangedPaths, parsePatchPaths };
