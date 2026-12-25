import { StrictMode, type ReactNode } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FolderPickerContext, FolderPickerDialog, type FolderPickerDialogProps } from "../../src/components/FolderPickerDialog";

const labels = {
  title: "Picker", rootLabel: "Root", backLabel: "Back", currentLocationLabel: (name: string) => name,
  loadingLabel: "Loading", emptyLabel: "Empty", emptyHint: "Choose this one", retryLabel: "Retry", reloadLabel: "Reload",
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

type FolderPage = Awaited<ReturnType<FolderPickerDialogProps["listFolders"]>>;

describe("Q4 the picker never confirms a folder whose content was not shown", () => {
  const folder = (id: string) => ({ id, name: id });
  /** Every read waits until the test answers it. */
  function mount(sourceIds: string[] = []) {
    const answers: ((page: FolderPage) => void)[] = [];
    const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(() => new Promise((resolve) => { answers.push(resolve); }));
    const onConfirm = vi.fn();
    render(<Providers><FolderPickerDialog open mode="copy" sessionId="s" labels={labels} listFolders={listFolders}
      sourceIds={sourceIds} onClose={vi.fn()} onConfirm={onConfirm} /></Providers>);
    const answer = (...ids: string[]) => act(async () => answers.shift()!({ items: ids.map(folder), nextCursor: null }));
    return { answer, onConfirm, listFolders };
  }
  const confirm = () => screen.getByRole("button", { name: "Confirm" });
  const enter = async () => {
    await act(async () => { fireEvent.keyDown(document.activeElement!, { key: "Enter" }); });
    fireEvent.keyUp(document.activeElement!, { key: "Enter" });
  };

  it("a second Enter while the opened folder loads does nothing, then the focus is on its first row", async () => {
    const { answer, onConfirm, listFolders } = mount();
    expect(confirm()).toBeDisabled();
    await answer("A", "B");
    expect(confirm()).toBeEnabled();
    screen.getByRole("option", { name: "A" }).focus();
    await enter();
    expect(confirm()).toBeDisabled();
    await enter();
    expect(onConfirm).not.toHaveBeenCalled();
    await answer("A1", "A2");
    expect(confirm()).toBeEnabled();
    expect(screen.getByRole("option", { name: "A1" })).toHaveFocus();
    await enter();
    expect(listFolders).toHaveBeenLastCalledWith(expect.objectContaining({ parentId: "A1" }));
    // Nothing in it: the list box takes the focus.
    await answer();
    expect(screen.getByRole("listbox")).toHaveFocus();
    await enter();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("going back puts the focus on the first row that can be opened", async () => {
    const { answer } = mount(["A1"]);
    await answer("A");
    fireEvent.doubleClick(screen.getByRole("option", { name: "A" }));
    await answer("A1", "A2");
    expect(screen.getByRole("option", { name: "A2" })).toHaveFocus();
    fireEvent.doubleClick(screen.getByRole("option", { name: "A2" }));
    await answer("A21");
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await answer("A1", "A2");
    expect(screen.getByRole("option", { name: "A2" })).toHaveFocus();
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await answer("A");
    expect(screen.getByRole("option", { name: "Root" })).toHaveFocus();
  });

  it("closed while a folder loads, the next opening starts on its confirming button again", async () => {
    let answer!: (page: FolderPage) => void;
    const listFolders = () => new Promise<FolderPage>((resolve) => { answer = resolve; });
    const picker = (open: boolean) => <Providers><FolderPickerDialog open={open} mode="copy" sessionId="s" labels={labels} listFolders={listFolders}
      sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} /></Providers>;
    const { rerender } = render(picker(true));
    const rows = () => act(async () => answer({ items: [folder("A")], nextCursor: null }));
    await rows();
    fireEvent.doubleClick(screen.getByRole("option", { name: "A" }));
    await act(async () => rerender(picker(false)));
    await act(async () => rerender(picker(true)));
    await rows();
    expect(confirm()).toHaveFocus();
  });

  it("the list does not take the focus back from a control the user has moved to", async () => {
    const { answer } = mount();
    await answer("A");
    fireEvent.doubleClick(screen.getByRole("option", { name: "A" }));
    const cancel = screen.getByRole("button", { name: "Cancel" });
    act(() => cancel.focus());
    await answer("A1");
    expect(cancel).toHaveFocus();
  });
});

it("A12 shows an empty state when the root cannot be chosen", async () => {
  render(<Providers>
    <FolderPickerDialog open mode="move" sessionId="s" labels={labels} allowRoot={false}
      listFolders={async () => ({ items: [], nextCursor: null })} sourceIds={[]} onClose={vi.fn()} onConfirm={vi.fn()} />
  </Providers>);
  expect(await screen.findByText("Empty")).toBeVisible();
  expect(screen.queryByText("Choose this one")).toBeNull();
  expect(screen.getByRole("button", { name: "Confirm" })).toBeDisabled();
});
