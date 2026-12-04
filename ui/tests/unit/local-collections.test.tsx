import { act, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { useCollections } from "../../src/features/collections/hooks/useCollections";
import type { CollectionItem } from "../../src/domain/collections";
import { openDriveEntry, type OpenDriveEntryDeps } from "../../src/app/openDriveEntry";
import type { DriveEntryDetail } from "../../src/features/files";
import { createSyntheticCollections } from "../../preview/scenarios/collections";
import { drivePort, doc, folder } from "./stage-i-behavior-helpers";

async function setup() {
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === doc.id ? doc : null);
  const a = await fake.port.create({ expectedSessionId: "s", name: "演员" });
  const b = await fake.port.create({ expectedSessionId: "s", name: "系列" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [a.collectionId, b.collectionId], removeCollectionIds: [] });
  return { ...fake, a, b };
}

it("col_1c_tree_navigation_and_media_open", async () => {
  const { port } = await setup(); const open = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenMedia={open} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  expect(open).toHaveBeenCalledWith(doc);
});

it("col_1d_multi_collection_picker_assigns_once", async () => {
  const { port } = await setup(); const write = vi.spyOn(port, "setMemberships");
  render(<CollectionPickerDialog port={port} sessionId="s" entryIds={["new"]} onClose={() => {}} />);
  fireEvent.click(await screen.findByRole("checkbox", { name: "演员" }));
  fireEvent.click(screen.getByRole("checkbox", { name: "系列" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() => expect(write).toHaveBeenCalledTimes(1));
  expect(write.mock.calls[0]![0].addCollectionIds).toHaveLength(2);
});

it("col_1e_remove_from_collection_vs_trash_original", async () => {
  const { port, a, b } = await setup(); const trash = vi.fn(); const feedback = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} trashPort={{ list: vi.fn(), moveToTrash: trash }} onPublishFeedback={feedback} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  fireEvent.click(screen.getByRole("button", { name: "移出合集" }));
  await waitFor(() => expect(feedback).toHaveBeenCalled());
  expect(trash).not.toHaveBeenCalled();
  expect(await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId })).toHaveLength(0);
  expect(await port.listItems({ expectedSessionId: "s", collectionId: b.collectionId })).toHaveLength(1);
});

it("col_1f_missing_item_cleanup", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["missing"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "drive_not_found" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  expect(await screen.findByText(/云盘中已不存在/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "清理失效项" }));
  await waitFor(() => expect(screen.queryByText(/云盘中已不存在/)).not.toBeInTheDocument());
});


it("col_r10_01_index_miss_is_unknown_not_missing", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["private-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "network" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  expect(await screen.findByText(/项目名称未知/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "清理失效项" })).not.toBeInTheDocument();
  expect(screen.queryByText(/private-id/)).not.toBeInTheDocument();
});


it("col_r10_01_cleanup_removes_only_confirmed_missing", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["missing-id", "unknown-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  const getEntry = vi.fn(({ entryId }: { entryId: string }) => Promise.reject({ code: entryId === "missing-id" ? "not_found" : "network" }));
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry }} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  expect(await screen.findByText(/1 个项目在云盘中已不存在/)).toBeInTheDocument();
  expect(screen.queryByText(/missing-id|unknown-id/)).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "清理失效项" }));
  await waitFor(async () => expect((await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId })).map((item) => item.entryId)).toEqual(expect.arrayContaining(["unknown-id", doc.id])));
  expect((await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId })).map((item) => item.entryId)).not.toContain("missing-id");
});

it("col_r10_01_notice_has_no_raw_ids", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["raw-secret-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "drive_not_found" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  expect(await screen.findByText(/1 个项目在云盘中已不存在/)).toBeInTheDocument();
  expect(screen.queryByText(/raw-secret-id/)).not.toBeInTheDocument();
});

