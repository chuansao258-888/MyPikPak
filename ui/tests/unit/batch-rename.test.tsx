import fs from "node:fs";
import path from "node:path";
import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useBatchRename } from "../../src/app/hooks/useBatchRename";
import type { BatchRenameController, BatchRenameOpenRequest, BatchRenamePort, BatchRunItem, SiblingNamesEntry } from "../../src/domain/batchRename";
import type { DriveEntry } from "../../src/domain/drive";
import { BatchRenameDialog } from "../../src/features/batch-rename";
import { useBatchRenameDraft } from "../../src/features/batch-rename/hooks/useBatchRenameDraft";
import { RegexEvaluationError } from "../../src/features/batch-rename/domain/regexEvaluator";
import { FilesPage, type DrivePort } from "../../src/features/files";
import { CollectionsPage } from "../../src/features/collections";
import { SearchResultsPage, type SearchHit, type SearchPort } from "../../src/features/search";
import { PreviewTable } from "../../src/features/batch-rename/components/PreviewTable";
import { validateBatch } from "../../src/features/batch-rename/domain/validate";

it("brn_ux_03_preview_row_style", () => {
  const rows = validateBatch([
    { entry: file("a", "a.txt"), originalName: "a.txt", newName: "a 1.txt" },
    { entry: file("b", "b.txt"), originalName: "b.txt", newName: "b 2.txt" },
  ], new Map([
    ["a", { parentId: null, siblingNames: [] }],
    ["b", { parentId: null, siblingNames: [] }],
  ])).rows;
  const { container } = render(<PreviewTable rows={rows} onMove={vi.fn()} onReorder={vi.fn()} />);
  const tableRows = [...container.querySelectorAll<HTMLTableRowElement>("tbody tr")];
  expect(tableRows).toHaveLength(2);
  expect(getComputedStyle(tableRows[0]!).backgroundColor).toBe(getComputedStyle(tableRows[1]!).backgroundColor);
  expect(tableRows[0]!.querySelector('[aria-label="上移一项"]')).toBeNull();
  expect(tableRows[1]!.querySelector('[aria-label="上移一项"]')).toBeInTheDocument();
});

const file = (id: string, name: string): DriveEntry => ({
  id, name, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false,
});

const renamed = (id: string, name: string): { status: "renamed"; entry: DriveEntry } => ({
  status: "renamed", entry: file(id, name),
});

const runItems = (ids: string[], suffix: string): BatchRunItem[] =>
  ids.map((id) => ({ entryId: id, originalName: `${id}.txt`, newName: `${id}${suffix}.txt` }));

function request(entries: DriveEntry[], onRenamed = vi.fn(), onFinished = vi.fn()): BatchRenameOpenRequest {
  return {
    entries: entries.map((entry) => ({ id: entry.id, name: entry.name, kind: entry.kind })),
    onRenamed,
    onFinished,
  };
}

function port(renameEntry: NonNullable<DrivePort["renameEntry"]>, extra: Partial<BatchRenamePort> = {}): BatchRenamePort {
  return {
    rename: (input) => renameEntry(input),
    getEntry: async ({ entryId }) => file(entryId, `${entryId}-current.txt`),
    siblingNames: async ({ entryIds }) => entryIds.map((entryId) => ({ entryId, parentId: null, siblingNames: [] })),
    ...extra,
  };
}

const fakeGetEntry = async ({ entryId }: { entryId: string }) => file(entryId, `${entryId}.txt`);
const drive = (renameEntry: NonNullable<DrivePort["renameEntry"]>) => ({ renameEntry, getEntry: fakeGetEntry });

const renamedPort = (calls: { entryId: string; requestId: string; newName: string }[]) => port(
  async (input) => {
    calls.push({ entryId: input.entryId, requestId: input.requestId, newName: input.newName });
    return renamed(input.entryId, input.newName);
  },
);

it("brn_01_entry_in_selection_bar_and_menu", async () => {
  const onBatchRename = vi.fn();
  render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()} onBatchRename={onBatchRename}
    drivePort={{ listDirectory: async () => ({ items: [file("a", "甲.txt"), file("b", "乙.txt")], nextCursor: null }), renameEntry: vi.fn() }} />);
  const [first, second] = await screen.findAllByRole("option");
  fireEvent.click(first!);
  fireEvent.click(second!, { ctrlKey: true });
  expect(screen.getByRole("button", { name: "批量重命名…" })).toBeVisible();
  fireEvent.contextMenu(second!);
  expect(await screen.findByRole("menuitem", { name: "批量重命名…" })).toBeVisible();
});

