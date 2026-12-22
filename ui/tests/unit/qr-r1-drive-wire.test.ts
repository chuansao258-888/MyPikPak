import { describe, expect, it } from "vitest";
import {
  isDriveCategory,
  isRecord,
  parseDriveEntryBase,
  parseNextCursor,
  parseNullableText,
  parseSizeBytes,
} from "../../src/domain/driveWire";
import { parseDriveListOutput } from "../../src/features/files";
import { parseTrashListOutput } from "../../src/features/trash";

const baseEntry: Record<string, unknown> = {
  id: "entry-1",
  name: "文档.pdf",
  kind: "file",
  category: "doc",
  sizeBytes: 10,
  modifiedAt: "2026-12-22T00:00:00Z",
  deletedAt: "2026-12-22T00:00:00Z",
  starred: false,
  originalParentId: null,
  originalPathLabel: "根目录",
  retentionLabel: null,
};

function without(entry: Record<string, unknown>, ...keys: string[]): Record<string, unknown> {
  const copy = { ...entry };
  for (const key of keys) {
    delete copy[key];
  }
  return copy;
}

const driveList = (items: unknown[], nextCursor: unknown) => ({ items, nextCursor });
const trashList = (items: unknown[], nextCursor: unknown) => ({
  items,
  nextCursor,
  discoveredTotalCount: items.length,
  scopeEpoch: 0,
});

describe("QR-R1 driveWire", () => {
  it("qr_r1_drive_wire_rejects_the_same_payloads", () => {
    expect(parseDriveListOutput(driveList([baseEntry], null))).not.toBeNull();
    expect(parseTrashListOutput(trashList([baseEntry], null))).not.toBeNull();

    const rejectedEntries: Array<{ label: string; entry: unknown }> = [
      { label: "null entry", entry: null },
      { label: "array entry", entry: [] },
      { label: "string entry", entry: "entry" },
      { label: "missing id", entry: without(baseEntry, "id") },
      { label: "empty id", entry: { ...baseEntry, id: "" } },
      { label: "blank id", entry: { ...baseEntry, id: "   " } },
      { label: "non-string id", entry: { ...baseEntry, id: 1 } },
      { label: "missing name", entry: without(baseEntry, "name") },
      { label: "non-string name", entry: { ...baseEntry, name: 1 } },
      { label: "unknown kind", entry: { ...baseEntry, kind: "symlink" } },
      { label: "non-string category", entry: { ...baseEntry, category: 1 } },
      { label: "unknown category", entry: { ...baseEntry, category: "music" } },
      { label: "missing size", entry: without(baseEntry, "sizeBytes") },
      { label: "negative size", entry: { ...baseEntry, sizeBytes: -1 } },
      { label: "fractional size", entry: { ...baseEntry, sizeBytes: 1.5 } },
      { label: "unsafe size", entry: { ...baseEntry, sizeBytes: Number.MAX_SAFE_INTEGER + 1 } },
      { label: "string size", entry: { ...baseEntry, sizeBytes: "10" } },
      { label: "object size", entry: { ...baseEntry, sizeBytes: {} } },
      {
        label: "non-string nullable text",
        entry: { ...baseEntry, modifiedAt: 7, deletedAt: 7 },
      },
      {
        label: "missing nullable text",
        entry: without(baseEntry, "modifiedAt", "deletedAt"),
      },
      {
        label: "object nullable text",
        entry: { ...baseEntry, modifiedAt: {}, deletedAt: {} },
      },
    ];

    for (const { label, entry } of rejectedEntries) {
      expect(parseDriveListOutput(driveList([entry], null)), `drive entry: ${label}`).toBeNull();
      expect(parseTrashListOutput(trashList([entry], null)), `trash entry: ${label}`).toBeNull();
    }

    const rejectedCursors: unknown[] = [undefined, 7, "", "   ", {}, [], true];
    for (const cursor of rejectedCursors) {
      expect(
        parseDriveListOutput(driveList([baseEntry], cursor)),
        `drive cursor: ${String(cursor)}`,
      ).toBeNull();
      expect(
        parseTrashListOutput(trashList([baseEntry], cursor)),
        `trash cursor: ${String(cursor)}`,
      ).toBeNull();
    }

    const rejectedRaw: unknown[] = [
      null,
      [],
      "text",
      1,
      { items: null, nextCursor: null },
      { items: {}, nextCursor: null },
      { nextCursor: null },
    ];
    for (const raw of rejectedRaw) {
      expect(parseDriveListOutput(raw), `drive raw: ${JSON.stringify(raw)}`).toBeNull();
      expect(parseTrashListOutput(raw), `trash raw: ${JSON.stringify(raw)}`).toBeNull();
    }
  });

  it("isRecord_accepts_plain_objects_only", () => {
    expect(isRecord({})).toBe(true);
    expect(isRecord({ id: "a" })).toBe(true);
    for (const value of [null, undefined, [], "text", 1, true]) {
      expect(isRecord(value)).toBe(false);
    }
  });

  it("isDriveCategory_accepts_exactly_the_category_set", () => {
    for (const category of ["folder", "video", "image", "audio", "doc", "archive", "other"]) {
      expect(isDriveCategory(category)).toBe(true);
    }
    for (const value of ["", "music", "FOLDER", 1, null, undefined, {}, []]) {
      expect(isDriveCategory(value)).toBe(false);
    }
  });

  it("parseDriveEntryBase_validates_shared_entry_fields", () => {
    expect(parseDriveEntryBase({
      id: "entry-1",
      name: "文档.pdf",
      kind: "file",
      category: "doc",
      sizeBytes: 10,
    })).toEqual({ id: "entry-1", name: "文档.pdf", kind: "file", category: "doc" });

    for (const raw of [
      null,
      [],
      "text",
      { ...baseEntry, id: "" },
      { ...baseEntry, id: "   " },
      { ...baseEntry, id: 1 },
      { ...baseEntry, name: 1 },
      { ...baseEntry, kind: "symlink" },
      { ...baseEntry, kind: undefined },
      { ...baseEntry, category: "music" },
      { ...baseEntry, category: 1 },
    ]) {
      expect(parseDriveEntryBase(raw)).toBeNull();
    }
  });

  it("parseSizeBytes_returns_null_or_safe_nonnegative_integer", () => {
    expect(parseSizeBytes(null)).toBeNull();
    expect(parseSizeBytes(0)).toBe(0);
    expect(parseSizeBytes(4096)).toBe(4096);
    for (const value of [
      undefined,
      -1,
      1.5,
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.MAX_SAFE_INTEGER + 1,
      "5",
      {},
      [],
      true,
    ]) {
      expect(parseSizeBytes(value)).toBeUndefined();
    }
  });

  it("parseNullableText_returns_null_or_any_string", () => {
    expect(parseNullableText(null)).toBeNull();
    expect(parseNullableText("")).toBe("");
    expect(parseNullableText("2026-12-22T00:00:00Z")).toBe("2026-12-22T00:00:00Z");
    for (const value of [undefined, 1, true, {}, []]) {
      expect(parseNullableText(value)).toBeUndefined();
    }
  });

  it("parseNextCursor_returns_null_or_nonblank_string", () => {
    expect(parseNextCursor(null)).toBeNull();
    expect(parseNextCursor("c1")).toBe("c1");
    expect(parseNextCursor(" c1 ")).toBe(" c1 ");
    for (const value of [undefined, "", "   ", 1, true, {}, []]) {
      expect(parseNextCursor(value)).toBeUndefined();
    }
  });
});
