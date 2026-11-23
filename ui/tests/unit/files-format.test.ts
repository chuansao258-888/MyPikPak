import { describe, expect, it } from "vitest";
import { formatEntryModified } from "../../src/features/files/format";
import type { DriveEntry } from "../../src/features/files";

const now = new Date(2026, 10, 22, 20);
const entry: DriveEntry = {
  id: "file-1",
  kind: "file",
  category: "video",
  name: "海边日记.mp4",
  starred: false, modifiedAt: null,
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

  it("compares the RFC 3339 instant against local midnight with different offsets", () => {
    const localMidnight = new Date(2026, 4, 2, 0, 0);
    const instant = new Date(localMidnight.getTime() - 60_000);
    const shifted = new Date(instant.getTime() + 8 * 3_600_000);
    const rfc3339 = `${shifted.toISOString().slice(0, -1)}+08:00`;
    expect(formatEntryModified({ ...entry, modifiedAt: rfc3339 }, localMidnight)).toBe("昨天");
  });

  it("uses the previous local calendar date across a year boundary", () => {
    const modifiedAt = new Date(2026, 11, 31, 23, 59).toISOString();
    expect(formatEntryModified({ ...entry, modifiedAt }, new Date(2027, 0, 1, 0, 1))).toBe("昨天");
  });
});
