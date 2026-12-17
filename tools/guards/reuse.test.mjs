import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { REUSE_DUP_THRESHOLD, resolveThreshold, validateThreshold } from "./reuse.mjs";

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

const GUARDS_DIR = path.dirname(fileURLToPath(import.meta.url));
const CATALOG_SCRIPT = path.join(GUARDS_DIR, "reuse-catalog.mjs");
const REUSE_SCRIPT = path.join(GUARDS_DIR, "reuse.mjs");

const BUTTON_TSX = `export interface ButtonProps { label: string }

/** Shared button primitive. */
export function Button({ label }: ButtonProps) {
  return \`<button>\${label}</button>\`;
}
`;

const INDEX_TS = `export { Button, type ButtonProps } from "./Button";
`;

const FORMAT_BYTES_TS = `/** Format bytes for display. */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return \`\${bytes} B\`;
  const kb = bytes / 1024;
  if (kb < 1024) return \`\${kb.toFixed(1)} KB\`;
  const mb = kb / 1024;
  if (mb < 1024) return \`\${mb.toFixed(1)} MB\`;
  const gb = mb / 1024;
  return \`\${gb.toFixed(2)} GB\`;
}
`;

const RUST_LIB_RS = `/// Retry with exponential backoff.
pub fn retry_backoff(attempts: u32) -> u64 {
    (1u64 << attempts) * 100
}
`;

const FORMAT_SIZE_TS = `/** Format a byte size for display using binary units. */
export function formatByteSize(sizeBytes: number | null, unknownLabel: string, compact?: boolean): string {
  if (sizeBytes === null) return unknownLabel;
  if (sizeBytes < 1024) return \`\${sizeBytes} B\`;
  if (compact) {
    const units = ["KB", "MB", "GB", "TB"];
    let value = sizeBytes / 1024;
    let index = 0;
    while (value >= 1024 && index < units.length - 1) {
      value /= 1024;
      index += 1;
    }
    return \`\${value.toFixed(value >= 100 ? 0 : 1)} \${units[index]}\`;
  }
  const kb = sizeBytes / 1024;
  if (kb < 1024) return \`\${kb.toFixed(1)} KB\`;
  const mb = kb / 1024;
  if (mb < 1024) return \`\${mb.toFixed(1)} MB\`;
  return \`\${(mb / 1024).toFixed(2)} GB\`;
}

/** Turn a title into a URL slug. */
export function slugifyTitle(title: string): string {
  return title.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
}
`;

function runScript(script, args, cwd, extraEnv = {}) {
  return spawnSync(process.execPath, [script, ...args], {
    cwd,
    encoding: "utf8",
    env: { ...process.env, ...extraEnv },
  });
}

function writeFiles(root, files) {
  for (const [rel, content] of Object.entries(files)) {
    const abs = path.join(root, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, content, "utf8");
  }
}

function makeRepo(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "reuse-test-"));
  const git = (args) => {
    const res = spawnSync("git", args, { cwd: root, encoding: "utf8" });
    assert.equal(res.status, 0, `git ${args.join(" ")} failed: ${res.stderr}`);
    return res;
  };
  git(["init", "-q"]);
  git(["config", "user.email", "reuse-test@example.invalid"]);
  git(["config", "user.name", "reuse test"]);
  writeFiles(root, files);
  git(["add", "-A"]);
  git(["commit", "-q", "-m", "fixture"]);
  return { root, git, cleanup: () => fs.rmSync(root, { recursive: true, force: true }) };
}

const BASE_FILES = {
  "ui/src/components/index.ts": INDEX_TS,
  "ui/src/components/Button.tsx": BUTTON_TSX,
  "ui/src/domain/format.ts": FORMAT_BYTES_TS,
  "crates/domain/src/lib.rs": RUST_LIB_RS,
};

function generateCatalog(root) {
  const res = runScript(CATALOG_SCRIPT, [], root);
  assert.equal(res.status, 0, res.stderr + res.stdout);
}

