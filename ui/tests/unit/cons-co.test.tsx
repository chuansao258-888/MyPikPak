import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { CollectionTrashDialog } from "../../src/features/collections/components/CollectionTrashDialog";
import { ArchivePreviewPage } from "../../src/features/archive";
import type { ArchiveEntry, ArchivePort } from "../../src/features/archive";
import { zhCN } from "../../src/locales/zh-CN";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { drivePort, doc, folder } from "./stage-i-behavior-helpers";

afterEach(() => { cleanup(); localStorage.clear(); });

const file = (id: string, name: string) => ({ id, name, kind: "file" as const, category: "doc" as const, sizeBytes: 10, modifiedAt: null, starred: false });

// The header caption splits the count into child spans; match via its aria-label (sel-manage pattern).
const collectionCaption = (n: number) => document.querySelector(`.mp-selection-header [aria-label="已选 ${n} 项"]`);

const sub = (name: string): ArchiveEntry => ({ path: name, isDirectory: false, sizeBytes: 10, modifiedAt: null });

function archiveFixture(entries: ArchiveEntry[]) {
  return {
    listEntries: vi.fn(async () => ({ archiveName: "归档包.zip", encrypted: false, passwordRequired: false, usesDefaultDestination: true, entries, nextCursor: null })),
    issueOperationId: vi.fn(async () => "op-1"),
    startExtract: vi.fn(async () => ({ operationId: "op-1", extractId: "job-1", state: "extracting" })),
    getStatus: vi.fn(async () => ({ state: "completed", completedCount: 0, totalCount: 0, extractId: "job-1" })),
  } as unknown as ArchivePort;
}

function renderArchive(entries: ArchiveEntry[]) {
  return render(<ArchivePreviewPage sessionId="s" archiveFileId="a-1" archiveName="归档包.zip" port={archiveFixture(entries)} canExtract
    listFolders={vi.fn(async () => ({ items: [], nextCursor: null }))} onBack={() => {}} onOpenFolder={() => {}} onSessionChanged={() => {}} />);
}

async function renderCollectionWith(items: import("../../src/domain/drive").DriveEntry[], sessionId: string, extra: Partial<React.ComponentProps<typeof CollectionsPage>> = {}) {
  const byId = Object.fromEntries(items.map((entry) => [entry.id, entry]));
  const fake = createSyntheticCollections(() => "account", (_account, id) => byId[id] ?? null);
  const col = await fake.port.create({ expectedSessionId: "s", name: "片库" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: items.map((entry) => entry.id), addCollectionIds: [col.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={fake.port} sessionId={sessionId} drivePort={drivePort(undefined, items)} onPublishFeedback={() => {}} {...extra} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "合集树" })).getByRole("button", { name: "片库" }));
  fireEvent.click(await screen.findByRole("button", { name: "列表视图" }));
  await screen.findByRole("option", { name: new RegExp(items[0]!.name) });
  return { fake, col };
}

it("CON-A-2 trash dialog uses 移到回收站 in title, body and confirm", () => {
  render(<CollectionTrashDialog open count={2} onClose={() => {}} onConfirm={() => {}} />);
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByRole("heading")).toHaveTextContent("将云盘原文件移到回收站并从所有合集移除？");
  expect(within(dialog).getByText("将 2 个项目移到回收站，并从所有合集中移除。")).toBeInTheDocument();
  const buttons = within(dialog).getAllByRole("button");
  expect(buttons[0]!).toHaveTextContent("取消");
  expect(buttons[1]!).toHaveTextContent("移到回收站");
  expect(within(dialog).queryByText(/移入回收站|移至回收站|删除云盘原文件/)).toBeNull();
});