it("brn_04_numbering_follows_view_order_and_reorder", async () => {
  const entries = [file("a", "a.txt"), file("b", "b.txt"), file("c", "c.txt")];
  const stableRequest = request(entries);
  const draftHook = renderHook(() => useBatchRenameDraft({ request: stableRequest, port: null, sessionId: "s" }));
  act(() => draftHook.result.current.addRule("number"));
  const ruleId = draftHook.result.current.rules[0]!.id;
  act(() => draftHook.result.current.updateRule(ruleId, { template: "{n}" }));
  expect(draftHook.result.current.rows.map((row) => row.newName)).toEqual(["1.txt", "2.txt", "3.txt"]);
  act(() => draftHook.result.current.moveEntry("c", -1));
  expect(draftHook.result.current.rows.map((row) => row.newName)).toEqual(["1.txt", "2.txt", "3.txt"]);
  expect(draftHook.result.current.rows.map((row) => row.entry.id)).toEqual(["a", "c", "b"]);
  act(() => draftHook.result.current.reorderEntry(2, 0));
  expect(draftHook.result.current.rows.map((row) => row.entry.id)).toEqual(["b", "a", "c"]);
});

it("brn_03_regex_timeout_terminates_worker", async () => {
  const evaluator = vi.fn(async (_names: readonly string[], rule: { find: string }, timeoutMs: number): Promise<string[]> => {
    expect(rule.find).toBe("((a|aa))+$");
    expect(timeoutMs).toBeLessThanOrEqual(300);
    throw new RegexEvaluationError("表达式过于复杂");
  });
  const stableRequest = request([file("a", `${"a".repeat(80)}!.txt`)]);
  const { result } = renderHook(() => useBatchRenameDraft({
    request: stableRequest, port: null, sessionId: "s", regexEvaluator: evaluator,
  }));
  act(() => result.current.addRule("replace"));
  const id = result.current.rules[0]!.id;
  act(() => result.current.updateRule(id, { find: "((a|aa))+$", regex: true }));
  await waitFor(() => expect(result.current.ruleIssues.get(id)).toBe("表达式过于复杂"));
  expect(result.current.rows[0]?.newName).toBe(`${"a".repeat(80)}!.txt`);
  expect(evaluator).toHaveBeenCalledTimes(1);
});

it("brn_05_sibling_names_unloaded_page_conflict", async () => {
  const entries = [file("a", "a.txt"), file("b", "b.txt")];
  const siblingPort = port(vi.fn(), {
    siblingNames: async ({ entryIds }): Promise<SiblingNamesEntry[]> => entryIds.map((entryId) => ({
      entryId,
      parentId: "page-2",
      siblingNames: entryId === "a" ? ["a-x.txt"] : [],
    })),
  });
  const stableRequest = request(entries);
  const { result } = renderHook(() => useBatchRenameDraft({ request: stableRequest, port: siblingPort, sessionId: "s" }));
  act(() => result.current.addRule("add"));
  const ruleId = result.current.rules[0]!.id;
  act(() => result.current.updateRule(ruleId, { position: "suffix", text: "-x" }));
  await waitFor(() => expect(result.current.rows[0]?.status).toBe("error"));
  expect(result.current.rows[0]?.error).toBe("与同目录现有条目重名");
  expect(result.current.rows[1]?.status).toBe("ready");
});

it("brn_05_partial_sibling_response_warns", async () => {
  const entries = [file("a", "a.txt"), file("b", "b.txt")];
  const siblingPort = port(vi.fn(), {
    siblingNames: async (): Promise<SiblingNamesEntry[]> => [{ entryId: "a", parentId: "p", siblingNames: [] }],
  });
  const stableRequest = request(entries);
  const { result } = renderHook(() => useBatchRenameDraft({ request: stableRequest, port: siblingPort, sessionId: "s" }));
  act(() => result.current.addRule("add"));
  const id = result.current.rules[0]!.id;
  act(() => result.current.updateRule(id, { text: "-new" }));
  await waitFor(() => expect(result.current.rows[1]?.warning).toBe("无法检查与现有文件重名"));
  expect(result.current.rows[1]?.status).toBe("ready");
  expect(result.current.indexUnavailable).toBe(true);
});

