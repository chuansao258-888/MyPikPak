import { describe, expect, it } from "vitest";
import { readSources, SRC_ROOT, walkFiles, type SourceMap } from "./guard-helpers";

// LC-2: the host keeps one drive-change forwarder per window, so a second subscription silences
// the first. One hub owns the command, one adapter owns the hub, one entry owns the adapter.
const SINGLE_CALLERS: Readonly<Record<string, string>> = {
  driveSubscribeChanges: "ipc/driveChangeHub.ts",
  createDriveChangeHub: "ipc/driveAdapter.ts",
  createDriveAdapter: "main.tsx",
};

export function callSites(sources: SourceMap, name: string): string[] {
  const call = new RegExp(`(?<!function\\s)\\b${name}\\s*\\(`, "g");
  return [...sources].flatMap(([file, source]) => Array.from(source.matchAll(call), () => file));
}

describe("LC-2 one drive-change subscription per window", () => {
  const sources = readSources(SRC_ROOT, walkFiles(SRC_ROOT, [".ts", ".tsx"])
    .filter((file) => !file.startsWith("ipc/generated/")));

  it.each(Object.entries(SINGLE_CALLERS))("%s is called from %s only", (name, file) => {
    expect(callSites(sources, name)).toEqual([file]);
  });

  it("no source names the raw command outside the hub", () => {
    const files = [...sources].filter(([, source]) => source.includes("drive_subscribe_changes")).map(([file]) => file);
    expect(files).toEqual(["ipc/driveChangeHub.ts"]);
  });

  it("reports a second call and ignores the declaration", () => {
    const sample: SourceMap = new Map([
      ["ipc/driveChangeHub.ts", "export function createDriveChangeHub() { commands.driveSubscribeChanges(input, channel); }"],
      ["features/x.ts", "void commands.driveSubscribeChanges (input, other);"],
    ]);
    expect(callSites(sample, "driveSubscribeChanges")).toEqual(["ipc/driveChangeHub.ts", "features/x.ts"]);
    expect(callSites(sample, "createDriveChangeHub")).toEqual([]);
  });
});
