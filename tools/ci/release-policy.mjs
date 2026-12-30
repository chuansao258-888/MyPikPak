export class ReleasePolicyError extends Error {
  constructor(message) {
    super(message);
    this.name = 'ReleasePolicyError';
  }
}

function fail(message) {
  throw new ReleasePolicyError(message);
}

function normalizeNewlines(text) {
  return String(text).replace(/\r\n?/g, '\n');
}

const VERSION_RE = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-beta\.(0|[1-9]\d*))?$/;

export function parseReleaseVersion(raw) {
  if (typeof raw !== 'string' || !VERSION_RE.test(raw)) {
    fail(`invalid release version "${raw}" (expected X.Y.Z or X.Y.Z-beta.N)`);
  }
  const match = VERSION_RE.exec(raw);
  const core = `${match[1]}.${match[2]}.${match[3]}`;
  const betaNumber = match[4] === undefined ? null : Number(match[4]);
  return {
    raw,
    core,
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
    isBeta: betaNumber !== null,
    isStable: betaNumber === null,
    betaNumber,
  };
}

export function tryParseTag(tag) {
  if (typeof tag !== 'string' || !tag.startsWith('v')) return null;
  try {
    return parseReleaseVersion(tag.slice(1));
  } catch {
    return null;
  }
}

export function compareReleaseVersions(left, right) {
  const a = typeof left === 'string' ? parseReleaseVersion(left) : left;
  const b = typeof right === 'string' ? parseReleaseVersion(right) : right;
  for (const key of ['major', 'minor', 'patch']) {
    if (a[key] !== b[key]) return a[key] < b[key] ? -1 : 1;
  }
  if (a.isStable && b.isStable) return 0;
  if (a.isStable) return 1;
  if (b.isStable) return -1;
  if (a.betaNumber === b.betaNumber) return 0;
  return a.betaNumber < b.betaNumber ? -1 : 1;
}

export function assertVersionNotReused({ version, tags }) {
  const tag = `v${version}`;
  if (!Array.isArray(tags)) fail('tag list is unavailable');
  if (tags.includes(tag)) fail(`version ${version} is already tagged (${tag}); versions are never reused`);
  return tag;
}

export function selectPreviousTag({ version, tags, requestedTag = '' }) {
  const target = parseReleaseVersion(version);
  if (!Array.isArray(tags)) fail('tag list is unavailable');
  if (requestedTag) {
    const parsed = tryParseTag(requestedTag);
    if (!parsed) fail(`previous_tag "${requestedTag}" is not a release tag (expected vX.Y.Z or vX.Y.Z-beta.N)`);
    if (!tags.includes(requestedTag)) fail(`previous release tag ${requestedTag} does not exist`);
    if (compareReleaseVersions(parsed, target) >= 0) {
      fail(`previous release tag ${requestedTag} must be older than ${version}`);
    }
    return requestedTag;
  }
  const candidates = tags
    .map((tag) => ({ tag, parsed: tryParseTag(tag) }))
    .filter((entry) => entry.parsed && compareReleaseVersions(entry.parsed, target) < 0);
  if (candidates.length === 0) fail(`no prior release tag exists older than ${version}`);
  const stable = candidates.filter((entry) => entry.parsed.isStable);
  const pool = target.isStable && stable.length > 0 ? stable : candidates;
  pool.sort((a, b) => compareReleaseVersions(b.parsed, a.parsed));
  return pool[0].tag;
}

export function latestBetaTag(tags) {
  const betas = tags
    .map((tag) => ({ tag, parsed: tryParseTag(tag) }))
    .filter((entry) => entry.parsed && entry.parsed.isBeta);
  if (betas.length === 0) return null;
  betas.sort((a, b) => compareReleaseVersions(b.parsed, a.parsed));
  return betas[0].tag;
}

export function validateStableBetaSelection({ version, tags }) {
  const target = parseReleaseVersion(version);
  if (!target.isStable) fail(`stable channel requires a stable version, got ${version}`);
  assertVersionNotReused({ version, tags });
  const latest = latestBetaTag(tags);
  if (!latest) fail(`stable ${version} requires a beta release to promote; no beta tag exists`);
  const parsed = tryParseTag(latest);
  if (parsed.core !== target.core) {
    fail(
      `stable ${version} must promote the latest beta, but the latest beta is ${latest} (core ${parsed.core}, expected ${target.core})`
    );
  }
  return { betaTag: latest, betaVersion: parsed.raw };
}

