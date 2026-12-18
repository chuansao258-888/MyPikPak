import test from "node:test";
import assert from "node:assert/strict";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import {
  cleanupArchivedBase,
  comparePngBuffers,
  createNodeModulesJunction,
  createVisualWorkDir,
  decodePng,
  encodePng,
  evaluateAndWriteShots,
  parseArgs,
  removeJunctionSafely,
} from "../visual/compare.mjs";

// Never inherit a caller's git hook environment from a git hook/test runner.
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

function makeRgba(width, height, fill = [10, 20, 30, 255]) {
  const data = new Uint8Array(width * height * 4);
  for (let index = 0; index < width * height; index += 1) {
    data[index * 4] = fill[0];
    data[index * 4 + 1] = fill[1];
    data[index * 4 + 2] = fill[2];
    data[index * 4 + 3] = fill[3];
  }
  return data;
}

function setPixel(data, width, x, y, rgba) {
  const offset = (y * width + x) * 4;
  data[offset] = rgba[0];
  data[offset + 1] = rgba[1];
  data[offset + 2] = rgba[2];
  data[offset + 3] = rgba[3];
}

test("visual-change passes identical captures and fails on a changed pixel with base/current/diff artifacts", () => {
  const baseData = makeRgba(6, 4);
  const changedData = makeRgba(6, 4);
  setPixel(changedData, 6, 2, 1, [200, 40, 10, 255]);
  const basePng = encodePng(6, 4, baseData);
  const changedPng = encodePng(6, 4, changedData);

  const dir = mkdtempSync(path.join(tmpdir(), "visual-change-"));
  try {
    const clean = evaluateAndWriteShots({
      outDir: path.join(dir, "clean"),
      pairs: [{ name: "login-1440x900", basePng, currentPng: Buffer.from(basePng) }],
    });
    assert.equal(clean.ok, true);
    assert.equal(clean.results[0].drifted, false);
    assert.equal(clean.results[0].diffPixels, 0);
    assert.equal(clean.results[0].boundingBox, null);
    for (const layer of ["base", "current", "diff"]) {
      assert.equal(existsSync(path.join(dir, "clean", layer, "login-1440x900.png")), true);
    }

    const drift = evaluateAndWriteShots({
      outDir: path.join(dir, "drift"),
      pairs: [{ name: "files-980x720", basePng, currentPng: changedPng }],
    });
    assert.equal(drift.ok, false);
    assert.equal(drift.results[0].drifted, true);
    assert.equal(drift.results[0].diffPixels, 1);
    assert.equal(drift.results[0].totalPixels, 24);
    assert.deepEqual(drift.results[0].boundingBox, { x: 2, y: 1, width: 1, height: 1 });
    assert.equal(drift.results[0].maxChannelDelta, 190);
    assert.deepEqual(readFileSync(path.join(dir, "drift", "base", "files-980x720.png")), basePng);
    assert.deepEqual(readFileSync(path.join(dir, "drift", "current", "files-980x720.png")), changedPng);

    const diffPng = decodePng(readFileSync(path.join(dir, "drift", "diff", "files-980x720.png")));
    assert.equal(diffPng.width, 6);
    assert.equal(diffPng.height, 4);
    const offset = (1 * 6 + 2) * 4;
    assert.deepEqual(Array.from(diffPng.data.slice(offset, offset + 4)), [255, 0, 0, 255]);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("visual-change honours thresholds, channel tolerance and dimension mismatches", () => {
  const baseData = makeRgba(4, 4);
  const nearData = makeRgba(4, 4);
  setPixel(nearData, 4, 0, 0, [12, 21, 30, 255]);
  const basePng = encodePng(4, 4, baseData);
  const nearPng = encodePng(4, 4, nearData);

  const exact = comparePngBuffers(basePng, nearPng);
  assert.equal(exact.drifted, true);
  assert.equal(exact.diffPixels, 1);

  const tolerant = comparePngBuffers(basePng, nearPng, { channelTolerance: 2 });
  assert.equal(tolerant.drifted, false);
  assert.equal(tolerant.diffPixels, 0);

  const allowed = comparePngBuffers(basePng, nearPng, { maxDiffPixels: 1 });
  assert.equal(allowed.drifted, false);
  assert.equal(allowed.diffPixels, 1);

  const ratioAllowed = comparePngBuffers(basePng, nearPng, { maxDiffPixelRatio: 0.1 });
  assert.equal(ratioAllowed.drifted, false);

  const bigger = encodePng(5, 4, makeRgba(5, 4));
  const mismatch = comparePngBuffers(basePng, bigger);
  assert.equal(mismatch.drifted, true);
  assert.equal(mismatch.dimensionMismatch, true);
  assert.equal(mismatch.baseWidth, 4);
  assert.equal(mismatch.currentWidth, 5);
  assert.equal(mismatch.diffPixels, 16);
  assert.equal(decodePng(mismatch.diffImage).width, 4);
});

test("visual-change PNG round-trip preserves RGBA pixels", () => {
  const width = 5;
  const height = 3;
  const data = makeRgba(width, height);
  setPixel(data, width, 4, 2, [1, 2, 3, 4]);
  setPixel(data, width, 0, 0, [255, 128, 0, 255]);
  const decoded = decodePng(encodePng(width, height, data));
  assert.equal(decoded.width, width);
  assert.equal(decoded.height, height);
  assert.deepEqual(Array.from(decoded.data), Array.from(data));
});

test("visual-change parseArgs requires BASE_SHA and accepts --out-dir", () => {
  assert.deepEqual(parseArgs(["abc123", "--out-dir", "tmp-shots"]), { baseSha: "abc123", outDir: "tmp-shots" });
  assert.throws(() => parseArgs([]), /usage: node tools\/visual\/compare\.mjs BASE_SHA/);
  assert.throws(() => parseArgs(["--unknown"]), /unknown option/);
  assert.throws(() => parseArgs(["abc123", "def456"]), /unexpected argument/);
});

test("visual-change junction cleanup removes only the link and keeps node_modules intact (PK012)", () => {
  const root = mkdtempSync(path.join(tmpdir(), "visual-junction-"));
  const target = path.join(root, "node_modules");
  const sentinel = path.join(target, "vitest", "vitest.mjs");
  const baseDir = path.join(root, "base");
  const link = path.join(baseDir, "ui", "node_modules");
  try {
    mkdirSync(path.dirname(sentinel), { recursive: true });
    writeFileSync(sentinel, "keep-me", "utf8");
    mkdirSync(path.join(baseDir, "ui", "dist", "preview"), { recursive: true });
    writeFileSync(path.join(baseDir, "ui", "dist", "preview", "index.html"), "<!doctype html>", "utf8");

    createNodeModulesJunction(target, link);
    assert.equal(existsSync(sentinel), true);
    assert.equal(existsSync(link), true);
    cleanupArchivedBase(baseDir);
    assert.equal(existsSync(baseDir), false);
    assert.equal(readFileSync(sentinel, "utf8"), "keep-me");
    assert.equal(existsSync(path.join(target, "vitest", "vitest.mjs")), true);
  } finally {
    try {
      removeJunctionSafely(link);
    } catch {
      // already removed with baseDir
    }
    rmSync(root, { recursive: true, force: true });
  }
});

test("visual-change work dir is canonical when TEMP is reached through an alias (8.3 short path / junction)", () => {
  const root = realpathSync.native(mkdtempSync(path.join(tmpdir(), "visual-alias-")));
  const real = path.join(root, "a-long-real-temp-directory");
  const alias = path.join(root, "alias");
  try {
    mkdirSync(real);
    symlinkSync(real, alias, process.platform === "win32" ? "junction" : "dir");
    const workDir = createVisualWorkDir(alias);
    assert.equal(path.dirname(workDir), real);
    assert.equal(realpathSync.native(workDir), workDir);
  } finally {
    removeJunctionSafely(alias);
    rmSync(root, { recursive: true, force: true });
  }
});

test("visual-change junction cleanup refuses to delete a real directory", () => {
  const root = mkdtempSync(path.join(tmpdir(), "visual-real-dir-"));
  const baseDir = path.join(root, "base");
  const link = path.join(baseDir, "ui", "node_modules");
  const sentinel = path.join(link, "keep.txt");
  try {
    mkdirSync(link, { recursive: true });
    writeFileSync(sentinel, "keep", "utf8");
    assert.throws(() => removeJunctionSafely(link), /refusing to remove non-junction path/);
    assert.throws(() => cleanupArchivedBase(baseDir), /refusing to remove non-junction path/);
    assert.equal(readFileSync(sentinel, "utf8"), "keep");
    assert.equal(existsSync(baseDir), true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