function controller(overrides: Partial<BatchRenameController>): BatchRenameController {
  const base: BatchRenameController = {
    port: null, request: null, dialogOpen: true, busyNotice: false, progress: null, summary: null, failedTargets: null, canUndo: false,
    open: vi.fn(), closeDialog: vi.fn(), stop: vi.fn(), startRename: vi.fn(), startUndo: vi.fn(),
    retryFailed: vi.fn(), showFailed: vi.fn(), dismissSummary: vi.fn(),
  };
  return { ...base, ...overrides };
}

it("brn_05_index_unavailable_warns", async () => {
  const entries = [file("a", "a.txt")];
  const unavailable = port(vi.fn(), {
    siblingNames: async () => { throw { code: "storage_failed", retry: "manual" }; },
  });
  const startRename = vi.fn();
  render(<BatchRenameDialog sessionId="s" port={unavailable}
    controller={controller({ port: unavailable, request: request(entries), startRename })} />);
  expect(await screen.findByText("无法检查与现有文件重名，仍可继续。")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "添加" }));
  fireEvent.change(screen.getByLabelText("文本"), { target: { value: "-x" } });
  await waitFor(() => expect(screen.getByRole("button", { name: /重命名/ })).toBeEnabled());
});

it("UI-55 the empty rule list has a title and a hint, and the check box the gap of the other controls", () => {
  render(<BatchRenameDialog sessionId="s" port={null} controller={controller({ request: request([file("a", "a.txt")]) })} />);
  expect(screen.getByText("尚未添加规则")).toBeVisible();
  expect(screen.getByText("添加后会立即在右侧预览。")).toBeVisible();
  // The gap of the row is the whole distance: a margin of the box would come on top of it.
  const css = fs.readFileSync(path.resolve(__dirname, "../../src/components/styles/components/select.css"), "utf8");
  expect(css).toMatch(/\.mp-checkbox-box \{[^}]*margin: 0 0 0 var\(--space-4\);/);
});

it("brn_09_keyboard_and_status_text", async () => {
  const entries = [file("a", "a.txt"), file("b", "b.txt")];
  const closeDialog = vi.fn();
  render(<BatchRenameDialog sessionId="s" port={null}
    controller={controller({ request: request(entries), closeDialog })} />);
  fireEvent.click(screen.getByRole("button", { name: "添加" }));
  fireEvent.change(screen.getByLabelText("文本"), { target: { value: "-x" } });
  expect(await screen.findAllByText(/可执行/)).toHaveLength(3);
  const grid = screen.getByRole("grid");
  expect(grid).toHaveAttribute("aria-readonly", "true");
  expect(screen.getAllByRole("button", { name: "上移一项" }).length).toBeGreaterThan(0);
  expect(screen.getAllByRole("button", { name: "下移一项" }).length).toBeGreaterThan(0);
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(closeDialog).toHaveBeenCalled());
});

it("brn_06_sequential_calls_and_progress", async () => {
  const calls: { entryId: string; requestId: string; newName: string }[] = [];
  let active = 0;
  let maxActive = 0;
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => {
    active += 1;
    maxActive = Math.max(maxActive, active);
    calls.push({ entryId: input.entryId, requestId: input.requestId, newName: input.newName });
    await Promise.resolve();
    active -= 1;
    return renamed(input.entryId, input.newName);
  });
  const onRenamed = vi.fn();
  const req = request([file("a", "a.txt"), file("b", "b.txt"), file("c", "c.txt")], onRenamed);
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename) }));
  act(() => result.current.open(req));
  act(() => result.current.startRename(runItems(["a", "b", "c"], "-x")));
  await waitFor(() => expect(result.current.summary).not.toBeNull());
  expect(maxActive).toBe(1);
  expect(calls.map((call) => call.entryId)).toEqual(["a", "b", "c"]);
  expect(new Set(calls.map((call) => call.requestId)).size).toBe(3);
  expect(result.current.progress).toMatchObject({ index: 3, total: 3, running: false });
  expect(onRenamed).toHaveBeenCalledTimes(3);
});

