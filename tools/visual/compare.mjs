#!/usr/bin/env node
// CI03 headless visual regression:
//   node tools/visual/compare.mjs BASE_SHA
// Archives BASE_SHA (same-day git base), builds both preview bundles with npm,
// screenshots representative deterministic app states at 1440x900 and 980x720
// with Playwright headless, writes .shots/{base,current,diff}, and exits 1 on drift.
// No new dependencies; PNG decode/encode uses node:zlib.

import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { spawnSync } from "node:child_process";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { resolveVisualBase } from "./approved.mjs";

export const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
export const DEFAULT_OUT_DIR = path.join(REPO_ROOT, ".shots");
export const VIEWPORTS = Object.freeze([
  Object.freeze({ width: 1440, height: 900 }),
  Object.freeze({ width: 980, height: 720 }),
]);
const FIXED_CLOCK = new Date("2026-11-22T20:00:00+08:00");
const PNG_SIGNATURE = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

function previewUrl(scenario) {
  return `/?scenario=${scenario}&chrome=hidden&delayMs=0&rm=1`;
}

async function signIn(page, heading = "全部文件") {
  await page.getByRole("button", { name: "使用 Google 登录" }).click();
  await page.getByRole("heading", { name: heading, exact: true }).waitFor({ state: "visible", timeout: 15_000 });
  await page.getByRole("option").first().waitFor({ state: "visible", timeout: 15_000 });
}

