import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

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