it("F03 an old undo and close cannot act on a newer batch result", async () => {
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) =>
    renamed(input.entryId, input.newName));
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename) }));
  await act(async () => result.current.open(request([file("a", "a.txt")])));
  await act(async () => result.current.startRename(runItems(["a"], "-1")));
  const { startUndo: oldUndo, dismissSummary: oldClose } = result.current;
  expect(result.current.summary?.results[0]?.entryId).toBe("a");
  await act(async () => result.current.open(request([file("b", "b.txt")])));
  await act(async () => result.current.startRename(runItems(["b"], "-2")));
  await act(async () => oldUndo());
  act(() => oldClose());
  expect(result.current.summary?.results[0]?.entryId).toBe("b");
  expect(result.current.canUndo).toBe(true);
  expect(rename).toHaveBeenCalledTimes(2);
});

it("F03 undo still runs when the toast dismisses summary on action click", async () => {
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) =>
    renamed(input.entryId, input.newName));
  const getEntry = vi.fn(async ({ entryId }: { entryId: string }) => file(entryId, `${entryId}-1.txt`));
  const siblingNames = vi.fn(async ({ entryIds }: { entryIds: string[] }) =>
    entryIds.map((entryId) => ({ entryId, parentId: null, siblingNames: [] })));
  const onRenamed = vi.fn();
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: { renameEntry: rename, getEntry }, siblingNames }));
  await act(async () => result.current.open(request([file("a", "a.txt")], onRenamed)));
  await act(async () => result.current.startRename(runItems(["a"], "-1")));
  await act(async () => {
    result.current.startUndo();
    result.current.dismissSummary();
  });
  await waitFor(() => expect(rename).toHaveBeenCalledTimes(2));
  expect(rename.mock.calls[1]?.[0]).toMatchObject({ entryId: "a", newName: "a.txt" });
  expect(onRenamed).toHaveBeenCalledTimes(2);
});

it("brn_06_stop_after_current", async () => {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => {
    if (input.entryId === "a") await gate;
    return renamed(input.entryId, input.newName);
  });
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename) }));
  act(() => result.current.open(request([file("a", "a.txt"), file("b", "b.txt")])));
  act(() => result.current.startRename(runItems(["a", "b"], "-x")));
  await waitFor(() => expect(rename).toHaveBeenCalledTimes(1));
  act(() => result.current.stop());
  act(() => release());
  await waitFor(() => expect(result.current.summary).not.toBeNull());
  expect(rename).toHaveBeenCalledTimes(1);
  expect(result.current.progress).toMatchObject({ running: false, stopped: true });
  expect(result.current.summary?.results.map((item) => item.entryId)).toEqual(["a"]);
});

it("brn_06_close_dialog_keeps_running", async () => {
  const resolvers: (() => void)[] = [];
  const rename = vi.fn((input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) =>
    new Promise<ReturnType<typeof renamed>>((resolve) => {
      resolvers.push(() => resolve(renamed(input.entryId, input.newName)));
    }));
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename) }));
  act(() => result.current.open(request([file("a", "a.txt"), file("b", "b.txt")])));
  act(() => result.current.startRename(runItems(["a", "b"], "-x")));
  await waitFor(() => expect(resolvers).toHaveLength(1));
  act(() => result.current.closeDialog());
  expect(result.current.dialogOpen).toBe(false);
  act(() => resolvers[0]!());
  await waitFor(() => expect(resolvers).toHaveLength(2));
  act(() => resolvers[1]!());
  await waitFor(() => expect(result.current.summary).not.toBeNull());
  expect(rename).toHaveBeenCalledTimes(2);
  expect(result.current.summary?.results).toHaveLength(2);
});

it("brn_07_summary_and_undo_restores_names", async () => {
  const calls: { entryId: string; requestId: string; newName: string }[] = [];
  const onRenamed = vi.fn();
  const base = renamedPort(calls);
  let current: Record<string, string> = {};
  const undoPort = port(base.rename, {
    getEntry: async ({ entryId }) => file(entryId, current[entryId] ?? `${entryId}.txt`),
    siblingNames: async ({ entryIds }) => entryIds.map((entryId) => ({ entryId, parentId: "p", siblingNames: [] })),
  });
  const req = request([file("a", "a.txt"), file("b", "b.txt")], onRenamed);
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: { renameEntry: undoPort.rename, getEntry: undoPort.getEntry }, siblingNames: undoPort.siblingNames }));
  act(() => result.current.open(req));
  act(() => result.current.startRename(runItems(["a", "b"], "-new")));
  await waitFor(() => expect(result.current.summary?.kind).toBe("rename"));
  expect(result.current.summary?.results.every((item) => item.outcome === "succeeded")).toBe(true);
  expect(result.current.canUndo).toBe(true);
  current = { a: "a-new.txt", b: "b-new.txt" };
  act(() => result.current.startUndo());
  await waitFor(() => expect(result.current.summary?.kind).toBe("undo"));
  expect(calls.slice(2).map((call) => call.newName)).toEqual(["a.txt", "b.txt"]);
  expect(calls[3]!.requestId).not.toBe(calls[1]!.requestId);
  expect(onRenamed).toHaveBeenLastCalledWith("b", "b.txt", expect.objectContaining({ id: "b" }));
  expect(result.current.canUndo).toBe(false);
});