test("reuse_catalog_deterministic", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    const first = fs.readFileSync(path.join(repo.root, "tools/guards/reuse-catalog.json"), "utf8");
    generateCatalog(repo.root);
    const second = fs.readFileSync(path.join(repo.root, "tools/guards/reuse-catalog.json"), "utf8");
    assert.equal(first, second);
    const catalog = JSON.parse(first);
    assert.ok(Array.isArray(catalog.entries));
    const keys = catalog.entries.map((e) => `${e.path}:${String(e.line).padStart(6, "0")}:${e.name}`);
    assert.deepEqual(keys, [...keys].sort());
    for (const entry of catalog.entries) {
      assert.deepEqual(Object.keys(entry), ["kind", "name", "path", "line", "signature", "doc"]);
      assert.ok(!entry.signature.includes("\n"), `signature must be one line: ${entry.name}`);
    }
    const formatBytes = catalog.entries.find((e) => e.name === "formatBytes");
    assert.ok(formatBytes);
    assert.equal(formatBytes.kind, "ts-function");
    assert.equal(formatBytes.path, "ui/src/domain/format.ts");
    assert.equal(formatBytes.doc, "Format bytes for display.");
    const button = catalog.entries.find((e) => e.name === "Button");
    assert.ok(button);
    assert.equal(button.kind, "ts-component");
    assert.equal(button.doc, "Shared button primitive.");
    const rust = catalog.entries.find((e) => e.name === "retry_backoff");
    assert.ok(rust);
    assert.equal(rust.kind, "rust-fn");
    assert.equal(rust.doc, "Retry with exponential backoff.");
    assert.equal(catalog.entries.find((e) => e.name === "ButtonProps"), undefined);
  } finally {
    repo.cleanup();
  }
});

test("reuse_catalog_check_detects_stale", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    let res = runScript(CATALOG_SCRIPT, ["--check"], repo.root);
    assert.equal(res.status, 0, res.stderr);
    writeFiles(repo.root, {
      "ui/src/domain/text.ts": "/** Normalize whitespace. */\nexport function collapseSpaces(input: string): string {\n  return input.replace(/\\s+/g, \" \").trim();\n}\n",
    });
    res = runScript(CATALOG_SCRIPT, ["--check"], repo.root);
    assert.equal(res.status, 1);
    assert.match(res.stderr + res.stdout, /reuse catalog stale: run node tools\/guards\/reuse-catalog\.mjs/);
    generateCatalog(repo.root);
    res = runScript(CATALOG_SCRIPT, ["--check"], repo.root);
    assert.equal(res.status, 0, res.stderr);
  } finally {
    repo.cleanup();
  }
});

test("reuse_search_finds_format_size", () => {
  const repo = makeRepo({
    ...BASE_FILES,
    "ui/src/domain/format.ts": FORMAT_SIZE_TS,
  });
  try {
    generateCatalog(repo.root);
    const res = runScript(REUSE_SCRIPT, ["search", "format size"], repo.root);
    assert.equal(res.status, 0, res.stderr);
    const lines = res.stdout.trim().split(/\r?\n/);
    assert.ok(lines.length > 0);
    assert.match(lines[0], /\bformatByteSize\b/);
    assert.match(res.stdout, /ui\/src\/domain\/format\.ts/);
  } finally {
    repo.cleanup();
  }
});

const RENAMED_COPY_TS = `/** Format bytes for display. */
export function humanFileSize(bytes: number): string {
  if (bytes < 1024) return \`\${bytes} B\`;
  const kb = bytes / 1024;
  if (kb < 1024) return \`\${kb.toFixed(1)} KB\`;
  const mb = kb / 1024;
  if (mb < 1024) return \`\${mb.toFixed(1)} MB\`;
  const gb = mb / 1024;
  return \`\${gb.toFixed(2)} GB\`;
}
`;

test("dup_check_flags_renamed_copy", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    writeFiles(repo.root, { "ui/src/domain/bytes.ts": RENAMED_COPY_TS });
    repo.git(["add", "ui/src/domain/bytes.ts"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /REUSE FAIL new humanFileSize \(ui\/src\/domain\/bytes\.ts:\d+\) overlaps formatBytes \(ui\/src\/domain\/format\.ts:\d+\) score \d+(?:\.\d+)? — reuse it, or put \/\/ reuse-ignore: <reason> on the line above/,
    );
  } finally {
    repo.cleanup();
  }
});

