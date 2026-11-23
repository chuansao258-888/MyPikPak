import { fireEvent, render, screen, within } from "@testing-library/react";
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
    fireEvent.click(await dialog.findByRole("button", { name: "改用建议名称" }));
    expect(input).toHaveValue("旅行(1)");
    expect(create).toHaveBeenCalledTimes(1);
  } finally {
    toolbar.remove();
  }
});

it("content revision reloads the current directory and clears selection", async () => {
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
  view.rerender(<FilesPage {...props} contentRevision={1} />);
  expect(await screen.findByRole("option", { name: /说明/ })).toHaveAttribute("aria-selected", "false");
  expect(listDirectory.mock.lastCall?.[0]).toMatchObject({ parentId: "travel", cursor: undefined });
});