it("brn_07_retry_failed_only", async () => {
  const calls: string[] = [];
  let failOnce = true;
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => {
    calls.push(input.entryId);
    if (input.entryId === "b" && failOnce) {
      failOnce = false;
      throw { code: "network", retry: "manual" };
    }
    return renamed(input.entryId, input.newName);
  });
  const req = request([file("a", "a.txt"), file("b", "b.txt"), file("c", "c.txt")]);
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename) }));
  act(() => result.current.open(req));
  act(() => result.current.startRename(runItems(["a", "b", "c"], "-x")));
  await waitFor(() => expect(result.current.summary).not.toBeNull());
  expect(result.current.summary?.results.filter((item) => item.outcome === "failed")).toHaveLength(1);
  calls.length = 0;
  act(() => result.current.retryFailed());
  await waitFor(() => expect(result.current.summary?.results.every((item) => item.outcome === "succeeded")).toBe(true));
  expect(calls).toEqual(["b"]);
});

it("brn_07_retry_after_undo_keeps_direction", async () => {
  const current = new Map([ ["a", "a.txt"] ]);
  let failUndoOnce = true;
  const writes: string[] = [];
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => {
    writes.push(input.newName);
    if (input.newName === "a.txt" && failUndoOnce) {
      failUndoOnce = false;
      throw { code: "network", retry: "manual" };
    }
    current.set(input.entryId, input.newName);
    return renamed(input.entryId, input.newName);
  });
  const getEntry = vi.fn(async ({ entryId }: { entryId: string }) => file(entryId, current.get(entryId)!));
  const siblingNames = vi.fn(async ({ entryIds }: { entryIds: string[] }): Promise<SiblingNamesEntry[]> =>
    entryIds.map((entryId) => ({ entryId, parentId: "p", siblingNames: [] })));
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: { renameEntry: rename, getEntry }, siblingNames }));
  act(() => result.current.open(request([file("a", "a.txt")])));
  act(() => result.current.startRename(runItems(["a"], "-new")));
  await waitFor(() => expect(result.current.canUndo).toBe(true));
  act(() => result.current.startUndo());
  await waitFor(() => expect(result.current.summary?.kind).toBe("undo"));
  expect(result.current.summary?.results[0]).toMatchObject({ outcome: "failed", direction: "undo" });
  act(() => result.current.retryFailed());
  await waitFor(() => expect(result.current.summary?.results[0]?.outcome).toBe("succeeded"));
  expect(writes).toEqual(["a-new.txt", "a.txt", "a.txt"]);
  expect(getEntry).toHaveBeenCalledTimes(2);
  expect(siblingNames).toHaveBeenCalledTimes(2);
});

it("brn_07_undo_skips_are_not_retried", async () => {
  const current = new Map([ ["a", "a.txt"] ]);
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => {
    current.set(input.entryId, input.newName);
    return renamed(input.entryId, input.newName);
  });
  const getEntry = async ({ entryId }: { entryId: string }) => file(entryId, current.get(entryId)!);
  const siblingNames = async ({ entryIds }: { entryIds: string[] }): Promise<SiblingNamesEntry[]> =>
    entryIds.map((entryId) => ({ entryId, parentId: "p", siblingNames: [] }));
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: { renameEntry: rename, getEntry }, siblingNames }));
  act(() => result.current.open(request([file("a", "a.txt")])));
  act(() => result.current.startRename(runItems(["a"], "-new")));
  await waitFor(() => expect(result.current.canUndo).toBe(true));
  current.set("a", "changed-elsewhere.txt");
  const writesBeforeUndo = rename.mock.calls.length;
  act(() => result.current.startUndo());
  await waitFor(() => expect(result.current.summary?.kind).toBe("undo"));
  expect(result.current.summary?.results[0]).toMatchObject({ outcome: "skipped", error: "名称已变化，跳过" });
  act(() => result.current.retryFailed());
  await Promise.resolve();
  expect(rename).toHaveBeenCalledTimes(writesBeforeUndo);
});

