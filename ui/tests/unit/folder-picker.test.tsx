import { StrictMode } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FolderPickerDialog, type FolderPickerDialogProps } from "../../src/components/FolderPickerDialog";

const labels = {
  title: "Picker", rootLabel: "Root", backLabel: "Back", currentLocationLabel: (name: string) => name,
  loadingLabel: "Loading", emptyLabel: "Empty", retryLabel: "Retry", reloadLabel: "Reload",
  confirmLabel: "Confirm", cancelLabel: "Cancel",
};

it("fx_pick_1_strictmode_first_page_loads", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async () => ({
    items: [{ id: "a", name: "Folder A" }], nextCursor: null,
  }));
  render(
    <StrictMode>
      <FolderPickerDialog open mode="move" sessionId="s" labels={{ ...labels, loadingLabel: "正在读取文件夹…" }}
        listFolders={listFolders} sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} />
    </StrictMode>,
  );
  expect(await screen.findByRole("option", { name: "Folder A" })).toBeVisible();
  expect(screen.queryByText("正在读取文件夹…")).toBeNull();
});

it("disables the source on move while copy accepts its subtree", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async ({ parentId }) => ({
    items: parentId === null ? [{ id: "a", name: "Source" }] : [{ id: "child", name: "Child" }], nextCursor: null,
  }));
  const onConfirm = vi.fn();
  const props = { open: true, sessionId: "s", labels, listFolders, sourceIds: ["a"], onConfirm, onClose: vi.fn() };
  const view = render(<FolderPickerDialog {...props} mode="move" />);
  const source = await screen.findByRole("option", { name: "Source" });
  expect(source).toHaveAttribute("aria-disabled", "true");
  fireEvent.doubleClick(source);
  expect(listFolders).toHaveBeenCalledTimes(1);
  view.rerender(<FolderPickerDialog {...props} mode="copy" />);
  fireEvent.doubleClick(source);
  fireEvent.click(await screen.findByRole("option", { name: "Child" }));
  fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
  expect(onConfirm).toHaveBeenCalledExactlyOnceWith({ id: "child", name: "Child" });
});

it("deduplicates tail focus, then stops on a repeated cursor", async () => {
  let release!: (value: Awaited<ReturnType<FolderPickerDialogProps["listFolders"]>>) => void;
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>()
    .mockResolvedValueOnce({ items: [{ id: "a", name: "A" }], nextCursor: "next" })
    .mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
  render(<FolderPickerDialog open mode="move" sessionId="s" labels={labels} listFolders={listFolders}
    sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} />);
  const first = await screen.findByRole("option", { name: "A" });
  fireEvent.focus(first);
  fireEvent.focus(first);
  expect(listFolders).toHaveBeenCalledTimes(2);
  await act(async () => release({ items: [{ id: "b", name: "B" }], nextCursor: "next" }));
  expect(screen.getByRole("option", { name: "B" })).toBeVisible();
  expect(screen.getByRole("button", { name: "Reload" })).toBeVisible();
  fireEvent.focus(first);
  expect(listFolders).toHaveBeenCalledTimes(2);
});
