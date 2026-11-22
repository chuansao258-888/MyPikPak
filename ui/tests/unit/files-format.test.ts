import { describe, expect, it } from "vitest";
import { formatEntryModified } from "../../src/features/files/format";
import type { DriveEntry } from "../../src/features/files";

const now = new Date(2026, 10, 22, 20);
const entry: DriveEntry = {
  id: "file-1",
  kind: "file",
  category: "video",
  name: "海边日记.mp4",
  modifiedAt: null,
  sizeBytes: null,
};

describe("local modification time", () => {
  it.each([
    [new Date(2026, 10, 22, 0, 5).toISOString(), "今天 00:05"],
    [new Date(2026, 10, 22, 18, 12).toISOString(), "今天 18:12"],
    [new Date(2026, 10, 21, 23, 59).toISOString(), "昨天"],
    [new Date(2026, 0, 3, 18).toISOString(), "2026/01/03"],
    [null, "未知"],
    ["invalid", "未知"],
  ])("formats %s as %s", (modifiedAt, expected) => {
    expect(formatEntryModified({ ...entry, modifiedAt }, now)).toBe(expected);
  });

  it("uses the previous local calendar date across a year boundary", () => {
    const modifiedAt = new Date(2026, 11, 31, 23, 59).toISOString();
    expect(formatEntryModified({ ...entry, modifiedAt }, new Date(2027, 0, 1, 0, 1))).toBe("昨天");
  });
});
