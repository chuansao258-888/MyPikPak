import { describe, expect, it } from "vitest";
import { selectKeepEntries } from "../../src/domain/keepPolicy";
import type { DuplicateEntry } from "../../src/domain/duplicates";

const row = (id: string, overrides: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
  id, parentId: null, name: id, parentPath: "根目录", modifiedAt: null, createdAt: "2024-01-01T00:00:00Z",
  starred: false, inCollections: 0, ...overrides,
});

describe("DUP-06 keep policy", () => {
  it("dup_06_protection_rules", () => {
    expect(selectKeepEntries([row("a", { starred: true }), row("b")], "oldest")).toMatchObject({ keepIds: ["a"], deleteIds: ["b"] });
    expect(selectKeepEntries([row("a", { starred: true }), row("b", { inCollections: 1 }), row("c")], "oldest")).toMatchObject({ keepIds: ["a", "b", "c"], deleteIds: [], needsManualChoice: true, protectedCount: 2 });
  });
  it("dup_06_each_strategy", () => {
    const entries = [
      row("b", { parentId: "preferred", createdAt: "2024-01-02T00:00:00Z", parentPath: "根目录 / 长路径", name: "副本 copy" }),
      row("a", { createdAt: "2024-01-01T00:00:00Z", parentPath: "短", name: "原始" }),
      row("c", { createdAt: null, parentPath: "根目录 / 中路径", name: "报告 (2)" }),
    ];
    expect(selectKeepEntries(entries, "oldest").keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, "newest").keepIds).toEqual(["b"]);
    expect(selectKeepEntries(entries, "shortest-path").keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, "preferred-folder", "preferred").keepIds).toEqual(["b"]);
    expect(selectKeepEntries(entries, "preferred-folder").keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, "clean-name").keepIds).toEqual(["a"]);
    expect(selectKeepEntries([row("b"), row("a")], "oldest").keepIds).toEqual(["a"]);
    expect(selectKeepEntries([row("b", { createdAt: null }), row("a", { createdAt: null })], "oldest").keepIds).toEqual(["a"]);
  });
  it("dup_06_never_delete_all_in_group", () => {
    expect(selectKeepEntries([], "oldest").deleteIds).toEqual([]);
    expect(selectKeepEntries([row("one")], "oldest").deleteIds).toEqual([]);
    expect(selectKeepEntries([row("a", { starred: true }), row("b", { inCollections: 1 })], "newest").deleteIds).toEqual([]);
  });
});