function opener(detail: DriveEntryDetail) {
  return {
    sessionId: "s", getEntry: vi.fn().mockResolvedValue(detail), activeSessionIdRef: { current: "s" },
    canPlayMedia: true, openMediaEntry: vi.fn(), setFilesNavigate: vi.fn(),
    clearFilesSearchOrigin: vi.fn(), openFilesPage: vi.fn(),
  } satisfies OpenDriveEntryDeps;
}
const rootCrumb = { id: null, name: "我的云盘" };
const videoDetail: DriveEntryDetail = { id: "clip", name: "视频", kind: "file", category: "video", sizeBytes: 20, modifiedAt: null, starred: false, locationPath: [rootCrumb], createdAt: null, folderStats: null };

it("col_r10_02_open_media_plays", async () => {
  const deps = opener(videoDetail);
  openDriveEntry(deps, { id: "clip", kind: "file", category: "video" });
  await waitFor(() => expect(deps.openMediaEntry).toHaveBeenCalledWith("clip", false, "video"));
  expect(deps.setFilesNavigate).not.toHaveBeenCalled();
});

it("col_r10_02_open_folder_navigates", async () => {
  const deps = opener({ ...folder, locationPath: [rootCrumb], createdAt: null, folderStats: null });
  openDriveEntry(deps, { id: folder.id, kind: "folder", category: "folder" });
  await waitFor(() => expect(deps.setFilesNavigate).toHaveBeenCalledTimes(1));
  const request = deps.setFilesNavigate.mock.calls[0]![0];
  expect(request.path).toEqual([rootCrumb, { id: folder.id, name: folder.name }]);
  expect(request.selectEntryId).toBeUndefined();
  expect(deps.openMediaEntry).not.toHaveBeenCalled();
  expect(deps.clearFilesSearchOrigin).toHaveBeenCalled();
  expect(deps.openFilesPage).toHaveBeenCalled();
});

it("col_r10_02_open_document_navigates_to_location", async () => {
  const locationPath = [rootCrumb, { id: folder.id, name: folder.name }];
  const deps = opener({ ...doc, locationPath, createdAt: null, folderStats: null });
  openDriveEntry(deps, { id: doc.id, kind: "file", category: "doc" });
  await waitFor(() => expect(deps.setFilesNavigate).toHaveBeenCalledTimes(1));
  const request = deps.setFilesNavigate.mock.calls[0]![0];
  expect(request.path).toEqual(locationPath);
  expect(request.selectEntryId).toBe(doc.id);
  expect(deps.openMediaEntry).not.toHaveBeenCalled();
});

it("col_r10_02_page_delegates_open_to_shared_path", async () => {
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
  const a = await fake.port.create({ expectedSessionId: "s", name: "演员" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [folder.id], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  const openEntry = vi.fn(); const openMedia = vi.fn();
  render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onOpenMedia={openMedia} onOpenEntry={openEntry} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行/ }));
  expect(openEntry).toHaveBeenCalledWith(expect.objectContaining({ id: folder.id, kind: "folder" }));
  expect(openMedia).not.toHaveBeenCalled();
});

it("col_r10_03_stale_items_response_ignored", async () => {
  const { port, a, b } = await setup();
  const gates = new Map<string, { resolve: (value: CollectionItem[]) => void }>();
  vi.spyOn(port, "listItems").mockImplementation((input) => new Promise<CollectionItem[]>((resolve) => { gates.set(input.collectionId, { resolve }); }));
  const { result } = renderHook(() => useCollections(port, "s"));
  act(() => result.current.setActiveId(a.collectionId));
  await waitFor(() => expect(gates.has(a.collectionId)).toBe(true));
  act(() => result.current.setActiveId(b.collectionId));
  await waitFor(() => expect(gates.has(b.collectionId)).toBe(true));
  act(() => gates.get(b.collectionId)?.resolve([{ entryId: "b-item", addedAtMs: 0, entry: null }]));
  act(() => gates.get(a.collectionId)?.resolve([{ entryId: "a-item", addedAtMs: 0, entry: null }]));
  await waitFor(() => expect(result.current.items.map((item) => item.entryId)).toEqual(["b-item"]));
});

