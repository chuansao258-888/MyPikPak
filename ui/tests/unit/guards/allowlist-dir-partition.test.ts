import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import {
  FEATURE_FOLDERS,
  loadJsonArrayDir,
  loadSiteAllowlistDir,
  type SiteAllowlistEntry,
} from "./guard-helpers";

const tempDirs: string[] = [];

function makeAllowlistDir(contents: Record<string, unknown[]>): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pikpak-allowlists-"));
  tempDirs.push(dir);
  for (const [name, entries] of Object.entries(contents)) {
    fs.writeFileSync(path.join(dir, name), JSON.stringify(entries), "utf8");
  }
  return dir;
}

function fullSet(overrides: Record<string, unknown[]> = {}): Record<string, unknown[]> {
  const contents: Record<string, unknown[]> = {};
  for (const folder of FEATURE_FOLDERS) contents[`${folder}.json`] = [];
  return { ...contents, ...overrides };
}

const filesEntry: SiteAllowlistEntry = {
  file: "features/files/DriveDetails.tsx",
  snippet: "<img />",
  reason: "test",
};

afterEach(() => {
  for (const dir of tempDirs.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
});

describe("allowlist_dir_partition", () => {
  it("throws when a feature folder file is missing", () => {
    const contents = fullSet();
    delete contents["shares.json"];
    const dir = makeAllowlistDir(contents);
    expect(() => loadSiteAllowlistDir(dir)).toThrow(/missing allowlist file.*shares\.json/);
    expect(() => loadJsonArrayDir(dir)).toThrow(/missing allowlist file.*shares\.json/);
  });

  it("throws on an unexpected json file", () => {
    const dir = makeAllowlistDir(fullSet({ "extra.json": [] }));
    expect(() => loadSiteAllowlistDir(dir)).toThrow(/unexpected allowlist file.*extra\.json/);
    expect(() => loadJsonArrayDir(dir)).toThrow(/unexpected allowlist file.*extra\.json/);
  });

  it("throws when an entry is stored in the wrong folder file", () => {
    const dir = makeAllowlistDir(fullSet({ "library.json": [filesEntry] }));
    expect(() => loadSiteAllowlistDir(dir)).toThrow(/expected folder library/);
    expect(() => loadJsonArrayDir(dir)).toThrow(/expected folder library/);
  });

  it("loads a complete folder set with entries in their own files", () => {
    const dir = makeAllowlistDir(fullSet({ "files.json": [filesEntry] }));
    expect(loadSiteAllowlistDir(dir)).toEqual([filesEntry]);
    expect(loadJsonArrayDir<SiteAllowlistEntry>(dir)).toEqual([filesEntry]);
  });
});