export function parseCargoWorkspaceVersion(toml) {
  let inSection = false;
  let found = null;
  for (const line of normalizeNewlines(toml).split('\n')) {
    const trimmed = line.trim();
    if (trimmed.startsWith('[')) {
      inSection = trimmed === '[workspace.package]';
      continue;
    }
    if (!inSection) continue;
    const match = /^version\s*=\s*"([^"]+)"\s*(?:#.*)?$/.exec(trimmed);
    if (!match) continue;
    if (found !== null) fail('Cargo.toml has more than one [workspace.package] version field');
    found = match[1];
  }
  if (found === null) fail('Cargo.toml has no [workspace.package] version');
  return found;
}

export function normalizeCargoTomlVersion(toml) {
  let inSection = false;
  let replaced = false;
  const lines = normalizeNewlines(toml)
    .split('\n')
    .map((line) => {
      const trimmed = line.trim();
      if (trimmed.startsWith('[')) {
        inSection = trimmed === '[workspace.package]';
        return line;
      }
      if (inSection && /^version\s*=/.test(trimmed)) {
        replaced = true;
        return line.replace(/^(\s*version\s*=\s*")[^"]*(".*)$/, '$1__VERSION__$2');
      }
      return line;
    });
  if (!replaced) fail('Cargo.toml has no [workspace.package] version');
  return lines.join('\n');
}

function parseJsonObject(text, label) {
  let value;
  try {
    value = JSON.parse(normalizeNewlines(text));
  } catch (err) {
    fail(`${label} is not valid JSON: ${err.message}`);
  }
  if (!value || typeof value !== 'object' || Array.isArray(value)) fail(`${label} must be a JSON object`);
  return value;
}

function stableStringify(value) {
  if (Array.isArray(value)) return `[${value.map(stableStringify).join(',')}]`;
  if (value && typeof value === 'object') {
    const keys = Object.keys(value).sort();
    return `{${keys.map((key) => `${JSON.stringify(key)}:${stableStringify(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

export function jsonVersionField(text, label) {
  const value = parseJsonObject(text, label);
  if (typeof value.version !== 'string' || !value.version) fail(`${label} has no string "version"`);
  return value.version;
}

export function normalizeJsonVersion(text, label) {
  const value = parseJsonObject(text, label);
  if (!Object.hasOwn(value, 'version')) fail(`${label} has no "version" field`);
  delete value.version;
  return stableStringify(value);
}

export function normalizePackageLockVersion(text) {
  const value = parseJsonObject(text, 'ui/package-lock.json');
  const versions = [];
  if (Object.hasOwn(value, 'version')) {
    if (typeof value.version !== 'string') fail('ui/package-lock.json version must be a string');
    versions.push(value.version);
    delete value.version;
  }
  const root = value.packages && value.packages[''];
  if (root && typeof root === 'object' && Object.hasOwn(root, 'version')) {
    if (typeof root.version !== 'string') fail('ui/package-lock.json packages[""].version must be a string');
    versions.push(root.version);
    delete root.version;
  }
  return { normalized: stableStringify(value), versions };
}

export function parseCargoLockPackages(text) {
  const packages = [];
  let current = null;
  for (const line of normalizeNewlines(text).split('\n')) {
    const trimmed = line.trim();
    if (trimmed === '[[package]]') {
      if (current) packages.push(current);
      current = { name: null, version: null };
      continue;
    }
    if (!current) continue;
    if (trimmed.startsWith('[')) {
      packages.push(current);
      current = null;
      continue;
    }
    let match = /^name\s*=\s*"([^"]+)"\s*$/.exec(trimmed);
    if (match) {
      current.name = match[1];
      continue;
    }
    match = /^version\s*=\s*"([^"]+)"\s*$/.exec(trimmed);
    if (match) current.version = match[1];
  }
  if (current) packages.push(current);
  return packages;
}

export function validateCargoLockVersion(text, expectedVersion) {
  const workspacePackages = parseCargoLockPackages(text).filter(
    (pkg) => typeof pkg.name === 'string' && /^mypikpak(?:-|$)/.test(pkg.name)
  );
  if (workspacePackages.length === 0) fail('Cargo.lock has no mypikpak workspace package entries');
  for (const pkg of workspacePackages) {
    if (pkg.version !== expectedVersion) {
      fail(`Cargo.lock package ${pkg.name} has version ${pkg.version}, expected ${expectedVersion}`);
    }
  }
  return workspacePackages.map((pkg) => pkg.name);
}

export function normalizeCargoLockForStable(text) {
  const lines = [];
  let inPackage = false;
  let packageName = null;
  for (const line of normalizeNewlines(text).split('\n')) {
    const trimmed = line.trim();
    if (trimmed === '[[package]]') {
      inPackage = true;
      packageName = null;
      lines.push(line);
      continue;
    }
    if (inPackage && trimmed.startsWith('[') && trimmed !== '[[package]]') {
      inPackage = false;
      packageName = null;
      lines.push(line);
      continue;
    }
    if (!inPackage) {
      lines.push(line);
      continue;
    }
    let match = /^\s*name\s*=\s*"([^"]+)"\s*$/.exec(line);
    if (match) {
      packageName = match[1];
      lines.push(line);
      continue;
    }
    if (/^mypikpak(?:-|$)/.test(packageName || '') && /^\s*version\s*=/.test(line)) {
      lines.push(line.replace(/^(\s*version\s*=\s*")[^"]*(".*)$/, '$1__VERSION__$2'));
      continue;
    }
    lines.push(line);
  }
  return lines.join('\n');
}

export function parseChangelogSection(markdown, version) {
  if (typeof markdown !== 'string') fail(`changelog is missing for ${version}`);
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const text = normalizeNewlines(markdown);
  const pattern = new RegExp(
    `^## \\[${escaped}\\][^\\n]*\\n([\\s\\S]*?)(?=^## \\[|(?![\\s\\S]))`,
    'm'
  );
  const match = pattern.exec(text);
  if (!match) fail(`changelog has no section for ${version}`);
  const headings = text.match(new RegExp(`^## \\[${escaped}\\]`, 'gm')) ?? [];
  if (headings.length > 1) fail(`changelog has ${headings.length} sections for ${version}`);
  const body = match[1].trim();
  if (!body) fail(`changelog section for ${version} is empty`);
  return body;
}

function requireLiveChecks(section, { fileName, version, heading }) {
  const lines = normalizeNewlines(section).split('\n');
  const headingPattern = new RegExp(`^#{2,4}\\s+${heading}\\s*$`);
  const start = lines.findIndex((line) => headingPattern.test(line.trim()));
  if (start === -1) {
    fail(`${fileName} section for ${version} must include a "### ${heading}" list for a beta release`);
  }
  const content = [];
  for (let i = start + 1; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^#{1,6}\s+/.test(line.trim())) break;
    content.push(line);
  }
  if (!content.some((line) => /^\s*(?:\d+[.)]|[-*])\s+\S/.test(line))) {
    fail(`${fileName} section for ${version} must list at least one concrete live check under "${heading}"`);
  }
}

/** List items written by bump-version that somebody still has to replace. */
const TEMPLATE_ITEM = /^\s*(?:\d+[.)]|[-*])\s+(?:TODO\b|待补充|待实测：).*$/m;

/** Chinese stands above English in every release (user 2026-12-27). */
export function buildReleaseNotes({ channel, en, zh }) {
  if (channel !== 'beta' && channel !== 'stable') fail(`unknown release channel "${channel}"`);
  const status = channel === 'beta' ? '**Pre-release.**' : '';
  const statusZh = channel === 'beta' ? '**预发布版。**' : '';
  return [statusZh, zh, '---', status, en].filter(Boolean).join('\n\n');
}

export function validateChangelog({ version, channel, enMarkdown, zhMarkdown, allowTemplate = false }) {
  if (channel !== 'beta' && channel !== 'stable') fail(`unknown release channel "${channel}"`);
  const en = parseChangelogSection(enMarkdown, version);
  const zh = parseChangelogSection(zhMarkdown, version);
  for (const [fileName, section] of allowTemplate ? [] : [['CHANGELOG.md', en], ['CHANGELOG.zh-CN.md', zh]]) {
    const item = TEMPLATE_ITEM.exec(section);
    if (item) fail(`${fileName} section for ${version} still has a template line: "${item[0].trim()}"`);
  }
  if (channel === 'beta') {
    requireLiveChecks(en, { fileName: 'CHANGELOG.md', version, heading: 'Live checks' });
    requireLiveChecks(zh, { fileName: 'CHANGELOG.zh-CN.md', version, heading: '待实测清单' });
  }
  return { en, zh, body: buildReleaseNotes({ channel, en, zh }) };
}

export function normalizeNotesForCompare(text) {
  return normalizeNewlines(text).trim();
}

export function validateVersionState({
  version,
  channel,
  cargoToml,
  tauriConfText,
  uiPackageText,
  cargoLockText,
  packageLockText,
}) {
  const parsed = parseReleaseVersion(version);
  if (channel === 'beta' && !parsed.isBeta) {
    fail(`beta channel requires a -beta.N version, got ${version}`);
  }
  if (channel === 'stable' && !parsed.isStable) {
    fail(`stable channel requires a stable version, got ${version}`);
  }
  if (channel !== 'beta' && channel !== 'stable') fail(`unknown release channel "${channel}"`);
  const cargo = parseCargoWorkspaceVersion(cargoToml);
  if (cargo !== version) fail(`Cargo.toml [workspace.package] version is ${cargo}, expected ${version}`);
  const tauri = jsonVersionField(tauriConfText, 'crates/desktop/tauri.conf.json');
  if (tauri !== version) fail(`crates/desktop/tauri.conf.json version is ${tauri}, expected ${version}`);
  const ui = jsonVersionField(uiPackageText, 'ui/package.json');
  if (ui !== version) fail(`ui/package.json version is ${ui}, expected ${version}`);
  if (typeof cargoLockText !== 'string') fail('Cargo.lock is missing');
  validateCargoLockVersion(cargoLockText, version);
  if (typeof packageLockText !== 'string') fail('ui/package-lock.json is missing');
  const lock = normalizePackageLockVersion(packageLockText);
  if (lock.versions.length === 0) fail('ui/package-lock.json has no version fields');
  for (const lockVersion of lock.versions) {
    if (lockVersion !== version) {
      fail(`ui/package-lock.json version is ${lockVersion}, expected ${version}`);
    }
  }
  return { version, parsed };
}

export function validateAttestations({
  channel,
  noP1,
  visualEvidence,
  liveChecksConfirmed = false,
  noOpenIssues = false,
}) {
  if (noP1 !== true) fail('release requires explicit no-open-P1 attestation (no_p1=true)');
  if (visualEvidence !== true) {
    fail('release requires explicit visual-evidence attestation (visual_evidence=true)');
  }
  if (channel === 'stable') {
    if (liveChecksConfirmed !== true) {
      fail('stable release requires explicit user confirmation of every live check (live_checks_confirmed=true)');
    }
    if (noOpenIssues !== true) {
      fail('stable release requires no open user-reported issues against the beta (no_open_issues=true)');
    }
  }
}

const CHANGELOG_PATHS = new Set(['CHANGELOG.md', 'CHANGELOG.zh-CN.md']);
const STABLE_VERSION_PATHS = new Set([
  'Cargo.toml',
  'Cargo.lock',
  'crates/desktop/tauri.conf.json',
  'ui/package.json',
  'ui/package-lock.json',
]);

const RELEASE_META_DOC = /^(?:README|CHANGELOG)(?:[.-][\w.-]*)?\.md$/;
const VERSION_SOURCE_NORMALIZERS = new Map([
  ['Cargo.toml', (text) => normalizeCargoTomlVersion(text)],
  ['Cargo.lock', (text) => normalizeCargoLockForStable(text)],
  ['crates/desktop/tauri.conf.json', (text) => normalizeJsonVersion(text, 'crates/desktop/tauri.conf.json')],
  ['ui/package.json', (text) => normalizeJsonVersion(text, 'ui/package.json')],
  ['ui/package-lock.json', (text) => normalizePackageLockVersion(text).normalized],
]);
const PACKAGING_SENSITIVE = [
  /^Cargo\.toml$/,
  /^Cargo\.lock$/,
  /^crates\/desktop\/Cargo\.toml$/,
  /^crates\/desktop\/build\.rs$/,
  /^crates\/desktop\/tauri\.conf\.json$/,
  /^crates\/desktop\/tauri\.release\.conf\.json$/,
  /^crates\/desktop\/installer\//,
  /^scripts\/build-release\.ps1$/,
  /^scripts\/vendor-libmpv\.ps1$/,
  /^tools\/check-release-fake\.ps1$/,
  /^\.github\/actions\/setup\//,
];

export function isReleaseMetaDoc(file) {
  return RELEASE_META_DOC.test(String(file));
}

const PLAN_CI_SCRIPTS = new Set([
  'tools/ci/ci-tier.mjs',
  'tools/ci/ci-base.mjs',
  'tools/ci/ci-config.mjs',
  'tools/ci/ci-reuse.mjs',
  'tools/ci/github-runs.mjs',
  'tools/ci/release-policy.mjs',
  'tools/ci/e2e-last-failed.mjs',
  'tools/ci/rust-parts.mjs',
  'tools/ci/e2e-shards.mjs',
]);

export function isCiToolsFile(file) {
  const path = String(file).replace(/\\/g, '/');
  if (path === '.github/workflows/release.yml') return true;
  if (path.startsWith('.github/actions/package/')) return true;
  if (path === 'scripts/bump-version.mjs') return true;
  if (path.startsWith('tools/ci/')) return !PLAN_CI_SCRIPTS.has(path);
  return false;
}

export function isVersionSource(file) {
  return VERSION_SOURCE_NORMALIZERS.has(String(file));
}

export function isReleaseMetaFile(file, baseText, headText) {
  if (isReleaseMetaDoc(file)) return true;
  const normalize = VERSION_SOURCE_NORMALIZERS.get(file);
  if (!normalize) return false;
  if (typeof baseText !== 'string' || typeof headText !== 'string') return false;
  try {
    return normalize(baseText) === normalize(headText);
  } catch {
    return false;
  }
}

export function isPackagingSensitive(file) {
  return PACKAGING_SENSITIVE.some((pattern) => pattern.test(String(file)));
}

export function isPackagingSensitiveChange(file, baseText, headText) {
  return isPackagingSensitive(file) && !isReleaseMetaFile(file, baseText, headText);
}

export function validateStableSources({
  betaTag,
  betaVersion,
  targetVersion,
  changedFiles,
  readFile,
}) {
  const seen = new Set();
  for (const raw of changedFiles) {
    const file = String(raw).replace(/\\/g, '/');
    if (!file || seen.has(file)) continue;
    seen.add(file);
    if (CHANGELOG_PATHS.has(file)) continue;
    if (!STABLE_VERSION_PATHS.has(file)) {
      fail(
        `stable promotion ${targetVersion} from ${betaTag} has forbidden change: ${file} (only version fields may differ; any code or content change requires a new beta)`
      );
    }
    const before = readFile(betaTag, file);
    const after = readFile('HEAD', file);
    if (before == null) {
      fail(`stable promotion ${targetVersion} from ${betaTag} requires ${file} to exist in ${betaTag}`);
    }
    if (after == null) {
      fail(`stable promotion ${targetVersion} from ${betaTag} deleted ${file}`);
    }
    if (file === 'Cargo.toml') {
      const oldVersion = parseCargoWorkspaceVersion(before);
      if (oldVersion !== betaVersion) {
        fail(`beta tag ${betaTag} Cargo.toml version is ${oldVersion}, expected ${betaVersion}`);
      }
      const newVersion = parseCargoWorkspaceVersion(after);
      if (newVersion !== targetVersion) {
        fail(`stable Cargo.toml version is ${newVersion}, expected ${targetVersion}`);
      }
      if (normalizeCargoTomlVersion(before) !== normalizeCargoTomlVersion(after)) {
        fail(`stable promotion ${targetVersion} from ${betaTag}: Cargo.toml differs beyond the [workspace.package] version field`);
      }
      continue;
    }
    if (file === 'Cargo.lock') {
      validateCargoLockVersion(before, betaVersion);
      validateCargoLockVersion(after, targetVersion);
      if (normalizeCargoLockForStable(before) !== normalizeCargoLockForStable(after)) {
        fail(`stable promotion ${targetVersion} from ${betaTag}: Cargo.lock differs beyond mypikpak workspace package versions`);
      }
      continue;
    }
    if (file === 'ui/package-lock.json') {
      const oldLock = normalizePackageLockVersion(before);
      const newLock = normalizePackageLockVersion(after);
      for (const v of oldLock.versions) {
        if (v !== betaVersion) {
          fail(`beta tag ${betaTag} ui/package-lock.json version is ${v}, expected ${betaVersion}`);
        }
      }
      for (const v of newLock.versions) {
        if (v !== targetVersion) {
          fail(`stable ui/package-lock.json version is ${v}, expected ${targetVersion}`);
        }
      }
      if (oldLock.normalized !== newLock.normalized) {
        fail(`stable promotion ${targetVersion} from ${betaTag}: ui/package-lock.json differs beyond its version fields`);
      }
      continue;
    }
    const oldVersion = jsonVersionField(before, file);
    if (oldVersion !== betaVersion) {
      fail(`beta tag ${betaTag} ${file} version is ${oldVersion}, expected ${betaVersion}`);
    }
    const newVersion = jsonVersionField(after, file);
    if (newVersion !== targetVersion) {
      fail(`stable ${file} version is ${newVersion}, expected ${targetVersion}`);
    }
    if (normalizeJsonVersion(before, file) !== normalizeJsonVersion(after, file)) {
      fail(`stable promotion ${targetVersion} from ${betaTag}: ${file} differs beyond its version field`);
    }
  }
  return [...seen];
}