test("dup_check_passes_unrelated_fn", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    writeFiles(repo.root, {
      "ui/src/domain/slug.ts": "/** Turn a title into a URL slug. */\nexport function slugifyTitle(title: string): string {\n  return title.trim().toLowerCase().replace(/[^a-z0-9]+/g, \"-\").replace(/^-+|-+$/g, \"\");\n}\n",
    });
    repo.git(["add", "ui/src/domain/slug.ts"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.doesNotMatch(res.stdout, /REUSE FAIL/);
  } finally {
    repo.cleanup();
  }
});

const RUST_TS_LOOKALIKE_RS = `/// Format bytes for display.
pub fn format_bytes(bytes: usize) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let kb = bytes / 1024;
    if kb < 1024 {
        return format!("{:.1} KB", kb as f64);
    }
    let mb = kb / 1024;
    if mb < 1024 {
        return format!("{:.1} MB", mb as f64);
    }
    let gb = mb / 1024;
    format!("{:.2} GB", gb as f64)
}
`;

const RENAMED_RUST_COPY_RS = `/// Retry with exponential backoff.
pub fn delayed_retry_window(attempts: u32) -> u64 {
    (1u64 << attempts) * 100
}
`;

test("dup_check_never_crosses_languages", () => {
  const lookalikeRepo = makeRepo(BASE_FILES);
  const copyRepo = makeRepo(BASE_FILES);
  try {
    generateCatalog(lookalikeRepo.root);
    writeFiles(lookalikeRepo.root, { "crates/domain/src/bytes.rs": RUST_TS_LOOKALIKE_RS });
    lookalikeRepo.git(["add", "crates/domain/src/bytes.rs"]);
    const lookalike = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], lookalikeRepo.root);
    assert.equal(lookalike.status, 0, lookalike.stdout + lookalike.stderr);
    assert.doesNotMatch(lookalike.stdout, /REUSE FAIL/);

    generateCatalog(copyRepo.root);
    writeFiles(copyRepo.root, { "crates/domain/src/retry_copy.rs": RENAMED_RUST_COPY_RS });
    copyRepo.git(["add", "crates/domain/src/retry_copy.rs"]);
    const copy = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], copyRepo.root);
    assert.equal(copy.status, 1, copy.stdout + copy.stderr);
    assert.match(
      copy.stdout,
      /REUSE FAIL new delayed_retry_window \(crates\/domain\/src\/retry_copy\.rs:\d+\) overlaps retry_backoff \(crates\/domain\/src\/lib\.rs:\d+\) score \d+(?:\.\d+)?/,
    );
  } finally {
    lookalikeRepo.cleanup();
    copyRepo.cleanup();
  }
});

test("dup_check_respects_reuse_ignore", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    const ignoredCopy = `// reuse-ignore: distinct public name kept for the v2 API\n${RENAMED_COPY_TS}`;
    writeFiles(repo.root, { "ui/src/domain/bytes.ts": ignoredCopy });
    repo.git(["add", "ui/src/domain/bytes.ts"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /REUSE IGNORED new humanFileSize \(ui\/src\/domain\/bytes\.ts:\d+\)/);
    assert.doesNotMatch(res.stdout, /REUSE FAIL/);
  } finally {
    repo.cleanup();
  }
});

test("dup_check_staged_git_show_failure_fails_closed", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    repo.git(["config", "core.quotePath", "true"]);
    writeFiles(repo.root, {
      "ui/src/domain/café.ts": "/** Distinct helper. */\nexport function reverseWordList(input: string): string {\n  return input.split(\" \").reverse().join(\" \");\n}\n",
    });
    repo.git(["add", "ui/src/domain/café.ts"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr, /cannot read staged file|git show|does not exist/i);
  } finally {
    repo.cleanup();
  }
});

const DESTRUCTURED_PANEL_TSX = `export interface AlphaPanelProps { heading: string; rows: { label: string }[]; compact: boolean }

export function AlphaPanel({ heading, rows, compact }: AlphaPanelProps) {
  const normalized = heading.trim().toUpperCase();
  const visibleRows = compact ? rows.slice(0, 3) : rows;
  const summary = visibleRows.map((row) => row.label).join(" | ");
  return \`<section data-heading="\${normalized}"><output>\${summary}</output></section>\`;
}
`;

