#!/usr/bin/env node
import { pathToFileURL } from 'node:url';

export const RUST_PARTS = Object.freeze({
  core: Object.freeze(['mypikpak-core']),
  storage: Object.freeze(['mypikpak-storage-sqlite']),
  provider: Object.freeze([
    'mypikpak-provider-pikpak',
    'mypikpak-provider-fake',
    'mypikpak-scrape',
    'mypikpak-domain',
    'mypikpak-probe',
    'mypikpak-cli',
  ]),
  desktop: Object.freeze(['mypikpak-desktop', 'mypikpak-gates']),
});

export const RUST_PART_NAMES = Object.freeze(Object.keys(RUST_PARTS));

export const RUST_PART_JOB_NAMES = Object.freeze(
  RUST_PART_NAMES.map((part) => `Rust tests ${part}`)
);

export function packagesForPart(part) {
  if (typeof part !== 'string' || !Object.hasOwn(RUST_PARTS, part)) {
    throw new Error(`unknown Rust part "${part}" (expected one of: ${RUST_PART_NAMES.join(', ')})`);
  }
  const packages = RUST_PARTS[part];
  if (!Array.isArray(packages) || packages.length === 0) {
    throw new Error(`Rust part "${part}" has no packages`);
  }
  return [...packages];
}

export function argsForPart(part) {
  const packages = packagesForPart(part);
  const args = [];
  for (const pkg of packages) {
    args.push('-p', pkg);
  }
  return args;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const [command, part] = process.argv.slice(2);
  if (command === 'args') {
    if (!part) {
      console.error('usage: node tools/ci/rust-parts.mjs args <part>');
      process.exitCode = 1;
    } else {
      try {
        console.log(argsForPart(part).join(' '));
      } catch (err) {
        console.error(err.message);
        process.exitCode = 1;
      }
    }
  } else if (command === 'list') {
    console.log(JSON.stringify(RUST_PART_NAMES));
  } else {
    console.error('usage: node tools/ci/rust-parts.mjs <args <part>|list>');
    process.exitCode = 1;
  }
}