it("CON-A-2 duplicates page and collection action share the 移到回收站 verb", async () => {
  // Same action, one word (CONS-R8): menu/bottom-bar entry and duplicates labels.
  expect(zhCN.collections.moveToTrashAction).toBe("移到回收站");
  expect(zhCN.duplicates.moveToTrash).toBe("移到回收站");
  expect(zhCN.duplicates.cleanupTitle(1)).toBe("将 1 个重复文件移到回收站？");
  expect(zhCN.duplicates.trashBadge).toBe("移到回收站");
  expect(zhCN.duplicates.trashingProgress(1, 2)).toContain("移到回收站");
  expect(zhCN.duplicates.cleanupNotice(1, 0, 0)).toContain("已移到回收站");
  const trash = vi.fn().mockResolvedValue([]);
  await renderCollectionWith([doc, folder], "s-co-a2", { trashPort: { moveToTrash: trash } });
  fireEvent.click(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  const action = await screen.findByRole("button", { name: "移到回收站" });
  expect(action).toBeInTheDocument();
  expect(screen.queryByText("删除云盘原文件")).toBeNull();
});

it("CONS-R9 collections header has the shared sm IconButton 刷新 like FilesPage", async () => {
  const { fake } = await renderCollectionWith([doc, folder], "s-cons-r9");
  const listTree = vi.spyOn(fake.port, "listTree");
  const refresh = await screen.findByRole("button", { name: zhCN.files.refreshLabel });
  expect(refresh.className).toContain("mp-icon-button");
  expect(refresh.className).toContain("mp-icon-button--sm");
  fireEvent.click(refresh);
  await waitFor(() => expect(listTree).toHaveBeenCalled());
});

it("CONS-R5 collections Ctrl+A equals the 全选 set and Delete removes exactly once", async () => {
  const { fake } = await renderCollectionWith([doc, folder], "s-cons-r5");
  const removeItems = vi.spyOn(fake.port, "removeItems");
  const row = await screen.findByRole("option", { name: new RegExp(doc.name) });
  // CONS-R1/R5: Ctrl+A replaces with the loaded filtered scope — the 全选 button set.
  fireEvent.keyDown(row, { key: "a", ctrlKey: true });
  await waitFor(() => expect(collectionCaption(2)).toBeTruthy());
  expect(screen.getByRole("button", { name: /全选/ })).toHaveTextContent("取消全选");
  // CONS-R5/R6: Delete hits the same remove() as the bottom bar, exactly once.
  fireEvent.keyDown(row, { key: "Delete" });
  await waitFor(() => expect(removeItems).toHaveBeenCalledTimes(1));
  expect(new Set(removeItems.mock.calls[0]![0].entryIds)).toEqual(new Set([doc.id, folder.id]));
});

it("SEL-A03 FolderBrowse Shift on badge equals Shift on body (range forwards)", async () => {
  const rows = [file("f1", "第一"), file("f2", "第二"), file("f3", "第三")];
  const { fake } = await renderCollectionWith([doc, folder], "s-sel-a03");
  const listing = {
    entries: rows,
    pageRef: { current: null }, tailRef: { current: null },
    onNavigate: vi.fn(), loadStatus: "ready", paginationStatus: "exhausted",
  };
  // folderListing is a prop; re-render with it mounted on the same page state.
  cleanup();
  render(<CollectionsPage port={fake.port} sessionId="s-sel-a03" drivePort={drivePort(undefined, rows)} folderListing={listing} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "合集树" })).getByRole("button", { name: "片库" }));
  fireEvent.click(await screen.findByRole("button", { name: "列表视图" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: new RegExp(folder.name) }));
  // The route change is async; wait for the folder rows (same listbox label as before).
  await screen.findByRole("option", { name: new RegExp(rows[2]!.name) });
  // The rows paint before the route effect clears the old selection; flush it before clicking.
  await act(async () => {});
  const listBox = screen.getByRole("listbox", { name: "文件与文件夹列表" });
  // Badge Shift: first badge, then Shift the third → range over display order (3 items).
  const badges = () => within(listBox).getAllByRole("checkbox");
  fireEvent.click(badges()[0]!);
  fireEvent.click(badges()[2]!, { shiftKey: true });
  await waitFor(() => expect(collectionCaption(3)).toBeTruthy());
  // Body Shift, same anchors: identical result (CONS-R2 icon == body).
  fireEvent.keyDown(listBox, { key: "Escape" });
  const body = (name: string) => within(listBox).getByRole("option", { name: new RegExp(name) });
  fireEvent.click(body("第一"));
  fireEvent.click(body("第三"), { shiftKey: true });
  await waitFor(() => expect(collectionCaption(3)).toBeTruthy());
});