const RENAMED_DESTRUCTURED_BOX_TS = `export function BetaBox({ title, entries, dense }: BetaBoxProps) {
  const normalized = title.trim().toUpperCase();
  const visibleRows = dense ? entries.slice(0, 3) : entries;
  const summary = visibleRows.map((row) => row.label).join(" | ");
  return \`<section data-heading="\${normalized}"><output>\${summary}</output></section>\`;
}
`;

test("dup_check_flags_renamed_destructured_component", () => {
  const repo = makeRepo({
    ...BASE_FILES,
    "ui/src/components/index.ts":
      'export { Button, type ButtonProps } from "./Button";\nexport { AlphaPanel, type AlphaPanelProps } from "./AlphaPanel";\n',
    "ui/src/components/AlphaPanel.tsx": DESTRUCTURED_PANEL_TSX,
  });
  try {
    generateCatalog(repo.root);
    writeFiles(repo.root, { "ui/src/domain/box.ts": RENAMED_DESTRUCTURED_BOX_TS });
    repo.git(["add", "ui/src/domain/box.ts"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /REUSE FAIL new BetaBox \(ui\/src\/domain\/box\.ts:\d+\) overlaps AlphaPanel \(ui\/src\/components\/AlphaPanel\.tsx:\d+\) score \d+(?:\.\d+)?/,
    );
  } finally {
    repo.cleanup();
  }
});

test("invalid_threshold_fails_closed", () => {
  for (const bad of [NaN, Infinity, -Infinity, 0, -1, "abc", ""]) {
    assert.throws(() => validateThreshold(bad), /finite positive number/);
  }
  assert.equal(validateThreshold("8"), 8);
  assert.throws(() => resolveThreshold({ gated: true, env: { REUSE_DUP_THRESHOLD: "NaN" } }), /finite positive number/);
  assert.equal(resolveThreshold({ gated: true, env: { REUSE_DUP_THRESHOLD: "1000000" } }), REUSE_DUP_THRESHOLD);
  assert.equal(resolveThreshold({ gated: false, env: { REUSE_DUP_THRESHOLD: "12.5" } }), 12.5);
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    writeFiles(repo.root, { "ui/src/domain/bytes.ts": RENAMED_COPY_TS });
    repo.git(["add", "ui/src/domain/bytes.ts"]);
    let res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root, { REUSE_DUP_THRESHOLD: "NaN" });
    assert.equal(res.status, 2, res.stdout + res.stderr);
    assert.match(res.stderr, /finite positive number/);
    res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root, { REUSE_DUP_THRESHOLD: "1000000" });
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /REUSE FAIL new humanFileSize/);
  } finally {
    repo.cleanup();
  }
});

const THRESHOLD_CALIBRATION_CORPUS = [
  {
    name: "renamed_duplicate",
    files: { "ui/src/domain/bytes.ts": RENAMED_COPY_TS },
    recordedScore: 10.52,
    expectFlag: true,
  },
  {
    name: "partial_overlap",
    files: {
      "ui/src/domain/kelvin.ts":
        "/** Format bytes for display. */\nexport function formatKelvin(bytes: number): string {\n  const value = bytes * 2;\n  return `${value.toFixed(1)} ${1} B`;\n}\n",
    },
    recordedScore: 5.39,
    expectFlag: false,
  },
  {
    name: "small_overlap",
    files: {
      "ui/src/domain/one.ts":
        "/** Format a byte size for display. */\nexport function oneByte(bytes: number): string {\n  return `${bytes} B`;\n}\n",
    },
    recordedScore: 3.86,
    expectFlag: false,
  },
  {
    name: "unrelated",
    files: {
      "ui/src/domain/slug.ts":
        "/** Turn a title into a URL slug. */\nexport function slugifyTitle(title: string): string {\n  return title.trim().toLowerCase().replace(/[^a-z0-9]+/g, \"-\").replace(/^-+|-+$/g, \"\");\n}\n",
    },
    recordedScore: 0,
    expectFlag: false,
  },
  {
    name: "self_clone_same_file_excluded",
    files: {
      "ui/src/domain/format.ts": `${FORMAT_BYTES_TS}\n${RENAMED_COPY_TS.replace("humanFileSize", "copyFormatBytes")}`,
    },
    recordedScore: 0,
    expectFlag: false,
  },
];

