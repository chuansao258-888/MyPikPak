import { describe, expect, it } from "vitest";
import {
  groupBoxState,
  resolveGroupChoice,
  toggleCopy,
  toggleGroupBox,
  type GroupChoiceState,
} from "../../src/domain/keepPolicy";
import { defaultKeepRules, selectKeepEntries } from "../../src/domain/keepRules";
import type { DuplicateEntry } from "../../src/domain/duplicates";

const rules = defaultKeepRules();
const row = (id: string, overrides: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
  id, parentId: null, name: id, parentPath: "根目录", modifiedAt: null, createdAt: "2024-01-01T00:00:00Z",
  starred: false, inCollections: 0, ...overrides,
});

describe("DUP-06 keep policy", () => {
  it("dup_06_protection_rules", () => {
    expect(selectKeepEntries([row("a", { starred: true }), row("b")], rules)).toMatchObject({ keepIds: ["a"], deleteIds: ["b"] });
    expect(selectKeepEntries([row("a", { starred: true }), row("b", { inCollections: 1 }), row("c")], rules)).toMatchObject({ keepIds: ["a", "b", "c"], deleteIds: [], needsManualChoice: true, protectedCount: 2 });
  });
  it("dup_06_each_rule_kind", () => {
    const entries = [
      row("b", { parentId: "preferred", createdAt: "2024-01-02T00:00:00Z", parentPath: "根目录 / 长路径", name: "副本 copy" }),
      row("a", { createdAt: "2024-01-01T00:00:00Z", parentPath: "短", name: "原始" }),
      row("c", { createdAt: null, parentPath: "根目录 / 中路径", name: "报告 (2)" }),
    ];
    expect(selectKeepEntries(entries, [{ kind: "keepOldest" }]).keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, [{ kind: "keepNewest" }]).keepIds).toEqual(["b"]);
    expect(selectKeepEntries(entries, []).keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, [{ kind: "keepFolder", folder: { id: "preferred", name: "收藏" } }]).keepIds).toEqual(["b"]);
    expect(selectKeepEntries(entries, [{ kind: "keepFolder", folder: { id: "missing", name: "空" } }]).keepIds).toEqual(["a"]);
    expect(selectKeepEntries(entries, [{ kind: "deleteCopyName" }]).keepIds).toEqual(["a"]);
    expect(selectKeepEntries([row("b"), row("a")], [{ kind: "keepOldest" }]).keepIds).toEqual(["a"]);
    expect(selectKeepEntries([row("b", { createdAt: null }), row("a", { createdAt: null })], [{ kind: "keepOldest" }]).keepIds).toEqual(["a"]);
  });
  it("dup_06_never_delete_all_in_group", () => {
    expect(selectKeepEntries([], rules).deleteIds).toEqual([]);
    expect(selectKeepEntries([row("one")], rules).deleteIds).toEqual([]);
    expect(selectKeepEntries([row("a", { starred: true }), row("b", { inCollections: 1 })], rules).deleteIds).toEqual([]);
  });
});