it("col_r10_04_error_clears_after_success", async () => {
  const { port, a } = await setup();
  let fail = true;
  vi.spyOn(port, "listItems").mockImplementation(async (input) => {
    if (fail) throw { code: "network", messageKey: "network.error", retry: "manual" };
    return input.collectionId === a.collectionId ? [{ entryId: doc.id, addedAtMs: 0, entry: doc }] : [];
  });
  const { result } = renderHook(() => useCollections(port, "s"));
  act(() => result.current.setActiveId(a.collectionId));
  await waitFor(() => expect(result.current.error).toBeTruthy());
  fail = false;
  await act(async () => { await result.current.refreshItems(); });
  expect(result.current.error).toBeNull();
  expect(result.current.items.map((item) => item.entryId)).toEqual([doc.id]);
});

it("col_r10_05_delete_parent_resets_active_descendant", async () => {
  const fake = createSyntheticCollections(() => "account", () => null);
  const parent = await fake.port.create({ expectedSessionId: "s", name: "父合集", parentId: null });
  const child = await fake.port.create({ expectedSessionId: "s", name: "子合集", parentId: parent.collectionId });
  const { result } = renderHook(() => useCollections(fake.port, "s"));
  act(() => result.current.setActiveId(child.collectionId));
  await waitFor(() => expect(result.current.activeId).toBe(child.collectionId));
  await act(async () => { await result.current.deleteCollection(parent.collectionId); });
  await waitFor(() => expect(result.current.activeId).toBeNull());
});

it("col_r10_06_context_menu_keyboard_and_escape", async () => {
  const { port } = await setup();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenMedia={vi.fn()} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  const row = await screen.findByRole("option", { name: /说明/ });
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  const menu = await screen.findByRole("menu", { name: "条目操作" });
  const items = within(menu).getAllByRole("menuitem");
  expect(items.length).toBeGreaterThan(0);
  expect(document.activeElement).toBe(items[0]);
  fireEvent.keyDown(menu, { key: "ArrowDown" });
  expect(document.activeElement).toBe(items[1]);
  fireEvent.keyDown(menu, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).not.toBeInTheDocument());
  expect(document.activeElement).toBe(row);
});

it("col_r10_07_trash_confirm_is_destructive_with_body", async () => {
  const { port } = await setup(); const trash = vi.fn().mockResolvedValue([]);
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} trashPort={{ moveToTrash: trash }} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(screen.getByRole("button", { name: "删除云盘原文件" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText(/1 个项目移入回收站，并从所有合集中移除/)).toBeInTheDocument();
  const confirm = within(dialog).getByRole("button", { name: "移入回收站" });
  expect(confirm.className).toContain("mp-btn--danger-tint");
  expect(confirm.className).not.toContain("mp-btn--primary");
});

it("col_r10_08_expansion_survives_relogin_same_account", async () => {
  localStorage.clear();
  const fake = createSyntheticCollections(() => "account", () => null);
  const parent = await fake.port.create({ expectedSessionId: "s1", name: "父合集", parentId: null });
  await fake.port.create({ expectedSessionId: "s1", name: "子合集", parentId: parent.collectionId });
  const view = render(<CollectionsPage port={fake.port} sessionId="s1" accountLabel="acct-r10" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "展开父合集" }));
  await waitFor(() => expect(JSON.parse(localStorage.getItem("mypikpak.collections.expanded:acct-r10") ?? "[]")).toContain(parent.collectionId));
  view.unmount();
  render(<CollectionsPage port={fake.port} sessionId="s2" accountLabel="acct-r10" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  expect(await screen.findByRole("button", { name: "折叠父合集" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "子合集" })).toBeInTheDocument();
});