test("threshold_boundary_corpus", () => {
  const below = [];
  const above = [];
  for (const item of THRESHOLD_CALIBRATION_CORPUS) {
    const repo = makeRepo(BASE_FILES);
    try {
      generateCatalog(repo.root);
      writeFiles(repo.root, item.files);
      for (const rel of Object.keys(item.files)) repo.git(["add", rel]);
      const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root, { REUSE_DEBUG_SCORES: "1" });
      const debugLine = res.stderr.split(/\r?\n/).find((line) => line.startsWith("DEBUG new "));
      assert.ok(debugLine, `${item.name}: missing DEBUG score\n${res.stderr}${res.stdout}`);
      const scoreMatch = debugLine.match(/ top .+ score (\d+(?:\.\d+)?)$/);
      const score = scoreMatch ? Number(scoreMatch[1]) : 0;
      assert.ok(
        Math.abs(score - item.recordedScore) <= 0.01,
        `${item.name}: expected recorded score ${item.recordedScore}, got ${score} (${debugLine})`,
      );
      assert.equal(res.status, item.expectFlag ? 1 : 0, `${item.name}: ${res.stdout}${res.stderr}`);
      if (item.expectFlag) above.push(score);
      else below.push(score);
    } finally {
      repo.cleanup();
    }
  }
  assert.ok(Math.max(...below) < REUSE_DUP_THRESHOLD, `calibration below-threshold max ${Math.max(...below)} must stay < ${REUSE_DUP_THRESHOLD}`);
  assert.ok(Math.min(...above) >= REUSE_DUP_THRESHOLD, `calibration above-threshold min ${Math.min(...above)} must stay >= ${REUSE_DUP_THRESHOLD}`);
});

test("catalog_includes_pub_crate_and_impl_methods", () => {
  const rustSource = `pub(crate) fn shared_helper(value: u32) -> u32 {
    value + 1
}

pub struct Widget;

impl Widget {
    pub(crate) fn build(&self) -> u32 {
        1
    }

    fn private_step(&self) -> u32 {
        2
    }
}

pub(super) fn super_helper() {}

pub const LIMIT: usize = 4;

#[cfg(test)]
fn test_only_helper() {
    assert_eq!(1, 1);
}

#[cfg(test)]
mod test_support {
    fn nested_test_only() {}
}

pub(in crate::domain) fn restricted_helper() {}
`;
  const repo = makeRepo({
    ...BASE_FILES,
    "crates/domain/src/items.rs": rustSource,
  });
  try {
    generateCatalog(repo.root);
    const catalog = JSON.parse(fs.readFileSync(path.join(repo.root, "tools/guards/reuse-catalog.json"), "utf8"));
    const names = new Set(catalog.entries.map((entry) => entry.name));
    for (const expected of ["shared_helper", "build", "private_step", "super_helper", "LIMIT", "restricted_helper", "Widget"]) {
      assert.ok(names.has(expected), `catalog missing ${expected}`);
    }
    assert.ok(!names.has("test_only_helper"), "catalog must exclude #[cfg(test)] item");
    assert.ok(!names.has("nested_test_only"), "catalog must exclude nested #[cfg(test)] module item");
    const limit = catalog.entries.find((entry) => entry.name === "LIMIT");
    assert.equal(limit.kind, "rust-const");
  } finally {
    repo.cleanup();
  }
});

test("dup_check_skips_edits_of_committed_symbols", () => {
  // G11-MOD: a near-duplicate that is ALREADY committed (in the HEAD catalog)
  // and only edited is not a new symbol; the same code added fresh is flagged.
  const repo = makeRepo(BASE_FILES);
  try {
    writeFiles(repo.root, { "ui/src/domain/bytes.ts": RENAMED_COPY_TS });
    generateCatalog(repo.root);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "stock near-duplicate + catalog"]);
    const bytesPath = path.join(repo.root, "ui/src/domain/bytes.ts");
    const original = fs.readFileSync(bytesPath, "utf8");
    // rewrite every line of the existing function (rename the parameter) so the
    // whole body is "added" in the diff, as a real refactor of a component is.
    const edited = original.replace(/\bbytes\b/g, "sizeInBytes");
    assert.notEqual(edited, original, "fixture must change the definition line");
    fs.writeFileSync(bytesPath, edited);
    repo.git(["add", "ui/src/domain/bytes.ts"]);
    let res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    writeFiles(repo.root, { "ui/src/domain/bytes2.ts": RENAMED_COPY_TS.replace("humanFileSize", "readableFileSize") });
    repo.git(["add", "ui/src/domain/bytes2.ts"]);
    res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /REUSE FAIL new readableFileSize/);
  } finally {
    repo.cleanup();
  }
});

