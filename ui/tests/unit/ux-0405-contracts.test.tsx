import { render, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SearchContextMenu, type SearchContextMenuProps } from "../../src/features/search/components/SearchContextMenu";

const fileOrder = ["打开", "详细信息", "加星标", "加入合集…", "重命名", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];
const searchOrder = ["打开", "打开所在文件夹", "详细信息", "加星标", "加入合集…", "重命名", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];
const multiOrder = ["加星标", "加入合集…", "批量重命名…", "移动到", "复制到", "下载到 PC", "分享", "移到回收站"];

function mountMenu(overrides: Partial<SearchContextMenuProps> = {}) {
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const hit = { id: "file", name: "项目", kind: "file" as const, category: "video" as const,
    sizeBytes: 1, modifiedAt: null, starred: false, parentId: null, locationLabel: "全部文件", matchedRanges: [] };
  const drivePort = { getEntry: vi.fn(), setStarred: vi.fn(), renameEntry: vi.fn(), listFolders: vi.fn(),
    moveEntries: vi.fn(), copyEntries: vi.fn() };
  const selectedEntries = [hit, { ...hit, id: "file-2", name: "项目 2" }];
  const view = render(<SearchContextMenu target={{ entryId: "file", anchor, x: 20, y: 20, epoch: 1, sessionId: "s1" }}
    hit={hit} drivePort={drivePort as never} selectedIds={["file"]} selectedEntries={selectedEntries as never}
    allSelectedStarred={false} onAddToCollections={vi.fn()} onDownload={vi.fn()} onShare={vi.fn()} moveToTrash={vi.fn()}
    onOpenFolder={vi.fn()} onOpenMedia={vi.fn()} onDetails={vi.fn()} onStar={vi.fn()} onRename={vi.fn()} onPicker={vi.fn()}
    onTrash={vi.fn()} onDismiss={vi.fn()} onClose={vi.fn()} {...overrides} />);
  const menu = document.querySelector<HTMLElement>(".mp-drive-menu")!;
  return { menu, view, anchor };
}

function expectMenu(menu: HTMLElement, labels: string[], separators: number) {
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(labels);
  expect(menu.querySelectorAll(":scope > [role=separator]")).toHaveLength(separators);
}

it("ux_05_context_menu_order preserves the grouped action order for files and folders", () => {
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
});
