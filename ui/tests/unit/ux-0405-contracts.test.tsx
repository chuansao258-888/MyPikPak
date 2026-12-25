import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { Icon, SelectionActionBar, SelectionSummary, type SelectionAction } from "../../src/components";
import { createSelectionActionGroups, FilesPage, type DriveEntry } from "../../src/features/files";
import { SearchContextMenu, type SearchContextMenuProps } from "../../src/features/search/components/SearchContextMenu";

const fileOrder = ["打开", "详细信息", "加星标", "加入片单", "重命名", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];
const searchOrder = ["打开", "打开所在文件夹", "详细信息", "加星标", "加入片单", "重命名", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];
const multiOrder = ["加星标", "加入片单", "批量重命名…", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];

function mountMenu(overrides: Partial<SearchContextMenuProps> = {}) {
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const hit = { id: "file", name: "项目", kind: "file" as const, category: "video" as const,
    sizeBytes: 1, modifiedAt: null, starred: false, parentId: null, locationLabel: "全部文件", matchedRanges: [] };
  const drivePort = { getEntry: vi.fn(), setStarred: vi.fn(), renameEntry: vi.fn(), listFolders: vi.fn(),
    moveEntries: vi.fn(), copyEntries: vi.fn() };
  const selectedEntries = [hit, { ...hit, id: "file-2", name: "项目 2" }];
  const selectedIds = overrides.selectedIds ?? ["file"];
  const selectionActionGroups = createSelectionActionGroups({
    open: true, drivePort: drivePort as never, selectedIds, selectedEntries, items: selectedEntries,
    allSelectedStarred: false, hasMoveToTrash: true, hasCreateTarPack: false,
    onAddToCollections: vi.fn(), onShare: vi.fn(), onRunStar: vi.fn(), onRequestDetails: vi.fn(),
    onDownload: vi.fn(), onOpenTarDialog: vi.fn(), onOpenPicker: vi.fn(), onOpenRename: vi.fn(),
    onBatchRename: overrides.onBatchRename, onOpenTrashConfirm: vi.fn(),
  });
  const view = render(<SearchContextMenu target={{ entryId: "file", anchor, x: 20, y: 20, epoch: 1, sessionId: "s1" }}
    hit={hit} drivePort={drivePort as never} selectedIds={selectedIds} selectedEntries={selectedEntries as never}
    allSelectedStarred={false} onAddToCollections={vi.fn()} onDownload={vi.fn()} onShare={vi.fn()} moveToTrash={vi.fn()}
    onOpenFolder={vi.fn()} onOpenMedia={vi.fn()} onDetails={vi.fn()} onStar={vi.fn()} onRename={vi.fn()} onPicker={vi.fn()}
    onTrash={vi.fn()} onDismiss={vi.fn()} onClose={vi.fn()} {...overrides} selectionActionGroups={selectionActionGroups} />);
  const menu = document.querySelector<HTMLElement>(".mp-drive-menu")!;
  return { menu, view, anchor };
}

function expectMenu(menu: HTMLElement, labels: string[], separators: number) {
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(labels);
  expect(menu.querySelectorAll(":scope > [role=separator]")).toHaveLength(separators);
}

it("ux_04_selection_bar_uses_grouped_icon_actions_and_a_separate_header_summary", () => {
  const actions: SelectionAction[][] = [
    [{ id: "collection", icon: <Icon name="collection" />, label: "加入片单", onSelect: vi.fn() }],
    [{ id: "download", icon: <Icon name="download" />, label: "下载到 PC", onSelect: vi.fn() }],
  ];
  const { container } = render(<>
    <div className="mp-content-header"><SelectionSummary count={3} text="已选 3 项" clearLabel="取消选择" onClear={vi.fn()} /></div>
    <SelectionActionBar menuLabel="所选项操作" open groups={actions} />
  </>);
  const bar = container.querySelector<HTMLElement>(".mp-selection-bar")!;
  const summary = container.querySelector<HTMLElement>(".mp-selection-header")!;
  expect(within(summary).getByLabelText("已选 3 项")).toBeVisible();
  expect(within(summary).getByRole("button", { name: "取消选择" })).toBeVisible();
  expect(bar.querySelector("[aria-label^='已选']")).toBeNull();
  expect(within(bar).getByRole("button", { name: "加入片单" })).toHaveAttribute("title", "加入片单");
  expect(within(bar).getByRole("button", { name: "下载到 PC" })).toHaveAttribute("title", "下载到 PC");
  expect(bar.querySelectorAll("button:not(.mp-icon-button)")).toHaveLength(0);
  expect(bar.querySelectorAll(".mp-sel-sep")).toHaveLength(1);
});

