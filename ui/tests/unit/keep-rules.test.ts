import { describe, expect, it } from "vitest";
import type { DuplicateEntry, DuplicateFolder } from "../../src/domain/duplicates";
import {
  buildKeepFolderContext,
  selectKeepEntries,
  type KeepRule,
} from "../../src/domain/keepRules";
import {
  resolveGroupChoice,
  toggleCopy,
  type GroupChoiceState,
} from "../../src/domain/keepPolicy";

const entry = (id: string, patch: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
  id,
  parentId: null,
  name: `${id}.mp4`,
  parentPath: "",
  modifiedAt: null,
  createdAt: "2024-01-01T00:00:00Z",
  starred: false,
  inCollections: 0,
  ...patch,
});

const folder = (id: string, parentId: string | null, patch: Partial<DuplicateFolder> = {}): DuplicateFolder => ({
  id, parentId, isWork: false, singleFile: false, ...patch,
});

const folders = [
  folder("work", null, { isWork: true }),
  folder("work-child", "work"),
  folder("top", null),
  folder("mid", "top"),
  folder("deep", "mid"),
  folder("lone", "top", { singleFile: true }),
  folder("plain", null),
];
const context = buildKeepFolderContext(folders);

describe("LC-110 keep rules", () => {
  it("lc110_rules_run_in_order_until_one_copy_is_left", () => {
    const entries = [
      entry("copy-old", { name: "影片 (1).mp4", createdAt: "2024-01-01T00:00:00Z" }),
      entry("clean-new", { name: "影片.mp4", createdAt: "2024-01-02T00:00:00Z" }),
    ];
    const oldestFirst: KeepRule[] = [{ kind: "keepOldest" }, { kind: "deleteCopyName" }];
    const deleteFirst: KeepRule[] = [{ kind: "deleteCopyName" }, { kind: "keepOldest" }];
    expect(selectKeepEntries(entries, oldestFirst, context).keepIds).toEqual(["copy-old"]);
    expect(selectKeepEntries(entries, deleteFirst, context).keepIds).toEqual(["clean-new"]);
  });

  it("lc110_each_kind_decides", () => {
    const work = entry("work", { parentId: "work", createdAt: "2023-01-01T00:00:00Z" });
    const insideWorkSubfolder = entry("work-child", { parentId: "work-child" });
    const plain = entry("plain", { parentId: "plain" });
    const top = entry("top", { parentId: "top" });
    const deep = entry("deep", { parentId: "deep" });
    const root = entry("root");
    const lone = entry("lone", { parentId: "lone" });
    const copy = entry("copy", { name: "影片 (1).mp4" });
    const clean = entry("clean", { name: "影片.mp4" });
    const older = entry("older", { createdAt: "2024-01-01T00:00:00Z" });
    const newer = entry("newer", { createdAt: "2024-01-02T00:00:00Z" });

    expect(selectKeepEntries([plain, work], [{ kind: "keepWork" }], context).keepIds).toEqual(["work"]);
    expect(selectKeepEntries([plain, insideWorkSubfolder], [{ kind: "keepWork" }], context).keepIds).toEqual(["work-child"]);
    expect(selectKeepEntries([plain, deep], [{ kind: "keepFolder", folder: { id: "top", name: "电影" } }], context).keepIds).toEqual(["deep"]);
    expect(selectKeepEntries([newer, older], [{ kind: "keepOldest" }], context).keepIds).toEqual(["older"]);
    expect(selectKeepEntries([older, newer], [{ kind: "keepNewest" }], context).keepIds).toEqual(["newer"]);
    expect(selectKeepEntries([plain, deep], [{ kind: "keepDeepest" }], context).keepIds).toEqual(["deep"]);
    expect(selectKeepEntries([root, plain], [{ kind: "deleteRoot" }], context).deleteIds).toEqual(["root"]);
    expect(selectKeepEntries([lone, plain], [{ kind: "deleteSingle" }], context).deleteIds).toEqual(["lone"]);
    expect(selectKeepEntries([deep, plain], [{ kind: "deleteFolder", folder: { id: "top", name: "电影" } }], context).deleteIds).toEqual(["deep"]);
    expect(selectKeepEntries([copy, clean], [{ kind: "deleteCopyName" }], context).deleteIds).toEqual(["copy"]);
    expect(selectKeepEntries([root, top], [{ kind: "deleteRoot" }], context).keepIds).toEqual(["top"]);
  });

  it("lc110_nothing_decides_then_the_earliest", () => {
    const rules: KeepRule[] = [
      { kind: "keepWork" },
      { kind: "deleteRoot" },
      { kind: "deleteSingle" },
      { kind: "deleteCopyName" },
    ];
    const selection = selectKeepEntries([
      entry("late", { parentId: "plain", createdAt: "2024-02-01T00:00:00Z" }),
      entry("early", { parentId: "plain", createdAt: "2024-01-01T00:00:00Z" }),
    ], rules, context);
    expect(selection.keepIds).toEqual(["early"]);
    expect(selection.reasons.early).toEqual({ kind: "keepOldest" });
  });

  it("lc110_protected_copies_win_over_every_rule", () => {
    const rules: KeepRule[] = [
      { kind: "deleteCopyName" },
      { kind: "deleteRoot" },
      { kind: "deleteFolder", folder: { id: "plain", name: "普通" } },
    ];
    const protectedOne = selectKeepEntries([
      entry("protected", { parentId: "plain", name: "副本 copy", starred: true }),
      entry("ordinary", { parentId: "plain" }),
    ], rules, context);
    expect(protectedOne).toMatchObject({
      keepIds: ["protected"],
      deleteIds: ["ordinary"],
      protectedCount: 1,
      reasons: {},
    });
    const protectedMany = selectKeepEntries([
      entry("starred", { starred: true }),
      entry("listed", { inCollections: 2 }),
      entry("ordinary", { name: "副本 copy" }),
    ], rules, context);
    expect(protectedMany).toMatchObject({
      keepIds: ["starred", "listed", "ordinary"],
      deleteIds: [],
      protectedCount: 2,
      needsManualChoice: true,
      reasons: {},
    });
  });

  it("lc110_a_choice_by_hand_survives_new_rules", () => {
    const entries = [
      entry("a", { createdAt: "2024-01-01T00:00:00Z" }),
      entry("b", { createdAt: "2024-01-02T00:00:00Z" }),
      entry("c", { createdAt: "2024-01-03T00:00:00Z" }),
    ];
    const state: GroupChoiceState = toggleCopy(entries, { leftOut: false }, "a", [{ kind: "keepOldest" }], context);
    expect(resolveGroupChoice(entries, state, [{ kind: "keepNewest" }], context)).toMatchObject({
      keepIds: [],
      deleteIds: ["a", "b", "c"],
      reasons: {},
    });
  });

  it("lc110_every_reason_stands_where_it_belongs", () => {
    const root = entry("root");
    const plain = entry("plain", { parentId: "plain" });
    const lone = entry("lone", { parentId: "lone" });
    const deep = entry("deep", { parentId: "deep" });
    const copy = entry("copy", { parentId: "plain", name: "影片 (1).mp4" });
    const clean = entry("clean", { parentId: "plain" });
    const work = entry("work", { parentId: "work", createdAt: "2023-01-01T00:00:00Z" });

    expect(selectKeepEntries([root, plain], [{ kind: "deleteRoot" }], context).reasons).toEqual({
      root: { kind: "deleteRoot" },
    });
    expect(selectKeepEntries([root, plain], [{ kind: "deleteRoot" }], context).reasons.plain).toBeUndefined();
    expect(selectKeepEntries([lone, plain], [{ kind: "deleteSingle" }], context).reasons.lone).toEqual({ kind: "deleteSingle" });
    expect(selectKeepEntries([deep, plain], [{ kind: "deleteFolder", folder: { id: "top", name: "电影" } }], context).reasons.deep)
      .toEqual({ kind: "deleteFolder", folderName: "电影" });
    expect(selectKeepEntries([copy, clean], [{ kind: "deleteCopyName" }], context).reasons.copy).toEqual({ kind: "deleteCopyName" });
    expect(selectKeepEntries([plain, work], [{ kind: "keepWork" }], context).reasons.work).toEqual({ kind: "keepWork" });
    expect(selectKeepEntries([plain, deep], [{ kind: "keepFolder", folder: { id: "top", name: "电影" } }], context).reasons.deep)
      .toEqual({ kind: "keepFolder", folderName: "电影" });
    expect(selectKeepEntries([plain, work], [], context).reasons.work).toEqual({ kind: "keepOldest" });
    expect(selectKeepEntries([entry("star", { starred: true }), plain], [], context).reasons).toEqual({});
    expect(resolveGroupChoice([entry("a"), entry("b")], { manual: { trashIds: ["b"], keepNone: false }, leftOut: false }, [], context).reasons).toEqual({});
    expect(resolveGroupChoice([entry("a"), entry("b")], { leftOut: true }, [], context).reasons).toEqual({});
  });

  it("lc110_no_group_without_a_copy", () => {
    let seed = 0x110;
    const random = () => {
      seed = (seed * 1_664_525 + 1_013_904_223) >>> 0;
      return seed / 0x1_0000_0000;
    };
    const pick = <T,>(items: readonly T[]) => items[Math.floor(random() * items.length)]!;
    const kinds: readonly KeepRule[] = [
      { kind: "keepWork" },
      { kind: "keepFolder", folder: { id: "top", name: "电影" } },
      { kind: "keepOldest" },
      { kind: "keepNewest" },
      { kind: "keepDeepest" },
      { kind: "deleteRoot" },
      { kind: "deleteSingle" },
      { kind: "deleteFolder", folder: { id: "plain", name: "普通" } },
      { kind: "deleteCopyName" },
    ];
    const parents = [null, "work", "work-child", "top", "mid", "deep", "lone", "plain"];
    for (let groupIndex = 0; groupIndex < 500; groupIndex += 1) {
      const entries = Array.from({ length: 1 + Math.floor(random() * 7) }, (_, index) => entry(`g${groupIndex}-${index}`, {
        parentId: pick(parents),
        name: random() < 0.3 ? `副本 (${index}).mp4` : `影片 ${index}.mp4`,
        createdAt: new Date(Date.UTC(2024, 0, 1 + Math.floor(random() * 200))).toISOString(),
        starred: random() < 0.04,
        inCollections: random() < 0.04 ? 1 : 0,
      }));
      const rules = Array.from({ length: Math.floor(random() * 8) }, () => pick(kinds));
      const selection = selectKeepEntries(entries, rules, context);
      expect(selection.keepIds.length).toBeGreaterThan(0);
      expect(selection.deleteIds.length).toBeLessThan(entries.length);
      expect(selection.keepIds.length + selection.deleteIds.length).toBe(entries.length);
    }
  });

  it("lc110_three_thousand_groups_take_a_bounded_number_of_reads", () => {
    const perfFolders = Array.from({ length: 568 }, (_, index) => folder(`f${index}`, null));
    // Counts work instead of time: the same on every machine, and it still fails when a rule
    // walks the folders again or the groups are sorted.
    let lookups = 0;
    let dateReads = 0;
    class CountedMap<K, V> extends Map<K, V> {
      override get(key: K) {
        lookups += 1;
        return super.get(key);
      }
      override values() {
        lookups += this.size;
        return super.values();
      }
    }
    const built = buildKeepFolderContext(perfFolders);
    const perfContext = {
      folders: new CountedMap(built.folders),
      chains: new CountedMap(built.chains),
      depths: new CountedMap(built.depths),
    };
    const dated = (id: string, createdAt: string) => Object.defineProperty(entry(id, { parentId: "f0" }), "createdAt", {
      get: () => {
        dateReads += 1;
        return createdAt;
      },
    });
    const rules: KeepRule[] = [
      { kind: "keepWork" },
      ...Array.from({ length: 8 }, (_, index): KeepRule => ({
        kind: "keepFolder", folder: { id: `f${index + 1}`, name: `文件夹 ${index + 1}` },
      })),
      { kind: "keepDeepest" },
      { kind: "deleteRoot" },
      { kind: "deleteSingle" },
      ...Array.from({ length: 7 }, (_, index): KeepRule => ({
        kind: "deleteFolder", folder: { id: `f${index + 10}`, name: `文件夹 ${index + 10}` },
      })),
      { kind: "deleteCopyName" },
    ];
    const groups = Array.from({ length: 3_000 }, (_, groupIndex) => [
      dated(`g${groupIndex}-a`, "2024-01-02T00:00:00Z"),
      dated(`g${groupIndex}-b`, "2024-01-03T00:00:00Z"),
      dated(`g${groupIndex}-c`, "2024-01-01T00:00:00Z"),
    ]);
    for (const group of groups) selectKeepEntries(group, rules, perfContext);
    const entryCount = groups.length * 3;
    expect(lookups).toBeGreaterThan(0);
    expect(lookups).toBeLessThanOrEqual(entryCount * rules.length * 2);
    // One pass compares each entry once with the first so far: two dates per comparison.
    expect(dateReads).toBe(groups.length * 2 * 2);
  });
});
