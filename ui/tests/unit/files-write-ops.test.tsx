import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";

const folder: DriveEntry = {
  id: "travel", name: "旅行", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
};

it("validates names, then fills a suggested name without submitting", async () => {
  const toolbar = document.createElement("div");
  document.body.append(toolbar);
  const create = vi.fn<NonNullable<DrivePort["createFolder"]>>().mockResolvedValue({
    status: "name_conflict", suggestedName: "旅行(1)",
  });
  try {
    render(<FilesPage sessionId="s" drivePort={{ listDirectory: async () => ({ items: [folder], nextCursor: null }), createFolder: create }}
      rootResetSignal={0} onSessionChanged={vi.fn()} toolbarActionsHost={toolbar} />);
    await screen.findByRole("option");
    fireEvent.click(within(toolbar).getByRole("button", { name: "新建文件夹" }));
    const dialog = within(screen.getByRole("dialog", { name: "新建文件夹" }));
    const input = dialog.getByRole("textbox");
    const submit = dialog.getByRole("button", { name: "创建" });
    fireEvent.change(input, { target: { value: "bad/name" } });
    expect(submit).toBeDisabled();
    expect(create).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: "旅行" } });
    fireEvent.click(submit);
    // LC-128: the dialog closed with the press and comes back with the answer.
    expect(await screen.findByText("此文件夹中已有同名文件夹。")).toBeVisible();
    const again = within(screen.getByRole("dialog", { name: "新建文件夹" }));
    expect(again.getByRole("button", { name: "创建" })).toBeDisabled();
    fireEvent.click(await again.findByRole("button", { name: "改用建议名称：旅行(1)" }));
    expect(again.getByRole("textbox")).toHaveValue("旅行(1)");
    expect(create).toHaveBeenCalledTimes(1);
    expect(screen.getAllByRole("option")).toHaveLength(1);
  } finally {
    toolbar.remove();
  }
});

it("BRW-B24 create folder stays in current directory", async () => {
  const created: DriveEntry = { ...folder, id: "new-dir", name: "新目录" };
  let resolveCreate!: (outcome: { status: "created"; entry: DriveEntry }) => void;
  const create = vi.fn<NonNullable<DrivePort["createFolder"]>>()
    .mockReturnValue(new Promise((resolve) => { resolveCreate = resolve; }));
  const listDirectory = vi.fn<DrivePort["listDirectory"]>(async ({ parentId }) =>
    ({ items: parentId === "new-dir" ? [] : [folder], nextCursor: null }));
  const toolbar = document.createElement("div");
  document.body.append(toolbar);
  try {
    render(<FilesPage sessionId="s" drivePort={{ listDirectory, createFolder: create }}
      rootResetSignal={0} onSessionChanged={vi.fn()} toolbarActionsHost={toolbar} />);
    await screen.findByRole("option", { name: /旅行/ });
    fireEvent.click(within(toolbar).getByRole("button", { name: "新建文件夹" }));
    const dialog = within(screen.getByRole("dialog", { name: "新建文件夹" }));
    fireEvent.change(dialog.getByRole("textbox"), { target: { value: "新目录" } });
    fireEvent.click(dialog.getByRole("button", { name: "创建" }));

    const pendingRow = await screen.findByRole("option", { name: /新目录/ });
    expect(pendingRow.dataset.entryId).toMatch(/^pending:/);
    expect(screen.getByRole("heading", { name: "全部文件" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "目录路径" })).not.toBeInTheDocument();

    await act(async () => { resolveCreate({ status: "created", entry: created }); });
    const settledRow = await screen.findByRole("option", { name: /新目录/ });
    expect(settledRow).toHaveAttribute("data-entry-id", "new-dir");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "全部文件" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "目录路径" })).not.toBeInTheDocument();
    expect(listDirectory).not.toHaveBeenCalledWith(expect.objectContaining({ parentId: "new-dir" }));

    fireEvent.doubleClick(settledRow);
    expect(await screen.findByRole("heading", { name: "新目录" })).toBeInTheDocument();
    const crumbs = screen.getByRole("navigation", { name: "目录路径" });
    expect(within(crumbs).getByRole("button", { name: "全部文件" })).toBeInTheDocument();
    expect(within(crumbs).getByText("新目录")).toHaveAttribute("aria-current", "location");
    expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ parentId: "new-dir" }));
  } finally {
    toolbar.remove();
  }
});

it("LC-15 content revision reloads the current directory and keeps selection", async () => {
  const documentEntry: DriveEntry = { ...folder, id: "doc", name: "说明", kind: "file", category: "doc" };
  const listDirectory = vi.fn<DrivePort["listDirectory"]>(async ({ parentId }) =>
    ({ items: parentId === null ? [folder] : [documentEntry], nextCursor: null }));
  const props = { sessionId: "s", drivePort: { listDirectory }, rootResetSignal: 0, onSessionChanged: vi.fn() };
  const view = render(<FilesPage {...props} contentRevision={0} />);
  const root = await screen.findByRole("option");
  fireEvent.doubleClick(root);
  const child = await screen.findByRole("option", { name: /说明/ });
  fireEvent.click(child);
  expect(child).toHaveAttribute("aria-selected", "true");
  await act(async () => view.rerender(<FilesPage {...props} contentRevision={1} />));
  expect(listDirectory.mock.lastCall?.[0]).toMatchObject({ localOnly: false });
  expect(screen.getByRole("option", { name: /说明/ })).toHaveAttribute("aria-selected", "true");
  expect(listDirectory.mock.lastCall?.[0]).toMatchObject({ parentId: "travel", cursor: undefined });
});