it("brn_07_undo_dropped_on_session_change", async () => {
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => renamed(input.entryId, input.newName));
  const { result, rerender } = renderHook(
    ({ sessionId }: { sessionId: string }) => useBatchRename({ sessionId, drivePort: drive(rename) }),
    { initialProps: { sessionId: "s1" } },
  );
  act(() => result.current.open(request([file("a", "a.txt")])));
  act(() => result.current.startRename(runItems(["a"], "-x")));
  await waitFor(() => expect(result.current.canUndo).toBe(true));
  rerender({ sessionId: "s2" });
  await waitFor(() => expect(result.current.canUndo).toBe(false));
  const before = rename.mock.calls.length;
  act(() => result.current.startUndo());
  await Promise.resolve();
  expect(rename.mock.calls.length).toBe(before);
});

it("brn_07_undo_skips_changed_or_conflicting", async () => {
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => renamed(input.entryId, input.newName));
  const current: Record<string, string> = { a: "renamed-elsewhere.txt", b: "b-new.txt" };
  const getEntry = vi.fn(async ({ entryId }: { entryId: string }) => file(entryId, current[entryId]!));
  const siblingNames = vi.fn(async ({ entryIds }: { entryIds: string[] }): Promise<SiblingNamesEntry[]> =>
    entryIds.map((entryId) => ({ entryId, parentId: "p", siblingNames: entryId === "b" ? ["b.txt"] : [] })));
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: { renameEntry: rename, getEntry }, siblingNames }));
  act(() => result.current.open(request([file("a", "a.txt"), file("b", "b.txt")])));
  act(() => result.current.startRename(runItems(["a", "b"], "-new")));
  await waitFor(() => expect(result.current.canUndo).toBe(true));
  const before = rename.mock.calls.length;
  act(() => result.current.startUndo());
  await waitFor(() => expect(result.current.summary?.kind).toBe("undo"));
  expect(rename.mock.calls.length).toBe(before);
  expect(result.current.summary?.results.map((item) => item.error)).toEqual(["名称已变化，跳过", "原名与现有条目重名，跳过"]);
});

it("brn_12_single_refresh_after_batch", async () => {
  const rename = vi.fn(async (input: Parameters<NonNullable<DrivePort["renameEntry"]>>[0]) => renamed(input.entryId, input.newName));
  const onRenamed = vi.fn();
  const onFinished = vi.fn();
  const onContentRevision = vi.fn();
  const entries = Array.from({ length: 120 }, (_, index) => file(`e${index}`, `e${index}.txt`));
  const req = request(entries, onRenamed, onFinished);
  const { result } = renderHook(() => useBatchRename({ sessionId: "s", drivePort: drive(rename), onContentRevision }));
  act(() => result.current.open(req));
  act(() => result.current.startRename(entries.map((entry) => ({ entryId: entry.id, originalName: entry.name, newName: `${entry.id}-x.txt` }))));
  await waitFor(() => expect(result.current.summary?.results).toHaveLength(120));
  expect(onRenamed).toHaveBeenCalledTimes(120);
  expect(onFinished).toHaveBeenCalledTimes(1);
  expect(onContentRevision).toHaveBeenCalledTimes(1);
});