it("ux_05_context_menu_order preserves the grouped action order for files and folders", async () => {
  for (const kind of ["file", "folder"] as const) {
    const hit = { id: kind, name: "项目", kind, category: kind === "folder" ? "folder" as const : "video" as const,
      sizeBytes: 1, modifiedAt: null, starred: false, parentId: null, locationLabel: "全部文件", matchedRanges: [] };
    const { menu, view, anchor } = mountMenu({ hit, selectedIds: [kind] });
    expectMenu(menu, fileOrder, 3);
    view.unmount();
    anchor.remove();
  }

  const { menu, view, anchor } = mountMenu({ onOpenLocation: vi.fn() });
  expectMenu(menu, searchOrder, 3);
  view.unmount();
  anchor.remove();

  const { menu: multiMenu, view: multiView, anchor: multiAnchor } = mountMenu({
    selectedIds: ["file", "file-2"], onBatchRename: vi.fn(),
  });
  expectMenu(multiMenu, multiOrder, 2);
  multiView.unmount();
  multiAnchor.remove();

  const folder: DriveEntry = { id: "travel", name: "旅行照片", kind: "folder", category: "folder", sizeBytes: null,
    modifiedAt: null, starred: false };
  const secondFolder: DriveEntry = { ...folder, id: "travel-2", name: "另一组照片" };
  const onFindDuplicates = vi.fn();
  render(<FilesPage sessionId="s1" rootResetSignal={0} onSessionChanged={vi.fn()}
    drivePort={{ listDirectory: vi.fn(async () => ({ items: [folder, secondFolder], nextCursor: null })), getEntry: vi.fn(),
      setStarred: vi.fn(), renameEntry: vi.fn(), listFolders: vi.fn(), moveEntries: vi.fn(), copyEntries: vi.fn() } as never}
    onAddToCollections={vi.fn()} onDownload={vi.fn()} onShare={vi.fn()} onFindDuplicates={onFindDuplicates}
    moveToTrash={vi.fn(async () => [])} />);
  fireEvent.contextMenu(await screen.findByRole("option", { name: /旅行照片/ }), { clientX: 20, clientY: 20 });
  const folderMenu = await screen.findByRole("menu", { name: "条目操作" });
  expectMenu(folderMenu, ["打开", "详细信息", "加星标", "加入片单", "重命名", "移动到", "复制到",
    "下载到 PC", "分享", "查找重复", "在此文件夹中查重", "移到回收站"], 3);
  const capsule = document.querySelector<HTMLElement>(".mp-selection-bar[data-open='true']")!;
  const capsuleNames = Array.from(capsule.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  expect(folderMenu.textContent).toEqual(expect.stringContaining("查找重复"));
  for (const name of capsuleNames) expect(folderMenu.textContent).toContain(name);
  fireEvent.keyDown(folderMenu, { key: "Escape" });
  fireEvent.click(await screen.findByRole("option", { name: /另一组照片/ }), { ctrlKey: true });
  fireEvent.contextMenu(screen.getByRole("option", { name: /旅行照片/ }), { clientX: 20, clientY: 20 });
  const folderMultiMenu = await screen.findByRole("menu", { name: "条目操作" });
  const multiCapsule = document.querySelector<HTMLElement>(".mp-selection-bar[data-open='true']")!;
  const multiNames = Array.from(multiCapsule.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  for (const name of multiNames) expect(folderMultiMenu.textContent).toContain(name);
});
