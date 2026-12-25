// Review UI-A, A1 (BRN-06, BRN-07): opening 批量重命名 never ends the task that is still running.
import { act, render, renderHook, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useBatchRename } from "../../src/app/hooks/useBatchRename";
import type { BatchRenameOpenRequest, BatchRunItem } from "../../src/domain/batchRename";
import type { DriveEntry } from "../../src/domain/drive";
import { BatchRenameDialog } from "../../src/features/batch-rename";
import type { DrivePort } from "../../src/features/files";
import { deferred } from "./transfer-fixture";

type RenameInput = Parameters<NonNullable<DrivePort["renameEntry"]>>[0];

const file = (id: string, name = `${id}.txt`): DriveEntry => ({
  id, name, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false,
});
const items = (...ids: string[]): BatchRunItem[] =>
  ids.map((id) => ({ entryId: id, originalName: `${id}.txt`, newName: `${id}-new.txt` }));
const request = (ids: string[], onRenamed = vi.fn()): BatchRenameOpenRequest => ({
  entries: ids.map((id) => ({ id, name: `${id}.txt`, kind: "file" as const })), onRenamed, onFinished: vi.fn(),
});

/** The names the fake drive holds; the first rename or name check of a test waits for `gate`. */
function mount(gated: "rename" | "getEntry", gate: Promise<void>) {
  const names = new Map<string, string>();
  let held = true;
  const hold = async (call: typeof gated) => {
    if (call === gated && held) {
      held = false;
      await gate;
    }
  };
  const renameEntry = vi.fn(async ({ entryId, newName }: RenameInput) => {
    await hold("rename");
    names.set(entryId, newName);
    return { status: "renamed" as const, entry: file(entryId, newName) };
  });
  const getEntry = async ({ entryId }: { entryId: string }) => {
    await hold("getEntry");
    return file(entryId, names.get(entryId));
  };
  const siblingNames = async ({ entryIds }: { entryIds: string[] }) =>
    entryIds.map((entryId) => ({ entryId, parentId: null, siblingNames: [] }));
  const onContentRevision = vi.fn();
  const drivePort = { renameEntry, getEntry };
  const hook = renderHook(() => useBatchRename({ sessionId: "s", drivePort, siblingNames, onContentRevision }));
  return { ...hook, names, renameEntry, onContentRevision };
}

it("A1 a second 批量重命名 leaves the running batch alone", async () => {
  const gate = deferred<void>();
  const { result, names, onContentRevision } = mount("rename", gate.promise);
  const first = request(["a", "b"]);
  act(() => result.current.open(first));
  act(() => result.current.startRename(items("a", "b")));
  act(() => result.current.closeDialog());
  act(() => result.current.open(request(["c", "d"])));
  act(() => result.current.closeDialog());
  await act(async () => gate.resolve());

  expect([...names.values()]).toEqual(["a-new.txt", "b-new.txt"]);
  expect(first.onRenamed).toHaveBeenCalledTimes(2);
  expect(first.onFinished).toHaveBeenCalledTimes(1);
  expect(onContentRevision).toHaveBeenCalledTimes(1);
  expect(result.current.summary?.results).toHaveLength(2);
  expect(result.current.canUndo).toBe(true);
});

it("A1 a second 批量重命名 during the check before an undo lets the undo run", async () => {
  const gate = deferred<void>();
  const { result, names } = mount("getEntry", gate.promise);
  act(() => result.current.open(request(["a", "b"])));
  await act(async () => result.current.startRename(items("a", "b")));
  act(() => result.current.startUndo());
  act(() => result.current.open(request(["c", "d"])));
  await act(async () => gate.resolve());

  expect([...names.values()]).toEqual(["a.txt", "b.txt"]);
  expect(result.current.summary?.kind).toBe("undo");
  expect(result.current.dialogOpen).toBe(false);
});

it.each([
  ["a running batch", "rename", "正在重命名 1 / 2"],
  ["the check before an undo", "getEntry", "正在撤销 0 / 2"],
] as const)("A1 the dialog shows the progress of %s and does not take the new request", async (_, gated, progress) => {
  const gate = deferred<void>();
  const { result } = mount(gated, gate.promise);
  const first = request(["a", "b"]);
  act(() => result.current.open(first));
  await act(async () => result.current.startRename(items("a", "b")));
  if (gated === "getEntry") act(() => result.current.startUndo());
  act(() => result.current.closeDialog());
  act(() => result.current.open(request(["c", "d"])));

  expect(result.current.dialogOpen).toBe(true);
  expect(result.current.request).toBe(first);
  render(<BatchRenameDialog controller={result.current} port={result.current.port} sessionId="s" />);
  expect(screen.getByText("正在重命名，完成后再试")).toBeVisible();
  expect(screen.getByText(progress)).toBeVisible();
  expect(screen.queryByRole("grid")).toBeNull();
  await act(async () => gate.resolve());
});

it("A1 停止 during the check before an undo changes no name and keeps the undo", async () => {
  const gate = deferred<void>();
  const { result, names, renameEntry } = mount("getEntry", gate.promise);
  act(() => result.current.open(request(["a", "b"])));
  await act(async () => result.current.startRename(items("a", "b")));
  act(() => result.current.startUndo());
  act(() => result.current.stop());
  await act(async () => gate.resolve());
  expect(renameEntry).toHaveBeenCalledTimes(2);
  expect(result.current.progress?.running ?? false).toBe(false);
  expect(result.current.summary?.kind).toBe("rename");
  expect(result.current.canUndo).toBe(true);

  await act(async () => result.current.startUndo());
  expect(result.current.summary?.kind).toBe("undo");
  expect([...names.values()]).toEqual(["a.txt", "b.txt"]);
});

it("A1 a new batch opens as before once the task has ended", async () => {
  const { result } = mount("rename", Promise.resolve());
  act(() => result.current.open(request(["a"])));
  await act(async () => result.current.startRename(items("a")));
  expect(result.current.summary).not.toBeNull();
  const next = request(["c", "d"]);
  act(() => result.current.open(next));
  expect(result.current.request).toBe(next);
  expect(result.current.summary).toBeNull();
  render(<BatchRenameDialog controller={result.current} port={null} sessionId="s" />);
  expect(screen.queryByText("正在重命名，完成后再试")).toBeNull();
  expect(screen.getByRole("grid")).toBeVisible();
});