it("CON-S-5 archive badge Shift ranges like body Shift in display order", async () => {
  renderArchive([sub("a.txt"), sub("b.txt"), sub("c.txt")]);
  const list = await screen.findByRole("list", { name: zhCN.archive.listAria });
  // SEL-PR-4: the archive keeps its auto-default all-selected on open.
  await waitFor(() => expect(screen.getByText("已选 3 项")).toBeInTheDocument());
  // Esc clears (CONS-R3); badge Shift from row 0 to row 2 ranges again.
  fireEvent.keyDown(list, { key: "Escape" });
  await waitFor(() => expect(screen.getByText("已选 0 项")).toBeInTheDocument());
  const badges = () => within(list).getAllByRole("checkbox");
  fireEvent.click(badges()[0]!);
  fireEvent.click(badges()[2]!, { shiftKey: true });
  await waitFor(() => expect(screen.getByText("已选 3 项")).toBeInTheDocument());
  // Body Shift on the same anchors gives the same set (icon == body).
  fireEvent.keyDown(list, { key: "Escape" });
  fireEvent.click(within(list).getByRole("button", { name: /^a\.txt/ }));
  fireEvent.click(within(list).getByRole("button", { name: /^c\.txt/ }), { shiftKey: true });
  await waitFor(() => expect(screen.getByText("已选 3 项")).toBeInTheDocument());
});

it("CON-S-5 archive Esc and blank click clear the user selection", async () => {
  renderArchive([sub("a.txt"), sub("b.txt")]);
  const list = await screen.findByRole("list", { name: zhCN.archive.listAria });
  await waitFor(() => expect(screen.getByText("已选 2 项")).toBeInTheDocument());
  fireEvent.keyDown(list, { key: "Escape" });
  await waitFor(() => expect(screen.getByText("已选 0 项")).toBeInTheDocument());
  // Re-select through the badge, then a left-click on the blank area clears (CONS-R3).
  fireEvent.click(within(list).getAllByRole("checkbox")[0]!);
  await waitFor(() => expect(screen.getByText("已选 1 项")).toBeInTheDocument());
  fireEvent.pointerDown(list, { button: 0 });
  fireEvent.pointerUp(list, { button: 0 });
  fireEvent.click(list, { button: 0 });
  await waitFor(() => expect(screen.getByText("已选 0 项")).toBeInTheDocument());
});

it("CON-R-4 archive rows get a context menu with the page's existing actions", async () => {
  renderArchive([{ path: "docs", isDirectory: true, sizeBytes: 0, modifiedAt: null }, sub("a.txt"), sub("b.txt")]);
  const list = await screen.findByRole("list", { name: zhCN.archive.listAria });
  const rows = () => within(list).getAllByRole("listitem");
  // CONS-R4: right-click an unselected row selects only it, then shows its menu.
  fireEvent.keyDown(list, { key: "Escape" });
  fireEvent.contextMenu(rows()[2]!);
  await waitFor(() => expect(screen.getByText("已选 1 项")).toBeInTheDocument());
  const fileMenu = await screen.findByRole("menu", { name: zhCN.archive.entryMenuAria });
  // Item names match the page buttons: 解压 (header); files have no 打开.
  expect(within(fileMenu).getByRole("menuitem", { name: zhCN.archive.extract })).toBeInTheDocument();
  expect(within(fileMenu).queryByRole("menuitem", { name: zhCN.archive.openAction })).toBeNull();
  // Right-click inside the current selection keeps the set (batch menu). docs is row 0.
  fireEvent.keyDown(list, { key: "Escape" });
  fireEvent.click(within(list).getAllByRole("checkbox")[0]!);
  fireEvent.click(within(list).getAllByRole("checkbox")[1]!);
  await waitFor(() => expect(screen.getByText("已选 2 项")).toBeInTheDocument());
  fireEvent.contextMenu(rows()[0]!);
  await waitFor(() => expect(screen.getByText("已选 2 项")).toBeInTheDocument());
  const dirMenu = await screen.findByRole("menu", { name: zhCN.archive.entryMenuAria });
  expect(within(dirMenu).getByRole("menuitem", { name: zhCN.archive.openAction })).toBeInTheDocument();
  // 解压 runs the header's own startConfirm (CONS-R6 same contract).
  fireEvent.click(within(dirMenu).getByRole("menuitem", { name: zhCN.archive.extract }));
  await waitFor(() => expect(screen.getByText(zhCN.archive.confirmTitle)).toBeInTheDocument());
});