describe("DUP-10 copy choices", () => {
  it("dup_10_a_tick_changes_only_its_copy", () => {
    const entries = [row("a"), row("b"), row("c"), row("d")];
    const check = (state: GroupChoiceState, depth: number) => {
      if (depth === 0) return;
      const before = new Set(resolveGroupChoice(entries, state, rules).deleteIds);
      for (const entry of entries) {
        const next = toggleCopy(entries, state, entry.id, rules);
        const after = new Set(resolveGroupChoice(entries, next, rules).deleteIds);
        for (const candidate of entries) {
          const expected = candidate.id === entry.id ? !before.has(candidate.id) : before.has(candidate.id);
          expect(after.has(candidate.id), `depth=${depth} click=${entry.id} check=${candidate.id}`).toBe(expected);
        }
        check(next, depth - 1);
      }
    };

    check({ leftOut: false }, 5);
    check({ leftOut: true }, 3);
  });

  it("dup_10_every_copy_can_be_ticked", () => {
    const pair = [row("a"), row("b")];
    let state = toggleCopy(pair, { leftOut: false }, "a", rules);
    expect(resolveGroupChoice(pair, state, rules)).toMatchObject({
      keepIds: [],
      deleteIds: ["a", "b"],
      boxState: "checked",
    });
    expect(state.manual).toEqual({ trashIds: ["a", "b"], keepNone: true });

    const withProtected = [
      row("a", { starred: true }),
      row("b", { inCollections: 1 }),
    ];
    state = { leftOut: false };
    state = toggleCopy(withProtected, state, "a", rules);
    state = toggleCopy(withProtected, state, "b", rules);
    expect(resolveGroupChoice(withProtected, state, rules)).toMatchObject({
      keepIds: [],
      deleteIds: ["a", "b"],
      boxState: "checked",
    });
    expect(state.manual).toEqual({ trashIds: ["a", "b"], keepNone: true });

    const single = [row("only")];
    const singleState = toggleCopy(single, { leftOut: false }, "only", rules);
    expect(resolveGroupChoice(single, singleState, rules)).toMatchObject({
      keepIds: [],
      deleteIds: ["only"],
      boxState: "checked",
    });
  });

  it("dup_10_new_copy_is_never_ticked", () => {
    const before = [row("a"), row("b")];
    const after = [row("a"), row("b"), row("c")];

    const keepNoneState: GroupChoiceState = { manual: { trashIds: ["a", "b"], keepNone: true }, leftOut: false };
    expect(resolveGroupChoice(after, keepNoneState, rules)).toMatchObject({
      keepIds: ["c"],
      deleteIds: ["a", "b"],
      boxState: "checked",
    });

    const partialState: GroupChoiceState = { manual: { trashIds: ["b"], keepNone: false }, leftOut: false };
    expect(resolveGroupChoice(before, partialState, rules).deleteIds).toEqual(["b"]);
    expect(resolveGroupChoice(after, partialState, rules)).toMatchObject({
      keepIds: ["a", "c"],
      deleteIds: ["b"],
      boxState: "indeterminate",
    });
  });

  it("dup_10_rules_choose_again_when_the_kept_copy_is_gone", () => {
    const before = [
      row("a", { createdAt: "2024-01-03T00:00:00Z" }),
      row("b", { createdAt: "2024-01-02T00:00:00Z" }),
      row("c", { createdAt: "2024-01-01T00:00:00Z" }),
    ];
    let state: GroupChoiceState = { leftOut: false };
    state = toggleCopy(before, state, "b", rules);
    expect(state.manual).toEqual({ trashIds: ["a"], keepNone: false });
    state = toggleCopy(before, state, "b", rules);
    expect(state.manual).toEqual({ trashIds: ["a", "b"], keepNone: false });

    const afterVanished = before.slice(0, 2);
    expect(resolveGroupChoice(afterVanished, state, [{ kind: "keepOldest" }])).toMatchObject({
      keepIds: ["b"],
      deleteIds: ["a"],
      boxState: "checked",
    });
  });

  it("dup_10_untick_last_leaves_group_out", () => {
    const entries = [row("a"), row("b"), row("c"), row("d")];
    let state: GroupChoiceState = { leftOut: false };
    state = toggleCopy(entries, state, "b", rules);
    state = toggleCopy(entries, state, "c", rules);
    expect(resolveGroupChoice(entries, state, rules).deleteIds).toEqual(["d"]);

    state = toggleCopy(entries, state, "d", rules);
    expect(state.leftOut).toBe(true);
    expect(resolveGroupChoice(entries, state, rules)).toMatchObject({
      keepIds: ["a", "b", "c", "d"],
      deleteIds: [],
      boxState: "unchecked",
    });
  });

  it("dup_10_tick_in_left_out_group", () => {
    const entries = [row("a"), row("b"), row("c"), row("d")];
    const state = toggleCopy(entries, { leftOut: true }, "b", rules);
    expect(state.leftOut).toBe(false);
    expect(resolveGroupChoice(entries, state, rules)).toMatchObject({
      keepIds: ["a", "c", "d"],
      deleteIds: ["b"],
      boxState: "indeterminate",
    });
  });

  it("dup_10_group_box_states", () => {
    const entries = [row("a"), row("b"), row("c"), row("d")];
    expect(groupBoxState(entries, { leftOut: true }, rules)).toBe("unchecked");
    expect(groupBoxState(entries, { manual: { trashIds: ["c", "d"], keepNone: false }, leftOut: false }, rules)).toBe("indeterminate");
    expect(groupBoxState(entries, { manual: { trashIds: ["b", "c", "d"], keepNone: false }, leftOut: false }, rules)).toBe("checked");
    expect(groupBoxState(entries, { manual: { trashIds: ["a", "b", "c", "d"], keepNone: true }, leftOut: false }, rules)).toBe("checked");
    expect(groupBoxState(entries, { leftOut: false }, rules)).toBe("checked");

    const protectedPair = [row("starred", { starred: true }), row("collected", { inCollections: 1 }), row("plain")];
    expect(groupBoxState(protectedPair, { leftOut: false }, rules)).toBe("unchecked");

    const leftOutWithManual = toggleGroupBox(entries, { manual: { trashIds: ["c", "d"], keepNone: false }, leftOut: true }, true);
    expect(resolveGroupChoice(entries, leftOutWithManual, rules).keepIds).toEqual(["a", "b"]);

    const leftOutWithKeepNone = toggleGroupBox(entries, { manual: { trashIds: ["a", "b", "c", "d"], keepNone: true }, leftOut: true }, true);
    expect(leftOutWithKeepNone).toEqual({ leftOut: false });
    expect(resolveGroupChoice(entries, leftOutWithKeepNone, [{ kind: "keepOldest" }]).keepIds).toEqual(["a"]);

    const leftOut = toggleGroupBox(entries, { manual: { trashIds: ["b", "c", "d"], keepNone: false }, leftOut: false }, false);
    expect(resolveGroupChoice(entries, leftOut, rules).deleteIds).toEqual([]);
  });

  it("dup_10_protected_copy_can_be_ticked", () => {
    const entries = [row("starred", { starred: true }), row("collected", { inCollections: 2 }), row("plain")];
    let state: GroupChoiceState = { leftOut: false };
    expect(resolveGroupChoice(entries, state, rules).deleteIds).toEqual([]);

    state = toggleCopy(entries, state, "starred", rules);
    expect(resolveGroupChoice(entries, state, rules).deleteIds).toEqual(["starred"]);
    state = toggleCopy(entries, state, "collected", rules);
    expect(resolveGroupChoice(entries, state, rules)).toMatchObject({
      keepIds: ["plain"],
      deleteIds: ["starred", "collected"],
    });
    expect(resolveGroupChoice(entries, state, [{ kind: "keepNewest" }]).keepIds).toEqual(["plain"]);
  });
});