export const STATES = Object.freeze([
  {
    name: "login",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("normal")}`, { waitUntil: "load" });
      await page.getByRole("button", { name: "使用 Google 登录" }).waitFor({ state: "visible", timeout: 15_000 });
    },
  },
  {
    name: "files",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("m7a")}`, { waitUntil: "load" });
      await signIn(page);
      await page.locator(".mp-files-root .mp-filter-chip").first().waitFor({ state: "visible", timeout: 10_000 });
    },
  },
  {
    name: "transfers",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("m5a-uploads")}`, { waitUntil: "load" });
      await signIn(page);
      await page.getByRole("navigation").getByRole("button", { name: "传输", exact: true }).click();
      await page.getByRole("heading", { name: "传输", exact: true }).waitFor({ state: "visible", timeout: 10_000 });
      await page.locator(".mp-transfers-page .mp-filter-chip").first().waitFor({ state: "visible", timeout: 10_000 });
    },
  },
  {
    name: "library",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("library")}`, { waitUntil: "load" });
      await signIn(page);
      await page.getByRole("button", { name: "影库", exact: true }).click();
      await page.getByRole("heading", { name: "影库", exact: true }).waitFor({ state: "visible", timeout: 15_000 });
      await page.getByTestId("library-content-panel").waitFor({ state: "visible", timeout: 10_000 });
      await page.getByRole("button", { name: /从云盘导入/ }).waitFor({ state: "visible", timeout: 10_000 });
    },
  },
  {
    name: "shares",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("share-lifecycle")}`, { waitUntil: "load" });
      await signIn(page);
      await page.getByRole("navigation").getByRole("button", { name: "我的分享", exact: true }).click();
      await page.getByRole("heading", { name: "我的分享", exact: true }).waitFor({ state: "visible", timeout: 10_000 });
      const table = page.getByRole("table", { name: "分享列表" });
      await table.waitFor({ state: "visible", timeout: 10_000 });
      await table.getByRole("row").first().waitFor({ state: "visible", timeout: 10_000 });
    },
  },
  {
    name: "settings",
    async setup(page, origin) {
      await page.goto(`${origin}${previewUrl("m7b")}`, { waitUntil: "load" });
      await signIn(page);
      const viewport = page.viewportSize();
      if (viewport.width <= 1120) await page.setViewportSize({ ...viewport, width: 1440 });
      await page.getByRole("button", { name: "设置" }).click();
      await page.setViewportSize(viewport);
      await page.getByRole("dialog", { name: "设置" }).waitFor({ state: "visible", timeout: 10_000 });
    },
  },
]);

export async function settlePage(page) {
  await page.evaluate(async () => {
    if (document.fonts?.ready) await document.fonts.ready;
    const images = Array.from(document.images).filter(image => image.complete);
    await Promise.all(images.map((image) => (image.decode ? image.decode().catch(() => undefined) : Promise.resolve())));
    const animations = typeof document.getAnimations === "function" ? document.getAnimations() : [];
    await Promise.race([
      Promise.allSettled(animations.map((animation) => animation.finished)),
      new Promise((resolve) => setTimeout(resolve, 1000)),
    ]);
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
  await page.waitForLoadState("networkidle", { timeout: 5000 }).catch(() => undefined);
}

export function parseArgs(argv) {
  let baseSha;
  let outDir;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === "--help" || arg === "-h") return { help: true };
    if (arg === "--out-dir") {
      const value = argv[index + 1];
      if (!value) throw new Error("missing value for --out-dir");
      outDir = value;
      index += 1;
      continue;
    }
    if (arg.startsWith("-")) throw new Error(`unknown option ${arg}`);
    if (baseSha) throw new Error(`unexpected argument ${arg}`);
    baseSha = arg;
  }
  if (!baseSha) {
    throw new Error("usage: node tools/visual/compare.mjs BASE_SHA [--out-dir DIR]");
  }
  return { baseSha, outDir };
}

// ---------------------------------------------------------------------------
// Minimal PNG codec (8-bit RGB/RGBA/gray, non-interlaced; node:zlib only)

const CRC_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n += 1) {
    let c = n;
    for (let k = 0; k < 8; k += 1) c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buffer) {
  let crc = 0xffffffff;
  for (let index = 0; index < buffer.length; index += 1) {
    crc = CRC_TABLE[(crc ^ buffer[index]) & 0xff] ^ (crc >>> 8);
  }
  return (crc ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32BE(data.length, 0);
  const typeBuffer = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuffer, data])), 0);
  return Buffer.concat([length, typeBuffer, data, crc]);
}

export function encodePng(width, height, rgba) {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0) {
    throw new Error(`invalid PNG dimensions ${width}x${height}`);
  }
  if (!(rgba instanceof Uint8Array) || rgba.length < width * height * 4) {
    throw new Error("encodePng expects width*height*4 RGBA bytes");
  }
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y += 1) {
    const rowStart = y * (stride + 1);
    raw[rowStart] = 0;
    Buffer.from(rgba.buffer, rgba.byteOffset + y * stride, stride).copy(raw, rowStart + 1);
  }
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;
  const idat = zlib.deflateSync(raw, { level: 6 });
  return Buffer.concat([
    PNG_SIGNATURE,
    pngChunk("IHDR", ihdr),
    pngChunk("IDAT", idat),
    pngChunk("IEND", Buffer.alloc(0)),
  ]);
}

function inflateRow(filter, source, rowStart, current, previous, bpp) {
  const length = current.length;
  if (filter === 0) {
    for (let x = 0; x < length; x += 1) current[x] = source[rowStart + 1 + x];
    return;
  }
  if (filter === 1) {
    for (let x = 0; x < length; x += 1) {
      const left = x >= bpp ? current[x - bpp] : 0;
      current[x] = (source[rowStart + 1 + x] + left) & 0xff;
    }
    return;
  }
  if (filter === 2) {
    for (let x = 0; x < length; x += 1) current[x] = (source[rowStart + 1 + x] + previous[x]) & 0xff;
    return;
  }
  if (filter === 3) {
    for (let x = 0; x < length; x += 1) {
      const left = x >= bpp ? current[x - bpp] : 0;
      current[x] = (source[rowStart + 1 + x] + ((left + previous[x]) >> 1)) & 0xff;
    }
    return;
  }
  if (filter === 4) {
    for (let x = 0; x < length; x += 1) {
      const left = x >= bpp ? current[x - bpp] : 0;
      const up = previous[x];
      const upLeft = x >= bpp ? previous[x - bpp] : 0;
      const estimate = left + up - upLeft;
      const pa = Math.abs(estimate - left);
      const pb = Math.abs(estimate - up);
      const pc = Math.abs(estimate - upLeft);
      const predictor = pa <= pb && pa <= pc ? left : pb <= pc ? up : upLeft;
      current[x] = (source[rowStart + 1 + x] + predictor) & 0xff;
    }
    return;
  }
  throw new Error(`unsupported PNG filter ${filter}`);
}

export function decodePng(input) {
  const buffer = Buffer.isBuffer(input) ? input : Buffer.from(input);
  if (buffer.length < 8 || !buffer.subarray(0, 8).equals(PNG_SIGNATURE)) {
    throw new Error("not a PNG file");
  }
  let offset = 8;
  let width = 0;
  let height = 0;
  let bitDepth = 0;
  let colorType = 0;
  let interlace = 0;
  const idatParts = [];
  while (offset + 8 <= buffer.length) {
    const length = buffer.readUInt32BE(offset);
    const type = buffer.toString("ascii", offset + 4, offset + 8);
    const dataStart = offset + 8;
    if (dataStart + length + 4 > buffer.length) throw new Error("truncated PNG chunk");
    const data = buffer.subarray(dataStart, dataStart + length);
    if (type === "IHDR") {
      if (data.length < 13) throw new Error("invalid PNG IHDR");
      width = data.readUInt32BE(0);
      height = data.readUInt32BE(4);
      bitDepth = data[8];
      colorType = data[9];
      if (data[10] !== 0 || data[11] !== 0) throw new Error("unsupported PNG compression/filter");
      interlace = data[12];
    } else if (type === "IDAT") {
      idatParts.push(data);
    } else if (type === "IEND") {
      offset = dataStart + length + 4;
      break;
    }
    offset = dataStart + length + 4;
  }
  if (!width || !height) throw new Error("PNG has no IHDR");
  if (bitDepth !== 8) throw new Error(`unsupported PNG bit depth ${bitDepth}`);
  if (interlace !== 0) throw new Error("interlaced PNG is not supported");
  const channels = { 0: 1, 2: 3, 4: 2, 6: 4 }[colorType];
  if (!channels) throw new Error(`unsupported PNG color type ${colorType}`);
  const inflated = zlib.inflateSync(Buffer.concat(idatParts));
  const stride = width * channels;
  if (inflated.length < (stride + 1) * height) throw new Error("truncated PNG image data");
  const rgba = new Uint8Array(width * height * 4);
  let previous = new Uint8Array(stride);
  for (let y = 0; y < height; y += 1) {
    const rowStart = y * (stride + 1);
    const current = new Uint8Array(stride);
    inflateRow(inflated[rowStart], inflated, rowStart, current, previous, channels);
    for (let x = 0; x < width; x += 1) {
      const source = x * channels;
      const target = (y * width + x) * 4;
      if (colorType === 6) {
        rgba[target] = current[source];
        rgba[target + 1] = current[source + 1];
        rgba[target + 2] = current[source + 2];
        rgba[target + 3] = current[source + 3];
      } else if (colorType === 2) {
        rgba[target] = current[source];
        rgba[target + 1] = current[source + 1];
        rgba[target + 2] = current[source + 2];
        rgba[target + 3] = 255;
      } else if (colorType === 0) {
        rgba[target] = current[source];
        rgba[target + 1] = current[source];
        rgba[target + 2] = current[source];
        rgba[target + 3] = 255;
      } else {
        rgba[target] = current[source];
        rgba[target + 1] = current[source];
        rgba[target + 2] = current[source];
        rgba[target + 3] = current[source + 1];
      }
    }
    previous = current;
  }
  return { width, height, data: rgba, colorType, bitDepth };
}

/**
 * Compare two PNG buffers pixel-by-pixel. Returns a red-highlighted diff PNG
 * and drift statistics; `drifted` is true only when both thresholds are exceeded
 * (defaults: 0 => any differing pixel fails).
 */
export function comparePngBuffers(baseBuffer, currentBuffer, options = {}) {
  const channelTolerance = options.channelTolerance ?? 0;
  const maxDiffPixels = options.maxDiffPixels ?? 0;
  const maxDiffPixelRatio = options.maxDiffPixelRatio ?? 0;
  const base = decodePng(baseBuffer);
  const current = decodePng(currentBuffer);

  if (base.width !== current.width || base.height !== current.height) {
    const totalPixels = base.width * base.height;
    const diffData = new Uint8Array(totalPixels * 4);
    for (let index = 0; index < totalPixels; index += 1) {
      diffData[index * 4] = 255;
      diffData[index * 4 + 1] = 0;
      diffData[index * 4 + 2] = 0;
      diffData[index * 4 + 3] = 255;
    }
    return {
      width: base.width,
      height: base.height,
      baseWidth: base.width,
      baseHeight: base.height,
      currentWidth: current.width,
      currentHeight: current.height,
      dimensionMismatch: true,
      diffPixels: totalPixels,
      totalPixels,
      ratio: 1,
      boundingBox: { x: 0, y: 0, width: base.width, height: base.height },
      maxChannelDelta: 255,
      drifted: true,
      diffImage: encodePng(base.width, base.height, diffData),
    };
  }

  const { width, height } = base;
  const totalPixels = width * height;
  const baseData = base.data;
  const currentData = current.data;
  const diffData = new Uint8Array(totalPixels * 4);
  let diffPixels = 0;
  let maxChannelDelta = 0;
  let minX = width;
  let minY = height;
  let maxX = -1;
  let maxY = -1;

  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const offset = (y * width + x) * 4;
      let delta = 0;
      for (let channel = 0; channel < 4; channel += 1) {
        const value = Math.abs(baseData[offset + channel] - currentData[offset + channel]);
        if (value > delta) delta = value;
      }
      if (delta > maxChannelDelta) maxChannelDelta = delta;
      if (delta > channelTolerance) {
        diffPixels += 1;
        if (x < minX) minX = x;
        if (y < minY) minY = y;
        if (x > maxX) maxX = x;
        if (y > maxY) maxY = y;
        diffData[offset] = 255;
        diffData[offset + 1] = 0;
        diffData[offset + 2] = 0;
        diffData[offset + 3] = 255;
      } else {
        const luminance = Math.round(
          (0.299 * baseData[offset] + 0.587 * baseData[offset + 1] + 0.114 * baseData[offset + 2]) * 0.3 + 255 * 0.7,
        );
        diffData[offset] = luminance;
        diffData[offset + 1] = luminance;
        diffData[offset + 2] = luminance;
        diffData[offset + 3] = 255;
      }
    }
  }

  const ratio = totalPixels === 0 ? 0 : diffPixels / totalPixels;
  const drifted = diffPixels > maxDiffPixels && ratio > maxDiffPixelRatio;
  const boundingBox = diffPixels > 0
    ? { x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1 }
    : null;
  return {
    width,
    height,
    baseWidth: width,
    baseHeight: height,
    currentWidth: width,
    currentHeight: height,
    dimensionMismatch: false,
    diffPixels,
    totalPixels,
    ratio,
    boundingBox,
    maxChannelDelta,
    drifted,
    diffImage: encodePng(width, height, diffData),
  };
}

function safeShotName(name) {
  return path.basename(name).replace(/[^\w.-]/g, "_");
}

/**
 * Write base/current/diff artifacts for every captured pair and return the
 * aggregate pass/fail report. Used by main() and by the visual-change tests.
 */
export function evaluateAndWriteShots({ outDir = DEFAULT_OUT_DIR, pairs, options = {} }) {
  const dirs = {
    base: path.join(outDir, "base"),
    current: path.join(outDir, "current"),
    diff: path.join(outDir, "diff"),
  };
  for (const dir of Object.values(dirs)) fs.mkdirSync(dir, { recursive: true });
  const results = [];
  for (const pair of pairs) {
    const fileName = `${safeShotName(pair.name)}.png`;
    fs.writeFileSync(path.join(dirs.base, fileName), pair.basePng);
    fs.writeFileSync(path.join(dirs.current, fileName), pair.currentPng);
    const result = comparePngBuffers(pair.basePng, pair.currentPng, options);
    fs.writeFileSync(path.join(dirs.diff, fileName), result.diffImage);
    results.push({ name: pair.name, ...result });
  }
  return { ok: results.every((result) => !result.drifted), results };
}

// ---------------------------------------------------------------------------
// Git archive + npm build + node_modules junction (PK012: never recursively
// delete a junction or its target).

function runCommand(command, args, options = {}) {
  const result = spawnSync(command, args, {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    ...options,
  });
  if (result.error) throw new Error(`${command} failed: ${result.error.message}`);
  return result;
}

function runGit(args, cwd = REPO_ROOT) {
  const result = runCommand("git", ["-C", cwd, ...args]);
  if (result.status !== 0) {
    throw new Error(`git ${args.join(" ")} exited ${result.status}: ${(result.stderr || result.stdout || "").trim().slice(-2000)}`);
  }
  return result;
}

function runNpmBuild(uiDir) {
  const result = process.platform === "win32"
    ? runCommand(process.env.ComSpec || "cmd.exe", ["/d", "/s", "/c", "npm run build:preview"], {
      cwd: uiDir,
      timeout: 300_000,
    })
    : runCommand("npm", ["run", "build:preview"], {
      cwd: uiDir,
      timeout: 300_000,
    });
  if (result.status !== 0) {
    throw new Error(`npm run build:preview failed in ${uiDir} (exit ${result.status}): ${(result.stderr || result.stdout || "").trim().slice(-4000)}`);
  }
}

export function createNodeModulesJunction(target, link) {
  const absoluteTarget = path.resolve(target);
  const absoluteLink = path.resolve(link);
  if (!fs.existsSync(absoluteTarget)) {
    throw new Error(`ui/node_modules missing at ${absoluteTarget}; run npm --prefix ui ci first`);
  }
  fs.mkdirSync(path.dirname(absoluteLink), { recursive: true });
  fs.symlinkSync(absoluteTarget, absoluteLink, process.platform === "win32" ? "junction" : "dir");
  return absoluteLink;
}

/** Remove only a symlink/junction link; never recurse into its target. */
export function removeJunctionSafely(link) {
  const absoluteLink = path.resolve(link);
  let stat;
  try {
    stat = fs.lstatSync(absoluteLink);
  } catch (error) {
    if (error.code === "ENOENT") return false;
    throw error;
  }
  if (!stat.isSymbolicLink()) {
    let linkTarget;
    if (process.platform === "win32") {
      try {
        linkTarget = fs.readlinkSync(absoluteLink);
      } catch {
        linkTarget = undefined;
      }
    }
    if (!linkTarget) throw new Error(`refusing to remove non-junction path ${absoluteLink}`);
  }
  if (process.platform === "win32") {
    try {
      fs.rmdirSync(absoluteLink);
    } catch (error) {
      if (error.code === "ENOENT") return false;
      // Some filesystem providers expose junctions to unlink instead of rmdir.
      try {
        fs.unlinkSync(absoluteLink);
      } catch {
        throw error;
      }
    }
  } else {
    fs.unlinkSync(absoluteLink);
  }
  return true;
}

function pathExists(target) {
  try {
    fs.lstatSync(target);
    return true;
  } catch (error) {
    if (error.code === "ENOENT") return false;
    throw error;
  }
}

/** Remove an archived base tree after unlinking its node_modules junction first (PK012). */
export function cleanupArchivedBase(baseDir) {
  if (!fs.existsSync(baseDir)) return;
  const junction = path.join(baseDir, "ui", "node_modules");
  if (pathExists(junction)) removeJunctionSafely(junction);
  if (pathExists(junction)) {
    throw new Error(`refusing recursive delete: junction still present at ${junction}`);
  }
  fs.rmSync(baseDir, { recursive: true, force: true });
}

function extractArchive(baseSha, tarPath, zipPath, destDir) {
  const tarResult = spawnSync("tar", ["-xf", tarPath, "-C", destDir], { encoding: "utf8" });
  if (!tarResult.error && tarResult.status === 0) return;
  if (process.platform !== "win32") {
    throw new Error(`tar extraction failed: ${(tarResult.stderr || tarResult.error?.message || "").trim()}`);
  }
  runGit(["archive", "--format=zip", `--output=${zipPath}`, baseSha]);
  const escape = (value) => value.replaceAll("'", "''");
  const result = runCommand("powershell.exe", [
    "-NoProfile",
    "-Command",
    `Expand-Archive -LiteralPath '${escape(zipPath)}' -DestinationPath '${escape(destDir)}' -Force`,
  ]);
  if (result.status !== 0) {
    throw new Error(`zip extraction failed: ${(result.stderr || result.stdout || "").trim().slice(-2000)}`);
  }
}

/**
 * Windows runners expose TEMP as an 8.3 short path (RUNNER~1) while Vite resolves the
 * long real path for its root, so the emitted HTML name became a "../" escape. Always
 * build from the canonical path.
 */
export function createVisualWorkDir(tmpRoot = os.tmpdir()) {
  return fs.realpathSync.native(fs.mkdtempSync(path.join(tmpRoot, "mypikpak-visual-")));
}

export function archiveBaseCommit(baseSha, workDir) {
  runGit(["rev-parse", "--verify", `${baseSha}^{commit}`]);
  fs.mkdirSync(workDir, { recursive: true });
  const tarPath = path.join(workDir, "base-ui.tar");
  const zipPath = path.join(workDir, "base-ui.zip");
  runGit(["archive", "--format=tar", `--output=${tarPath}`, baseSha]);
  const baseDir = path.join(workDir, "base");
  fs.mkdirSync(baseDir, { recursive: true });
  extractArchive(baseSha, tarPath, zipPath, baseDir);
  if (!fs.existsSync(path.join(baseDir, "ui", "vite.config.ts"))) {
    throw new Error(`archived base ${baseSha} did not contain ui/vite.config.ts`);
  }
  return baseDir;
}

// ---------------------------------------------------------------------------
// Static preview server

const MIME_TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json; charset=utf-8",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".jpeg": "image/jpeg",
  ".webp": "image/webp",
  ".gif": "image/gif",
  ".ico": "image/x-icon",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
  ".ttf": "font/ttf",
  ".map": "application/json; charset=utf-8",
};

export function startStaticServer(rootDir) {
  const absoluteRoot = path.resolve(rootDir);
  return new Promise((resolve, reject) => {
    const server = http.createServer((request, response) => {
      try {
        const url = new URL(request.url ?? "/", "http://127.0.0.1");
        let pathname;
        try {
          pathname = decodeURIComponent(url.pathname);
        } catch {
          response.writeHead(400);
          response.end("bad request");
          return;
        }
        const relative = path.posix.normalize(pathname).replace(/^\/+/, "");
        if (relative.startsWith("..")) {
          response.writeHead(403);
          response.end("forbidden");
          return;
        }
        let filePath = path.join(absoluteRoot, relative);
        if (!filePath.startsWith(absoluteRoot + path.sep) && filePath !== absoluteRoot) {
          response.writeHead(403);
          response.end("forbidden");
          return;
        }
        let stat;
        try {
          stat = fs.statSync(filePath);
        } catch {
          stat = null;
        }
        if (!stat) {
          // SPA fallback for extension-less routes; assets still 404.
          if (!path.extname(relative)) {
            filePath = path.join(absoluteRoot, "index.html");
            try {
              stat = fs.statSync(filePath);
            } catch {
              stat = null;
            }
          }
        }
        if (stat?.isDirectory()) {
          filePath = path.join(filePath, "index.html");
          try {
            stat = fs.statSync(filePath);
          } catch {
            stat = null;
          }
        }
        if (!stat || !stat.isFile()) {
          response.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
          response.end("not found");
          return;
        }
        response.writeHead(200, {
          "content-type": MIME_TYPES[path.extname(filePath).toLowerCase()] ?? "application/octet-stream",
          "cache-control": "no-store",
        });
        const stream = fs.createReadStream(filePath);
        stream.on("error", () => {
          response.destroy();
        });
        stream.pipe(response);
      } catch (error) {
        response.writeHead(500, { "content-type": "text/plain; charset=utf-8" });
        response.end(error instanceof Error ? error.message : "server error");
      }
    });
    server.on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      const port = typeof address === "object" && address ? address.port : 0;
      resolve({
        url: `http://127.0.0.1:${port}`,
        close: () => new Promise((closeResolve) => server.close(() => closeResolve())),
      });
    });
  });
}