it("brn_08_files_search_collections_update", async () => {
  // Files: the in-place reducer patch updates the visible row.
  const filesOnBatch = vi.fn();
  const files = render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()} onBatchRename={filesOnBatch}
    drivePort={{ listDirectory: async () => ({ items: [file("a", "甲.txt"), file("b", "乙.txt")], nextCursor: null }), renameEntry: vi.fn() }} />);
  const fileOptions = await screen.findAllByRole("option");
  fireEvent.click(fileOptions[0]!);
  fireEvent.click(fileOptions[1]!, { ctrlKey: true });
  fireEvent.click(screen.getByRole("button", { name: "批量重命名…" }));
  const filesRequest = filesOnBatch.mock.calls[0]![0] as BatchRenameOpenRequest;
  act(() => filesRequest.onRenamed("a", "甲-新.txt", file("a", "甲-新.txt")));
  expect(await screen.findByRole("option", { name: /甲-新/ })).toBeVisible();
  files.unmount();

  // Search: the hit mirror updates the visible result.
  const hits: SearchHit[] = [
    { id: "s-a", name: "甲.txt", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false, parentId: null, locationLabel: "全部文件", matchedRanges: [] },
    { id: "s-b", name: "乙.txt", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false, parentId: null, locationLabel: "全部文件", matchedRanges: [] },
  ];
  const searchPort: SearchPort = {
    query: async () => ({ items: hits, nextCursor: null, coverage: { source: "local", completeness: "complete", reason: null }, sortApplied: true }),
    historyList: async () => [], historyRemove: async () => [], historyClear: async () => [],
    indexStatus: async () => ({ phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null }, scannedDirectories: 1, indexedEntries: 2, supportedFilters: [], lastError: null }),
    cancelRebuild: async () => ({ phase: "active", generation: 1, coverage: { source: "local", completeness: "complete", reason: null }, scannedDirectories: 1, indexedEntries: 2, supportedFilters: [], lastError: null }),
    siblingNames: async () => [],
  };
  const searchOnBatch = vi.fn();
  const search = render(<SearchResultsPage sessionId="s" port={searchPort} active
    drivePort={{ listDirectory: async () => ({ items: [], nextCursor: null }), renameEntry: vi.fn() }}
    query={{ keyword: "甲", filter: null, token: 1 }} indexStatus={null}
    onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
    onSessionChanged={vi.fn()} onBatchRename={searchOnBatch} />);
  const hitOptions = await screen.findAllByRole("option");
  fireEvent.click(hitOptions[0]!);
  fireEvent.click(hitOptions[1]!, { ctrlKey: true });
  fireEvent.click(screen.getByRole("button", { name: "批量重命名…" }));
  const searchRequest = searchOnBatch.mock.calls[0]![0] as BatchRenameOpenRequest;
  act(() => searchRequest.onRenamed("s-a", "甲-新.txt", file("s-a", "甲-新.txt")));
  expect(await screen.findByRole("option", { name: /甲-新/ })).toBeVisible();
  search.unmount();

  // Collections: the renamed override reaches the visible collection row.
  const collectionEntry: DriveEntry = file("c-a", "片单甲.txt");
  const portImpl = {
    listTree: vi.fn(async () => [{ collectionId: "col", parentId: null, name: "片单", itemCount: 2, directItemCount: 2, createdAtMs: 1, updatedAtMs: 1 }]),
    create: vi.fn(), rename: vi.fn(), move: vi.fn(), delete: vi.fn(),
    listItems: vi.fn(async () => [
      { entryId: "c-a", addedAtMs: 1, entry: collectionEntry },
      { entryId: "c-b", addedAtMs: 1, entry: file("c-b", "片单乙.txt") },
    ]),
    setMemberships: vi.fn(), removeItems: vi.fn(), entryMemberships: vi.fn(),
    restore: vi.fn(), deletePreview: vi.fn(),
  };
  const collectionsOnBatch = vi.fn();
  const collections = render(<CollectionsPage port={portImpl} sessionId="s"
    drivePort={{ getEntry: async ({ entryId }) => file(entryId, `${entryId}.txt`) }}
    onPublishFeedback={vi.fn()} onBatchRename={collectionsOnBatch} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "片单" }));
  fireEvent.click(await screen.findByRole("button", { name: "列表视图" }));
  const collectionOptions = await within(await screen.findByRole("listbox", { name: "文件与文件夹列表" })).findAllByRole("option");
  fireEvent.click(collectionOptions[0]!);
  fireEvent.click(collectionOptions[1]!, { ctrlKey: true });
  fireEvent.click(screen.getByRole("button", { name: "批量重命名…" }));
  const collectionsRequest = collectionsOnBatch.mock.calls[0]![0] as BatchRenameOpenRequest;
  act(() => collectionsRequest.onRenamed("c-a", "片单甲-新.txt", file("c-a", "片单甲-新.txt")));
  expect(await screen.findByRole("option", { name: /片单甲-新/ })).toBeVisible();
  collections.unmount();
});
