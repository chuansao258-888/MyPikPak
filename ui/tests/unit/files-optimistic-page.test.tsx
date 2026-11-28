import { expect, it } from "vitest";
import { beginOptimisticFilesOperation, createInitialFilesState, rollbackOptimisticFilesOperation } from "../../src/features/files/state/reducer";
import type { DriveEntry } from "../../src/features/files";

const entry = (id: string, name: string): DriveEntry => ({ id, name, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false });

it("BRW-B13 FilesPage projection removes selected trash rows immediately and restores the rejected row at its index", () => {
  const a = entry("a", "甲"); const b = entry("b", "乙");
  let state = { ...createInitialFilesState("s"), items: [a, b], selectedIds: [b.id] };
  state = beginOptimisticFilesOperation(state, "trash-b", { id: "trash-b", kind: "remove", entry: b, snapshotIndex: 1 });
  expect(state.items).toEqual([a]);
  expect(state.selectedIds).toEqual([]);
  expect(rollbackOptimisticFilesOperation(state, ["trash-b"]).items).toEqual([a, b]);
});

it("BRW-B13 patches rename/star and inserts an inert pending folder before its receipt", () => {
  const old = entry("a", "旧名");
  let state = { ...createInitialFilesState("s"), items: [old] };
  state = beginOptimisticFilesOperation(state, "rename", { id: "rename", kind: "patch", entry: old, patch: { name: "新名", starred: true } });
  expect(state.items[0]).toMatchObject({ name: "新名", starred: true });
  const pending = { ...entry("pending:new", "新文件夹"), kind: "folder" as const, category: "folder" as const, sizeBytes: null };
  expect(beginOptimisticFilesOperation(state, "create", { id: "create", kind: "add", entry: pending }).items.map((item) => item.id)).toContain("pending:new");
});
