import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import type { ReactNode } from "react";
import {
  FolderPickerContext,
  FolderPickerDialog,
  type FolderPickerDialogProps,
  type PickerFolder,
} from "../../src/components/FolderPickerDialog";
import { folderPickerLabels } from "../../src/domain/folderPickerLabels";
import { zhCN } from "../../src/locales/zh-CN";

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

function Providers({ children, searchFolders }: {
  children: ReactNode;
  searchFolders?: (input: { keyword: string; expectedSessionId: string }) => Promise<PickerFolder[]>;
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
    // Q4 (live-check round 015): not before the content of that folder was shown.
    expect(confirm).toBeDisabled();
    await vi.waitFor(() => expect(confirm).toBeEnabled());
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

it("LC-6 blocks a search hit below a source by its ancestor ids, never by names", async () => {
  // Same path text for every hit: only the ids can tell them apart.
  const hits: PickerFolder[] = [
    { id: "source", name: "Hit source", path: "全部文件 / Same", ancestorIds: ["top"] },
    { id: "child", name: "Hit child", path: "全部文件 / Same", ancestorIds: ["top", "source"] },
    { id: "grandchild", name: "Hit grandchild", path: "全部文件 / Same", ancestorIds: ["top", "source", "child"] },
    { id: "namesake", name: "Hit namesake", path: "全部文件 / Same", ancestorIds: ["top", "other"] },
    { id: "unknown", name: "Hit unknown", path: "全部文件 / Same" },
  ];
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async () => ({ items: [], nextCursor: null }));
  for (const mode of ["move", "copy"] as const) {
    const onConfirm = vi.fn();
    const view = render(
      <Providers searchFolders={async () => hits}>
        <FolderPickerDialog open mode={mode} sessionId="s" labels={labels} listFolders={listFolders}
          sourceIds={["source", "second"]} sourceParentId="top" onConfirm={onConfirm} onClose={vi.fn()} />
      </Providers>,
    );
    fireEvent.change(screen.getByRole("textbox", { name: "搜索文件夹" }), { target: { value: "Hit" } });
    await screen.findByRole("option", { name: "Hit source" });
    for (const name of ["Hit source", "Hit child", "Hit grandchild"]) {
      const row = screen.getByRole("option", { name });
      expect(row, name).toHaveAttribute("aria-disabled", "true");
      fireEvent.click(row);
      fireEvent.doubleClick(row);
      expect(row).toHaveAttribute("aria-selected", "false");
    }
    for (const [id, name] of [["namesake", "Hit namesake"], ["unknown", "Hit unknown"]] as const) {
      fireEvent.click(screen.getByRole("option", { name }));
      fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
      expect(onConfirm).toHaveBeenLastCalledWith({ id, name });
    }
    expect(onConfirm).toHaveBeenCalledTimes(2);
    view.unmount();
  }
});

it("LC-53 a grey hit says why, and a search without a chosen hit confirms nothing", async () => {
  const hits: PickerFolder[] = [
    { id: "child", name: "Own child", ancestorIds: ["source"] },
    { id: "free", name: "Free folder", ancestorIds: ["other"] },
  ];
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async () => ({ items: [{ id: "row", name: "Listed" }], nextCursor: null }));
  const onConfirm = vi.fn();
  render(
    <Providers searchFolders={async () => hits}>
      <FolderPickerDialog open mode="move" sessionId="s" labels={labels} listFolders={listFolders}
        sourceIds={["source"]} sourceParentId="top" onConfirm={onConfirm} onClose={vi.fn()} />
    </Providers>,
  );
  const confirm = screen.getByRole("button", { name: "Confirm" });
  fireEvent.click(await screen.findByRole("option", { name: "Listed" }));
  expect(confirm).toBeEnabled();
  const field = screen.getByRole("textbox", { name: "搜索文件夹" });
  fireEvent.change(field, { target: { value: "folder" } });
  // Neither the open folder nor the row chosen before the search is a target now.
  expect(confirm).toBeDisabled();
  const grey = await screen.findByRole("option", { name: "Own child" });
  expect(grey).toHaveTextContent(BLOCKED);
  expect(screen.getByRole("option", { name: "Free folder" })).not.toHaveTextContent(BLOCKED);
  fireEvent.click(grey);
  fireEvent.click(confirm);
  expect(onConfirm).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("option", { name: "Free folder" }));
  expect(confirm).toBeEnabled();
  // The header still names the open folder, and an empty field makes it the target again.
  expect(document.querySelector(".mp-dialog-location")).toHaveTextContent("Root");
  fireEvent.change(field, { target: { value: "" } });
  fireEvent.click(confirm);
  expect(onConfirm).toHaveBeenCalledExactlyOnceWith({ id: null, name: "Root" });
});

it("UI-60 a folder without folders says so, and that it can be the target unless it is blocked", async () => {
  const listFolders = vi.fn<FolderPickerDialogProps["listFolders"]>(async ({ parentId }) =>
    ({ items: parentId === null ? [{ id: "music", name: "配乐" }, { id: "parent", name: "旅行" }] : [], nextCursor: null }));
  render(<FolderPickerDialog open mode="move" sessionId="s" listFolders={listFolders} sourceIds={["a"]} sourceParentId="parent"
    labels={{ ...folderPickerLabels(zhCN.files, { title: "移动到", confirmLabel: "移动到此处" }), blockedTargetLabel: BLOCKED }}
    onConfirm={vi.fn()} onClose={vi.fn()} />);
  fireEvent.doubleClick(await screen.findByRole("option", { name: "配乐" }));
  expect(await screen.findByText("没有子文件夹")).toBeVisible();
  expect(screen.getByText("可以直接选择当前位置。")).toBeVisible();
  expect(screen.queryByText("此文件夹为空")).toBeNull();
  expect(screen.getByRole("button", { name: "移动到此处" })).toBeEnabled();

  fireEvent.click(screen.getByRole("button", { name: "返回上级" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: "旅行" }));
  expect(await screen.findByText("没有子文件夹")).toBeVisible();
  expect(screen.getByText(BLOCKED)).toBeVisible();
  expect(screen.queryByText("可以直接选择当前位置。")).toBeNull();
});
