import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import {
  FolderPickerContext,
  FolderPickerDialog,
  type FolderPickerDialogProps,
} from "../../src/components/FolderPickerDialog";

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

function Providers({ children, searchFolders }: {
  children: ReactNode;
  searchFolders?: (input: { keyword: string; expectedSessionId: string }) => Promise<{ id: string; name: string; path?: string }[]>;
}) {
  return (
    <FolderPickerContext.Provider value={{ labels: contextLabels, searchFolders }}>
      {children}
    </FolderPickerContext.Provider>
  );
}

const BLOCKED = "不能移动或复制到当前或当前子目录下";

it("fb23_move_and_copy_block_the_source_parent_and_source_subtree_identically", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async ({ parentId }) => {
    if (parentId === null) return { items: [{ id: "parent", name: "Parent" }, { id: "elsewhere", name: "Elsewhere" }], nextCursor: null };
    if (parentId === "parent") return { items: [{ id: "child", name: "Child" }], nextCursor: null };
    return { items: [], nextCursor: null };
  });
  for (const mode of ["move", "copy"] as const) {
    const onConfirm = vi.fn();
    const view = render(
      <Providers>
        <FolderPickerDialog open mode={mode} sessionId="s" labels={labels} listFolders={listFolders}
          sourceIds={["a"]} sourceParentId="parent" onConfirm={onConfirm} onClose={vi.fn()} />
      </Providers>,
    );
    // Root is not the source parent, so it is a valid target.
    const confirm = screen.getByRole("button", { name: "Confirm" });
    await screen.findByRole("option", { name: "Parent" });
    expect(confirm).toBeEnabled();
    expect(screen.queryByText(BLOCKED)).toBeNull();
    // Drilling into the sources' current parent targets it and blocks both modes.
    fireEvent.doubleClick(screen.getByRole("option", { name: "Parent" }));
    const child = await screen.findByRole("option", { name: "Child" });
    expect(screen.getByText(BLOCKED)).toBeVisible();
    expect(confirm).toBeDisabled();
    // Drilling further into a child folder makes it targetable again.
    fireEvent.doubleClick(child);
    expect(screen.queryByText(BLOCKED)).toBeNull();
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);
    expect(onConfirm).toHaveBeenLastCalledWith({ id: "child", name: "Child" });
    view.unmount();
  }
});

it("pr8_root_stays_disabled_when_allow_root_is_false", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async ({ parentId }) => ({
    items: parentId === null ? [{ id: "child", name: "Child" }] : [],
    nextCursor: null,
  }));
  const onConfirm = vi.fn();
  render(
    <Providers>
      <FolderPickerDialog open mode="copy" sessionId="s" labels={labels} allowRoot={false}
        listFolders={listFolders} sourceIds={[]} onConfirm={onConfirm} onClose={vi.fn()} />
    </Providers>,
  );
  const confirm = screen.getByRole("button", { name: "Confirm" });
  await screen.findByRole("option", { name: "Child" });
  expect(confirm).toBeDisabled();
  fireEvent.doubleClick(screen.getByRole("option", { name: "Child" }));
  await vi.waitFor(() => expect(confirm).toBeEnabled());
  fireEvent.click(confirm);
  expect(onConfirm).toHaveBeenCalledWith({ id: "child", name: "Child" });
});

it("picker_search_queries_local_index_only", async () => {
  const searchFolders = vi.fn(async ({ keyword }: { keyword: string; expectedSessionId: string }) => [
    { id: "deep", name: "Deep Folder", path: `全部文件 / A / ${keyword}` },
  ]);
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async () => ({
    items: [{ id: "root-folder", name: "Root Folder" }],
    nextCursor: null,
  }));
  const onConfirm = vi.fn();
  render(
    <Providers searchFolders={searchFolders}>
      <FolderPickerDialog open mode="copy" sessionId="s" labels={labels}
        listFolders={listFolders} sourceIds={[]} onConfirm={onConfirm} onClose={vi.fn()} />
    </Providers>,
  );
  await screen.findByRole("option", { name: "Root Folder" });
  const listCalls = listFolders.mock.calls.length;
  const input = screen.getByRole("textbox", { name: "搜索文件夹" });
  fireEvent.change(input, { target: { value: "Deep" } });
  const hit = await screen.findByRole("option", { name: "Deep Folder" });
  expect(searchFolders).toHaveBeenCalledWith({ keyword: "Deep", expectedSessionId: "s" });
  // Zero directory-list calls during search: the local search index answered.
  expect(listFolders).toHaveBeenCalledTimes(listCalls);
  expect(hit.closest(".mp-picker-row")).toHaveAttribute("title", "全部文件 / A / Deep");
  fireEvent.click(hit);
  fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
  expect(onConfirm).toHaveBeenCalledWith({ id: "deep", name: "Deep Folder" });
});