// ---------------------------------------------------------------------------
// Playwright capture

function loadPlaywright() {
  const require = createRequire(path.join(REPO_ROOT, "ui", "package.json"));
  try {
    const playwright = require("@playwright/test");
    if (!playwright.chromium) throw new Error("chromium export missing");
    return playwright;
  } catch (error) {
    throw new Error(`@playwright/test is not available from ui/node_modules (${error.message}); run npm --prefix ui ci`);
  }
}

async function captureState(browser, origin, state, viewport) {
  const context = await browser.newContext({
    viewport: { width: viewport.width, height: viewport.height },
    deviceScaleFactor: 1,
    locale: "zh-CN",
    timezoneId: "Asia/Shanghai",
    reducedMotion: "reduce",
    colorScheme: "light",
  });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(10000);
    const pageErrors = [];
    page.on("pageerror", (error) => pageErrors.push(error));
    await page.clock.setFixedTime(FIXED_CLOCK);
    await state.setup(page, origin);
    await settlePage(page);
    // Force a complete repaint after navigation and dialog compositing settle.
    await page.evaluate(async () => {
      document.documentElement.style.visibility = "hidden";
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      document.documentElement.style.removeProperty("visibility");
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    });
    if (pageErrors.length > 0) {
      throw new Error(`${state.name} at ${viewport.width}x${viewport.height}: ${pageErrors.map((error) => error.message).join("; ")}`);
    }
    return await page.screenshot({ type: "png", animations: "disabled", caret: "hide" });
  } finally {
    await context.close();
  }
}

