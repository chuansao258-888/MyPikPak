import { expect, it } from "vitest";
import { parseTrashListOutput, toTrashCollectionEntry, type TrashEntry } from "../../src/features/trash";
import { formatTrashPurgeAt, formatTrashPurgeTitle } from "../../src/features/trash/state/format";

const now = new Date("2026-12-25T10:00:00+08:00");
const entry = (purgeAt: string | null): TrashEntry => ({
  id: "t1", name: "旧文件.pdf", kind: "file", category: "doc", sizeBytes: 10,
  purgeAt, originalParentId: null, originalPathLabel: "全部文件", retentionLabel: null,
});

it("LC-42 shows the remaining time before permanent deletion", () => {
  expect(formatTrashPurgeAt("2027-01-09T10:00:00+08:00", now)).toBe("15 天");
  expect(formatTrashPurgeAt("2026-12-25T15:00:00+08:00", now)).toBe("5 小时");
  expect(formatTrashPurgeAt("2026-12-25T09:00:00+08:00", now)).toBe("即将删除");
  expect(formatTrashPurgeAt(null, now)).toBe("—");
  expect(formatTrashPurgeAt("not-a-date", now)).toBe("—");
});

it("LC-42 gives the full deletion moment as the title", () => {
  expect(formatTrashPurgeTitle("2027-01-09T10:00:00+08:00")).toBe("将于 2027/01/09 彻底删除");
  expect(formatTrashPurgeTitle(null)).toBeUndefined();
});

it("LC-42 maps the column value and title onto the shared collection entry", () => {
  const known = toTrashCollectionEntry(entry("2027-01-09T10:00:00+08:00"), now);
  expect(known.modifiedLabel).toBe("15 天");
  expect(known.modifiedTitle).toBe("将于 2027/01/09 彻底删除");
  const unknown = toTrashCollectionEntry(entry(null), now);
  expect(unknown.modifiedLabel).toBe("—");
  expect(unknown.modifiedTitle).toBeUndefined();
});

it("LC-42 parses purgeAt from the trash wire payload", () => {
  const parsed = parseTrashListOutput({
    items: [{
      id: "t1", name: "旧文件.pdf", kind: "file", category: "doc", sizeBytes: null,
      purgeAt: "2027-01-09T10:00:00+08:00", originalParentId: null, originalPathLabel: "全部文件", retentionLabel: null,
    }],
    nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
  });
  expect(parsed?.items[0]?.purgeAt).toBe("2027-01-09T10:00:00+08:00");
});
