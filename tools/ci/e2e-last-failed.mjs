#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

function findLastRunFile(downloadedDir) {
  // With upload-artifact given two paths under ui/dist (ui/dist/playwright and
  // ui/dist/playwright-report-<n>.json), files land at playwright/.last-run.json.
  // Keep checking the root for single-path artifacts from earlier runs.
  const nested = path.join(downloadedDir, 'playwright', '.last-run.json');
  if (fs.existsSync(nested)) return nested;
  const flat = path.join(downloadedDir, '.last-run.json');
  if (fs.existsSync(flat)) return flat;
  return null;
}

export function decideLastFailed(downloadedDir, targetFile) {
  const source = findLastRunFile(downloadedDir);
  if (!source) {
    return { use: false, reason: `missing .last-run.json in ${downloadedDir}` };
  }
  let data;
  try {
    data = JSON.parse(fs.readFileSync(source, 'utf8'));
  } catch (error) {
    return { use: false, reason: `invalid JSON in .last-run.json: ${error.message}` };
  }
  if (!data || typeof data !== 'object' || Array.isArray(data)) {
    return { use: false, reason: '.last-run.json is not an object' };
  }
  if (data.status !== 'failed') {
    return { use: false, reason: `.last-run.json status is "${data.status}", not "failed"` };
  }
  if (!Array.isArray(data.failedTests) || data.failedTests.length === 0) {
    return { use: false, reason: '.last-run.json has no failedTests' };
  }
  if (!data.failedTests.every((entry) => typeof entry === 'string' && entry.length > 0)) {
    return { use: false, reason: '.last-run.json failedTests contains a non-string or empty entry' };
  }
  fs.mkdirSync(path.dirname(targetFile), { recursive: true });
  fs.copyFileSync(source, targetFile);
  return { use: true, arg: '--last-failed', count: data.failedTests.length };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [downloadedDir, targetFile] = process.argv.slice(2);
  if (!downloadedDir || !targetFile) {
    console.error('usage: node tools/ci/e2e-last-failed.mjs <downloaded dir> <target file>');
    process.exitCode = 1;
  } else {
    const result = decideLastFailed(downloadedDir, targetFile);
    if (result.use) {
      process.stdout.write(result.arg);
    } else {
      console.error(`e2e-last-failed: ${result.reason}`);
    }
  }
}