test("reuse_local_jsx_const_is_not_a_symbol", () => {
  const repo = makeRepo({
    ...BASE_FILES,
    "ui/src/domain/Widget.tsx": "export function Widget() {\n  return <section />;\n}\n",
  });
  try {
    generateCatalog(repo.root);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "catalog"]);
    writeFiles(repo.root, {
      "ui/src/domain/Widget.tsx": [
        "export function Widget() {",
        "  const icon = (<svg viewBox=\"0 0 24 24\"><path d=\"M0 0h24v24H0z\" /></svg>);",
        "  const label = <span>hi</span>;",
        "  return <section>{icon}{label}</section>;",
        "}",
        "",
      ].join("\n"),
    });
    repo.git(["add", "ui/src/domain/Widget.tsx"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--staged"], repo.root);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /dup-check: 0 new symbol/);
    assert.doesNotMatch(res.stdout, /REUSE FAIL new icon/);
  } finally {
    repo.cleanup();
  }
});

test("reuse_top_level_arrow_still_detected", () => {
  const repo = makeRepo({
    ...BASE_FILES,
    "ui/src/domain/Placeholder.tsx": "export function Placeholder() {\n  return <div />;\n}\n",
  });
  try {
    generateCatalog(repo.root);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "catalog"]);
    writeFiles(repo.root, {
      "ui/src/domain/ArrowPanel.tsx": [
        "export const ArrowPanel = ({ title }: { title: string }) => {",
        "  return <section>{title}</section>;",
        "};",
        "",
      ].join("\n"),
    });
    repo.git(["add", "ui/src/domain/ArrowPanel.tsx"]);
    const res = runScript(
      REUSE_SCRIPT,
      ["dup-check", "--staged"],
      repo.root,
      { REUSE_DEBUG_SCORES: "1" },
    );
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr, /DEBUG new ArrowPanel \(ui\/src\/domain\/ArrowPanel\.tsx:1\)/);
    assert.match(res.stdout, /dup-check: 1 new symbol/);
  } finally {
    repo.cleanup();
  }
});

test("dup_check_base_flags_committed_multi_commit_duplicate", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "catalog"]);
    const base = repo.git(["rev-parse", "HEAD"]).stdout.trim();
    writeFiles(repo.root, { "ui/src/domain/bytes.ts": RENAMED_COPY_TS });
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "feat: add duplicate"]);
    writeFiles(repo.root, { "ui/src/domain/slug.ts": "/** Slug. */\nexport function slug(s: string) { return s; }\n" });
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "chore: unrelated follow-up"]);
    assert.equal(fs.existsSync(path.join(repo.root, "ui/src/domain/bytes.ts")), true);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--base", base], repo.root);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /REUSE FAIL new humanFileSize/);
  } finally {
    repo.cleanup();
  }
});

test("dup_check_base_handles_committed_rename", () => {
  const repo = makeRepo(BASE_FILES);
  try {
    generateCatalog(repo.root);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "catalog"]);
    const base = repo.git(["rev-parse", "HEAD"]).stdout.trim();
    repo.git(["mv", "ui/src/domain/format.ts", "ui/src/domain/formatting.ts"]);
    const renamedPath = path.join(repo.root, "ui/src/domain/formatting.ts");
    const edited = fs
      .readFileSync(renamedPath, "utf8")
      .replace("export function formatBytes(", "export function formatBytes (");
    fs.writeFileSync(renamedPath, edited);
    repo.git(["add", "-A"]);
    repo.git(["commit", "-qm", "refactor: rename format module"]);
    const res = runScript(REUSE_SCRIPT, ["dup-check", "--base", base], repo.root);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.doesNotMatch(res.stdout, /REUSE FAIL/);
  } finally {
    repo.cleanup();
  }
});
