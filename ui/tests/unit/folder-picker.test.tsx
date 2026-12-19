import { StrictMode, type ReactNode } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FolderPickerContext, FolderPickerDialog, type FolderPickerDialogProps } from "../../src/components/FolderPickerDialog";

const labels = {
  title: "Picker", rootLabel: "Root", backLabel: "Back", currentLocationLabel: (name: string) => name,
  loadingLabel: "Loading", emptyLabel: "Empty", retryLabel: "Retry", reloadLabel: "Reload",
  confirmLabel: "Confirm", cancelLabel: "Cancel",
};

const contextLabels = {
  blockedTargetLabel: "不能移动或复制到当前或当前子目录下",
  searchPlaceholder: "搜索文件夹",
  searchLabel: "搜索文件夹",
  searchEmptyLabel: "未找到匹配的文件夹",
};

function Providers({ children }: { children: ReactNode }) {
  return (
    <FolderPickerContext.Provider value={{ labels: contextLabels }}>
      {children}
    </FolderPickerContext.Provider>
  );
}

it("fx_pick_1_strictmode_first_page_loads", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async () => ({
    items: [{ id: "a", name: "Folder A" }], nextCursor: null,
  }));
  render(
    <StrictMode>
      <Providers>
        <FolderPickerDialog open mode="move" sessionId="s" labels={{ ...labels, loadingLabel: "正在读取文件夹…" }}
          listFolders={listFolders} sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} />
      </Providers>
    </StrictMode>,
  );
  expect(await screen.findByRole("option", { name: "Folder A" })).toBeVisible();
  expect(screen.queryByText("正在读取文件夹…")).toBeNull();
});

// FB-23 ruling 2026-12-19: copy follows the move block rule — the sources' current
// parent folder and selected folders' subtrees are blocked with the official message.
it("fb23_move_and_copy_share_the_same_target_block_rule", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async ({ parentId }) => ({
    items: parentId === null
      ? [{ id: "a", name: "Source" }, { id: "other", name: "Other" }]
      : [{ id: "child", name: "Child" }],
    nextCursor: null,
  }));
  const onConfirm = vi.fn();
  for (const mode of ["move", "copy"] as const) {
    const view = render(
      <Providers>
        <FolderPickerDialog open mode={mode} sessionId="s" labels={labels} listFolders={listFolders}
          sourceIds={["a"]} sourceParentId={null} onConfirm={onConfirm} onClose={vi.fn()} />
      </Providers>,
    );
    const source = await screen.findByRole("option", { name: "Source" });
    expect(source).toHaveAttribute("aria-disabled", "true");
    const before = listFolders.mock.calls.length;
    fireEvent.doubleClick(source);
    expect(listFolders).toHaveBeenCalledTimes(before);
    // Root IS the sources' current parent: confirm disabled with the official message.
    expect(screen.getByText("不能移动或复制到当前或当前子目录下")).toBeVisible();
    const confirm = screen.getByRole("button", { name: "Confirm" });
    expect(confirm).toBeDisabled();
    fireEvent.click(await screen.findByRole("option", { name: "Other" }));
    expect(screen.queryByText("不能移动或复制到当前或当前子目录下")).toBeNull();
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);
    expect(onConfirm).toHaveBeenLastCalledWith({ id: "other", name: "Other" });
    view.unmount();
  }
});

it("deduplicates tail focus, then stops on a repeated cursor", async () => {
  let release!: (value: Awaited<ReturnType<FolderPickerDialogProps["listFolders"]>>) => void;
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>()
    .mockResolvedValueOnce({ items: [{ id: "a", name: "A" }], nextCursor: "next" })
    .mockImplementationOnce(() => new Promise((resolve) => { release = resolve; }));
  render(<Providers><FolderPickerDialog open mode="move" sessionId="s" labels={labels} listFolders={listFolders}
    sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} /></Providers>);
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
