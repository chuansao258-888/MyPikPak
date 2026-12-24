import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type BatchItemResult, type DriveEntry, type DrivePort } from "../../src/features/files";
import { createInitialFilesState } from "../../src/features/files/state/reducer";
import { isListingEmpty } from "../../src/features/files/state/selectors";
import type { FilesState } from "../../src/features/files/state/types";

const EMPTY = "此文件夹为空";
const LOADING = "正在加载…";

const entry = (id: string, name: string, kind: DriveEntry["kind"] = "file"): DriveEntry => ({
  id, name, kind, category: kind === "folder" ? "folder" : "doc", sizeBytes: null, modifiedAt: null, starred: false,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

describe("LC-1 isListingEmpty", () => {
  const settled = (patch: Partial<FilesState>): FilesState => ({
    ...createInitialFilesState("s"), inFlight: null, loadStatus: "ready", paginationStatus: "exhausted", ...patch,
  });

  it.each([
    ["ready without rows", settled({}), true],
    ["empty without rows", settled({ loadStatus: "empty" }), true],
    ["empty with a pending row", settled({ loadStatus: "empty", items: [entry("pending:1", "新建", "folder")] }), false],
    ["ready with rows", settled({ items: [entry("a", "甲")] }), false],
    ["ready without rows but with a further page", settled({ nextCursor: "2", paginationStatus: "has_more" }), false],
    ["loading", settled({ loadStatus: "loading" }), false],
    ["error", settled({ loadStatus: "error" }), false],
    // Both drop the cursor without proving the end of the folder: the list keeps its reload notice.
    ["dead cursor", settled({ paginationStatus: "reload_required" }), false],
    ["repeated cursor", settled({ paginationStatus: "stopped_duplicate_cursor" }), false],
  ])("%s", (_label, state, expected) => {
    expect(isListingEmpty(state)).toBe(expected);
  });
});

describe("LC-1 the empty state follows the rows", () => {
  const host = document.createElement("div");

  function renderFolder(items: DriveEntry[], extra: Partial<DrivePort> & {
    moveToTrash?: (input: { entryIds: string[] }) => Promise<BatchItemResult[]>;
  } = {}) {
    const { moveToTrash, ...port } = extra;
    const drivePort: DrivePort = { listDirectory: async () => ({ items, nextCursor: null }), ...port };
    let undo!: (ids: string[]) => void;
    function Host() {
      const [restore, setRestore] = useState<{ key: number; restoredIds: string[] } | null>(null);
      undo = (restoredIds) => setRestore({ key: 1, restoredIds });
      return <FilesPage sessionId="s" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()}
        toolbarActionsHost={host} moveToTrash={moveToTrash} trashRestore={restore} />;
    }
    document.body.append(host);
    render(<Host />);
    return { undo: (ids: string[]) => act(() => undo(ids)) };
  }

  async function submitNewFolder(name: string) {
    fireEvent.click(await screen.findByRole("button", { name: "新建文件夹" }));
    const dialog = screen.getByRole("dialog", { name: "新建文件夹" });
    fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: name } });
    await act(async () => { fireEvent.click(within(dialog).getByRole("button", { name: "创建" })); });
  }

  it("shows a new folder in an empty folder before the backend answers, then the created row", async () => {
    const answer = deferred<Awaited<ReturnType<NonNullable<DrivePort["createFolder"]>>>>();
    renderFolder([], { createFolder: () => answer.promise });
    expect(await screen.findByText(EMPTY)).toBeInTheDocument();
    await submitNewFolder("新目录");

    expect(screen.getByRole("option", { name: /新目录/ })).toHaveAttribute("data-entry-id", expect.stringMatching(/^pending:/));
    expect(screen.queryByText(EMPTY)).toBeNull();

    await act(async () => { answer.resolve({ status: "created", entry: entry("made", "新目录", "folder") }); });
    expect(screen.getByRole("option", { name: /新目录/ })).toHaveAttribute("data-entry-id", "made");
    expect(screen.queryByText(EMPTY)).toBeNull();
  });

  it("returns to the empty state when the create fails", async () => {
    const answer = deferred<never>();
    renderFolder([], { createFolder: () => answer.promise });
    await screen.findByText(EMPTY);
    await submitNewFolder("新目录");
    expect(screen.getByRole("option", { name: /新目录/ })).toBeInTheDocument();

    await act(async () => { answer.reject({ code: "network", messageKey: "drive.network_error", retry: "manual" }); });
    expect(screen.queryByRole("option")).toBeNull();
    expect(screen.getByText(EMPTY)).toBeInTheDocument();
  });

  it("shows the empty state in the frame that removes the last row, and undo brings the rows back", async () => {
    const answer = deferred<BatchItemResult[]>();
    const view = renderFolder([entry("a", "甲"), entry("b", "乙")], { moveToTrash: () => answer.promise });
    const rows = await screen.findAllByRole("option");
    fireEvent.click(rows[0]!);
    fireEvent.click(rows[1]!, { ctrlKey: true });
    fireEvent.keyDown(rows[1]!, { key: "Delete" });
    expect(screen.queryByRole("option")).toBeNull();
    expect(screen.getByText(EMPTY)).toBeInTheDocument();

    await act(async () => {
      answer.resolve(["a", "b"].map((id) => ({ entryId: id, name: id, outcome: "succeeded" as const })));
    });
    expect(screen.getByText(EMPTY)).toBeInTheDocument();
    view.undo(["a", "b"]);
    expect(screen.getAllByRole("option").map((row) => row.getAttribute("data-entry-id"))).toEqual(["a", "b"]);
    expect(screen.queryByText(EMPTY)).toBeNull();
  });

  // LC-R1: the local index can be behind, so zero rows prove nothing while a further page is pending.
  it.each(["2", "lr1:7"])("shows the loading state, not a blank or an empty claim, while page %s is pending", async (cursor) => {
    const further = deferred<{ items: DriveEntry[]; nextCursor: null }>();
    renderFolder([], { listDirectory: (input) => input.cursor ? further.promise : Promise.resolve({ items: [], nextCursor: cursor }) });
    expect(await screen.findByRole("status", { name: LOADING })).toBeInTheDocument();
    expect(screen.queryByText(EMPTY)).toBeNull();

    await act(async () => { further.resolve({ items: [], nextCursor: null }); });
    expect(screen.getByText(EMPTY)).toBeInTheDocument();
    expect(screen.queryByRole("status", { name: LOADING })).toBeNull();
  });

  it("shows the loading state in the frame that removes the last loaded row, then the rows of the further page", async () => {
    const further = deferred<{ items: DriveEntry[]; nextCursor: null }>();
    const listDirectory = vi.fn<DrivePort["listDirectory"]>((input) =>
      input.cursor ? further.promise : Promise.resolve({ items: [entry("a", "甲")], nextCursor: "2" }));
    renderFolder([], {
      listDirectory,
      moveToTrash: () => new Promise(() => undefined),
    });
    const row = await screen.findByRole("option");
    fireEvent.click(row);
    fireEvent.keyDown(row, { key: "Delete" });
    expect(screen.queryByRole("option")).toBeNull();
    expect(screen.getByRole("status", { name: LOADING })).toBeInTheDocument();
    expect(screen.queryByText(EMPTY)).toBeNull();

    expect(listDirectory.mock.calls.filter(([input]) => input.cursor === "2")).toHaveLength(1);
    await act(async () => { further.resolve({ items: [entry("b", "乙")], nextCursor: null }); });
    expect(screen.getByRole("option", { name: /乙/ })).toBeInTheDocument();
    expect(screen.queryByRole("status", { name: LOADING })).toBeNull();
  });

  it("keeps the notice of a failed further page", async () => {
    renderFolder([], {
      listDirectory: (input) => input.cursor
        ? Promise.reject({ code: "network", messageKey: "drive.network_error", retry: "manual" })
        : Promise.resolve({ items: [], nextCursor: "2" }),
    });
    expect(await screen.findByRole("button", { name: "重试下一页" })).toBeInTheDocument();
    expect(screen.queryByRole("status", { name: LOADING })).toBeNull();
    expect(screen.queryByText(EMPTY)).toBeNull();
  });

  it("brings the rows back when the delete fails", async () => {
    const answer = deferred<BatchItemResult[]>();
    renderFolder([entry("a", "甲")], { moveToTrash: () => answer.promise });
    const row = await screen.findByRole("option");
    fireEvent.click(row);
    fireEvent.keyDown(row, { key: "Delete" });
    expect(screen.getByText(EMPTY)).toBeInTheDocument();
    await act(async () => { answer.reject({ code: "network", messageKey: "drive.network_error", retry: "manual" }); });
    expect(screen.getByRole("option", { name: /甲/ })).toBeInTheDocument();
    expect(screen.queryByText(EMPTY)).toBeNull();
  });
});
