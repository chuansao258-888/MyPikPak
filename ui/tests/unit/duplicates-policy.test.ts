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
  it("dup_10_ticking_the_kept_copy_hands_over", () => {
    const pair = [row("a"), row("b")];
    const swapped = toggleCopy(pair, { leftOut: false }, "a", rules);
    expect(resolveGroupChoice(pair, swapped, rules)).toMatchObject({ keepIds: ["b"], deleteIds: ["a"] });

    const three = [
      row("a", { createdAt: "2024-01-01T00:00:00Z" }),
      row("b", { createdAt: "2024-01-02T00:00:00Z" }),
      row("c", { createdAt: "2024-01-03T00:00:00Z" }),
    ];
    const handedOff = toggleCopy(three, { leftOut: false }, "a", rules);
    expect(resolveGroupChoice(three, handedOff, rules)).toMatchObject({ keepIds: ["b"], deleteIds: ["a", "c"] });

    const withProtected = [
      row("a"),
      row("b"),
      row("protected", { starred: true, createdAt: "2024-01-03T00:00:00Z" }),
      row("collected", { inCollections: 1 }),
    ];
    const protectedHandoff = toggleCopy(withProtected, { manualKeep: ["a"], leftOut: false }, "a", rules);
    expect(resolveGroupChoice(withProtected, protectedHandoff, rules)).toMatchObject({
      keepIds: ["protected"],
      deleteIds: ["a", "b", "collected"],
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
    expect(groupBoxState(entries, { manualKeep: ["a", "b"], leftOut: false }, rules)).toBe("indeterminate");
    expect(groupBoxState(entries, { manualKeep: ["a"], leftOut: false }, rules)).toBe("checked");
    expect(groupBoxState(entries, { leftOut: false }, rules)).toBe("checked");

    const protectedPair = [row("starred", { starred: true }), row("collected", { inCollections: 1 }), row("plain")];
    expect(groupBoxState(protectedPair, { leftOut: false }, rules)).toBe("unchecked");

    const leftOutWithManual = toggleGroupBox(entries, { manualKeep: ["a", "b"], leftOut: true }, true);
    expect(resolveGroupChoice(entries, leftOutWithManual, rules).keepIds).toEqual(["a", "b"]);
    const leftOut = toggleGroupBox(entries, { manualKeep: ["a"], leftOut: false }, false);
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

  it("dup_10_at_least_one_copy_stays", () => {
    const entries = [row("a"), row("b"), row("c"), row("d")];
    const initial: GroupChoiceState = { leftOut: false };
    const keyOf = (state: GroupChoiceState) => `${state.leftOut ? "out" : "in"}:${[...(state.manualKeep ?? [])].sort().join(",")}`;
    const queue = [initial];
    const seen = new Set([keyOf(initial)]);
    let checked = 0;

    while (queue.length > 0) {
      const state = queue.shift()!;
      const plan = resolveGroupChoice(entries, state, rules);
      checked += 1;
      expect(plan.keepIds.length, keyOf(state)).toBeGreaterThan(0);
      expect(plan.deleteIds.length, keyOf(state)).toBeLessThan(entries.length);
      expect(plan.keepIds.length + plan.deleteIds.length).toBe(entries.length);

      const nextStates = [
        ...entries.map((entry) => toggleCopy(entries, state, entry.id, rules)),
        toggleGroupBox(entries, state, true),
        toggleGroupBox(entries, state, false),
      ];
      for (const next of nextStates) {
        const nextPlan = resolveGroupChoice(entries, next, rules);
        expect(nextPlan.keepIds.length, keyOf(next)).toBeGreaterThan(0);
        const key = keyOf(next);
        if (!seen.has(key)) {
          seen.add(key);
          queue.push(next);
        }
      }
    }

    expect(checked).toBe(seen.size);
    expect(checked).toBeGreaterThan(15);
  });
});