function resetOwnedOutputDirs(outDir) {
  for (const label of ["base", "current", "diff"]) {
    const dir = path.join(outDir, label);
    let stat = null;
    try {
      stat = fs.lstatSync(dir);
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
    if (stat?.isSymbolicLink()) {
      throw new Error("refusing output symlink: " + dir);
    } else if (stat?.isDirectory()) {
      // Preserve existing files, including unrelated screenshots.
    }
    fs.mkdirSync(dir, { recursive: true });
  }
}

function visualOptionsFromEnv() {
  const readNumber = (name, fallback) => {
    const raw = process.env[name];
    if (raw === undefined || raw === "") return fallback;
    const value = Number(raw);
    if (!Number.isFinite(value) || value < 0) throw new Error(`${name} must be a non-negative number`);
    return value;
  };
  return {
    channelTolerance: readNumber("VISUAL_CHANNEL_TOLERANCE", 0),
    maxDiffPixels: readNumber("VISUAL_MAX_DIFF_PIXELS", 0),
    maxDiffPixelRatio: readNumber("VISUAL_MAX_DIFF_RATIO", 0),
  };
}

function readApprovalText() {
  try {
    return fs.readFileSync(path.join(REPO_ROOT, "tools", "visual", "approved.json"), "utf8");
  } catch (error) {
    if (error.code === "ENOENT") return null;
    throw error;
  }
}

export async function main(argv = process.argv.slice(2)) {
  const args = parseArgs(argv);
  if (args.help) {
    console.log("usage: node tools/visual/compare.mjs BASE_SHA [--out-dir DIR]");
    return 0;
  }
  const { outDir = DEFAULT_OUT_DIR } = args;
  const { sha: baseSha, source, note } = resolveVisualBase({
    baseSha: args.baseSha,
    approvalText: readApprovalText(),
    runGit: (gitArgs) => spawnSync("git", ["-C", REPO_ROOT, ...gitArgs], { encoding: "utf8" }),
  });
  console.log(`[visual] comparing with ${baseSha} (${source}): ${note}`);
  const options = visualOptionsFromEnv();
  let workDir;
  let baseDir;
  let junctionPath;
  let baseServer;
  let currentServer;
  let browser;
  let report;
  let failure;

  try {
    workDir = createVisualWorkDir();
    console.log(`[visual] archiving base ${baseSha}`);
    baseDir = archiveBaseCommit(baseSha, workDir);
    const baseUi = path.join(baseDir, "ui");
    junctionPath = createNodeModulesJunction(path.join(REPO_ROOT, "ui", "node_modules"), path.join(baseUi, "node_modules"));
    console.log("[visual] building base preview via npm");
    runNpmBuild(baseUi);
    console.log("[visual] building current preview via npm");
    runNpmBuild(path.join(REPO_ROOT, "ui"));

    const basePreview = path.join(baseUi, "dist", "preview");
    const currentPreview = path.join(REPO_ROOT, "ui", "dist", "preview");
    if (!fs.existsSync(path.join(basePreview, "index.html"))) throw new Error(`base preview missing at ${basePreview}`);
    if (!fs.existsSync(path.join(currentPreview, "index.html"))) throw new Error(`current preview missing at ${currentPreview}`);

    resetOwnedOutputDirs(outDir);
    baseServer = await startStaticServer(basePreview);
    currentServer = await startStaticServer(currentPreview);
    const { chromium } = loadPlaywright();
    browser = await chromium.launch({ headless: true, args: ["--disable-gpu", "--disable-skia-runtime-opts", "--disable-threaded-animation", "--disable-partial-raster", "--num-raster-threads=1"] });

    const baseShots = new Map();
    const currentShots = new Map();
    for (const viewport of VIEWPORTS) {
      for (const state of STATES) {
        const name = `${state.name}-${viewport.width}x${viewport.height}`;
        console.log(`[visual] capturing ${name} (base)`);
        baseShots.set(name, await captureState(browser, baseServer.url, state, viewport));
        console.log(`[visual] capturing ${name} (current)`);
        currentShots.set(name, await captureState(browser, currentServer.url, state, viewport));
      }
    }

    const pairs = [...baseShots.keys()].map((name) => ({
      name,
      basePng: baseShots.get(name),
      currentPng: currentShots.get(name),
    }));
    report = evaluateAndWriteShots({ outDir, pairs, options });
    for (const result of report.results) {
      if (result.drifted) {
        console.error(
          `[visual] DRIFT ${result.name}: ${result.diffPixels}/${result.totalPixels} px (${(result.ratio * 100).toFixed(3)}%), `
          + `bbox ${result.boundingBox ? `${result.boundingBox.x},${result.boundingBox.y} ${result.boundingBox.width}x${result.boundingBox.height}` : "n/a"}`
          + (result.dimensionMismatch ? `, dimensions ${result.baseWidth}x${result.baseHeight} -> ${result.currentWidth}x${result.currentHeight}` : ""),
        );
      } else {
        console.log(`[visual] OK    ${result.name}: ${result.diffPixels} differing px`);
      }
    }
    console.log(`[visual] artifacts: ${path.join(outDir, "base")}, ${path.join(outDir, "current")}, ${path.join(outDir, "diff")}`);
    if (!report.ok) console.error("[visual] FAIL: pixel drift detected");
  } catch (error) {
    failure = error;
  } finally {
    if (browser) await browser.close().catch((error) => { failure ??= error; });
    if (baseServer) await baseServer.close().catch((error) => { failure ??= error; });
    if (currentServer) await currentServer.close().catch((error) => { failure ??= error; });
    try {
      if (junctionPath) removeJunctionSafely(junctionPath);
      if (baseDir) cleanupArchivedBase(baseDir);
      if (workDir) {
        if (junctionPath && pathExists(junctionPath)) {
          throw new Error(`refusing recursive delete: junction still present at ${junctionPath}`);
        }
        fs.rmSync(workDir, { recursive: true, force: true });
      }
    } catch (error) {
      failure ??= error;
    }
  }

  if (failure) throw failure;
  return report.ok ? 0 : 1;
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (isMain) {
  main()
    .then((exitCode) => {
      process.exitCode = exitCode;
    })
    .catch((error) => {
      console.error(`[visual] ERROR: ${error instanceof Error ? error.message : String(error)}`);
      process.exitCode = 1;
    });
}
