#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

export function decideLastFailed(downloadedDir, targetFile) {
  const source = path.join(downloadedDir, '.last-run.json');
  if (!fs.existsSync(source)) {
    return { use: false, reason: `missing ${source}` };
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
