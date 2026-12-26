import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort, type DrivePortError } from "../../src/features/files";
import { beginOptimisticFilesOperation, createInitialFilesState, rollbackOptimisticFilesOperation } from "../../src/features/files/state/reducer";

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

const oldEntry: DriveEntry = {
  id: "a", name: "旧名", kind: "file", category: "doc", sizeBytes: 1, modifiedAt: null, starred: false,
};
const createdFolder: DriveEntry = {
  id: "new-folder", name: "新目录", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
};
const unknownNameError: DrivePortError = {
  code: "outcome_unknown", messageKey: "drive.mutation_unknown", retry: "reconcile", operationId: "s:1",
};
const toolbars: HTMLElement[] = [];

afterEach(() => {
  cleanup();
  for (const toolbar of toolbars.splice(0)) toolbar.remove();
});

type NameMode = "create" | "rename";

function batchNotice(text: string): HTMLElement {
  const notice = screen.getByText(text).closest<HTMLElement>(".mp-batch-result");
  if (!notice) throw new Error(`missing batch notice for ${text}`);
  return notice;
}

async function mountUnknownName(mode: NameMode, listed: () => DriveEntry[]) {
  const listDirectory = vi.fn<DrivePort["listDirectory"]>(async () => ({ items: listed(), nextCursor: null }));
  const reconcileMutation = vi.fn<NonNullable<DrivePort["reconcileMutation"]>>();
  const createFolder = vi.fn<NonNullable<DrivePort["createFolder"]>>().mockRejectedValue(unknownNameError);
  const renameEntry = vi.fn<NonNullable<DrivePort["renameEntry"]>>().mockRejectedValue(unknownNameError);
  const drivePort: DrivePort = {
    listDirectory,
    reconcileMutation,
    ...(mode === "create" ? { createFolder } : { renameEntry }),
  };
  const toolbar = document.createElement("div");
  toolbars.push(toolbar);
  document.body.append(toolbar);
  render(
    <FilesPage
      sessionId="s"
      drivePort={drivePort}
      rootResetSignal={0}
      onSessionChanged={vi.fn()}
      toolbarActionsHost={toolbar}
    />,
  );
  if (mode === "create") {
    await screen.findByText("此文件夹为空");
    fireEvent.click(within(toolbar).getByRole("button", { name: "新建文件夹" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByRole("textbox", { name: "文件夹名称" }), { target: { value: "新目录" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "创建" }));
  } else {
    const row = await screen.findByRole("option", { name: /旧名/ });
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: "重命名" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.change(within(dialog).getByRole("textbox", { name: "新名称" }), { target: { value: "新名" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "重命名" }));
  }
  await screen.findByText("结果未知 1 项");
  return { listDirectory, reconcileMutation };
}

describe("lc77_c name reconcile settlements", () => {
  it.each(["create", "rename"] as const)(
    "lc77_c_%s_unknown_recheck_succeeded_shows_one_row",
    async (mode) => {
      let listed = mode === "rename" ? [oldEntry] : [];
      const ui = await mountUnknownName(mode, () => listed);
      const settled = mode === "create" ? createdFolder : { ...oldEntry, name: "新名" };
      const before = ui.listDirectory.mock.calls.length;
      ui.reconcileMutation.mockImplementation(async () => {
        listed = [settled];
        return {
          status: "resolved",
          results: [{ entryId: settled.id, name: settled.name, outcome: "succeeded" }],
        };
      });
      fireEvent.click(within(batchNotice("结果未知 1 项")).getByRole("button", { name: "重新核对" }));
      await waitFor(() => expect(ui.listDirectory.mock.calls.length).toBe(before + 1));
      await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
      const row = screen.getByRole("option");
      expect(row).toHaveAttribute("data-entry-id", settled.id);
      expect(row).toHaveTextContent(settled.name);
      expect(screen.queryByText("结果未知 1 项")).not.toBeInTheDocument();
      expect(ui.reconcileMutation).toHaveBeenCalledExactlyOnceWith({
        mutationReceiptId: "s:1", expectedSessionId: "s",
      });
    },
  );

  it.each(["create", "rename"] as const)(
    "lc77_c_%s_unknown_recheck_failed_rolls_back",
    async (mode) => {
      let listed = mode === "rename" ? [oldEntry] : [];
      const ui = await mountUnknownName(mode, () => listed);
      const before = ui.listDirectory.mock.calls.length;
      ui.reconcileMutation.mockResolvedValue({
        status: "resolved",
        results: mode === "create"
          ? [{ entryId: "新目录", name: "新目录", outcome: "failed" }]
          : [{ entryId: oldEntry.id, name: "新名", outcome: "failed" }],
      });
      fireEvent.click(within(batchNotice("结果未知 1 项")).getByRole("button", { name: "重新核对" }));
      await screen.findByText("失败 1 项");
      if (mode === "create") {
        expect(screen.queryAllByRole("option")).toHaveLength(0);
      } else {
        const row = screen.getByRole("option");
        expect(row).toHaveAttribute("data-entry-id", oldEntry.id);
        expect(row).toHaveTextContent("旧名");
      }
      expect(within(batchNotice("失败 1 项")).queryByRole("button", { name: "仅重试失败项" })).not.toBeInTheDocument();
      expect(ui.listDirectory).toHaveBeenCalledTimes(before);
    },
  );

  it.each(["create", "rename"] as const)(
    "lc77_c_%s_unknown_recheck_error_keeps_row_and_card",
    async (mode) => {
      let listed = mode === "rename" ? [oldEntry] : [];
      const ui = await mountUnknownName(mode, () => listed);
      const before = ui.listDirectory.mock.calls.length;
      ui.reconcileMutation.mockRejectedValue({
        code: "network_failed", messageKey: "drive.load_failed", retry: "manual",
      });
      fireEvent.click(within(batchNotice("结果未知 1 项")).getByRole("button", { name: "重新核对" }));
      await waitFor(() => expect(ui.reconcileMutation).toHaveBeenCalledTimes(1));
      await waitFor(() =>
        expect(within(batchNotice("结果未知 1 项")).getByRole("button", { name: "重新核对" })).not.toBeDisabled()
      );
      const row = screen.getByRole("option");
      expect(row).toHaveTextContent(mode === "create" ? "新目录" : "新名");
      expect(batchNotice("结果未知 1 项")).toBeVisible();
      expect(ui.listDirectory).toHaveBeenCalledTimes(before);
    },
  );

  it.each(["create", "rename"] as const)(
    "lc77_c_%s_unknown_close_drops_pending_and_reloads_once",
    async (mode) => {
      let listed = mode === "rename" ? [oldEntry] : [];
      const ui = await mountUnknownName(mode, () => listed);
      const before = ui.listDirectory.mock.calls.length;
      fireEvent.click(within(batchNotice("结果未知 1 项")).getByRole("button", { name: "关闭" }));
      await waitFor(() => expect(ui.listDirectory.mock.calls.length).toBe(before + 1));
      await waitFor(() => expect(screen.queryByText("结果未知 1 项")).not.toBeInTheDocument());
      if (mode === "create") {
        expect(screen.queryAllByRole("option")).toHaveLength(0);
      } else {
        const row = screen.getByRole("option");
        expect(row).toHaveAttribute("data-entry-id", oldEntry.id);
        expect(row).toHaveTextContent("旧名");
      }
    },
  );
});
