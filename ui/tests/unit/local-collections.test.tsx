import { useRef, useState } from "react";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { TransferPort } from "../../src/features/transfers";
import type { AppRoute } from "../../src/app/routes";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { useCollections } from "../../src/features/collections/hooks/useCollections";
import type { CollectionItem } from "../../src/domain/collections";
import { useCollectionSidebar } from "../../src/features/collections/hooks/useCollectionSidebar";
import { useCollectionMemberships } from "../../src/app/hooks/useCollectionMemberships";
import { useCollectionQuickAdd } from "../../src/app/hooks/useCollectionQuickAdd";
import { CollectionRecentSubmenu } from "../../src/components/CollectionRecentSubmenu";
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
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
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

it("col_2a_empty_delete_undo", async () => {
  const fake = createSyntheticCollections(() => "account", () => null); const node = await fake.port.create({ expectedSessionId: "s", name: "空" }); const feedback = vi.fn();
  render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onPublishFeedback={feedback} />);
  await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "空" }); fireEvent.click(screen.getByRole("button", { name: "空 操作" })); fireEvent.click(await screen.findByRole("menuitem", { name: "删除片单" }));
  await waitFor(() => expect(feedback).toHaveBeenCalledWith("已删除片单", "check", expect.objectContaining({ label: "撤销" }), expect.any(Function)));
  const action = feedback.mock.calls.at(-1)![2] as { onClick: () => void }; await act(async () => action.onClick());
  expect((await fake.port.listTree({ expectedSessionId: "s" })).map((item) => item.collectionId)).toContain(node.collectionId);
});

it("col_2h_sidebar_resize_clamps_200_400", () => {
  const { result } = renderHook(() => useCollectionSidebar("account"));
  act(() => result.current.resize(1000)); expect(result.current.width).toBe(400);
  act(() => result.current.resize(-100)); expect(result.current.width).toBe(300);
  act(() => result.current.resize(-1000)); expect(result.current.collapsed).toBe(true);
});

it("col_2h_width_persists_per_account", () => {
  const first = renderHook(() => useCollectionSidebar("persist-account"));
  act(() => first.result.current.resize(32)); first.unmount();
  const second = renderHook(() => useCollectionSidebar("persist-account"));
  expect(second.result.current.width).toBe(288);
  second.unmount();
  expect(renderHook(() => useCollectionSidebar("other-account")).result.current.width).toBe(256);
});

it("col_2h_drag_below_160_collapses", () => {
  const { result } = renderHook(() => useCollectionSidebar("drag-account"));
  act(() => result.current.resize(-120)); expect(result.current.width).toBe(256);
  act(() => result.current.resize(-100)); expect(result.current.collapsed).toBe(true);
});

it("col_2h_double_click_resets_width", () => {
  const { result } = renderHook(() => useCollectionSidebar("reset-account"));
  act(() => result.current.resize(100)); expect(result.current.width).toBe(356);
  act(() => result.current.resetWidth()); expect(result.current.width).toBe(256);
});

it("col_2h_collapse_persists_per_account", () => {
  const first = renderHook(() => useCollectionSidebar("collapse-account"));
  act(() => first.result.current.toggle()); expect(first.result.current.collapsed).toBe(true); first.unmount();
  const second = renderHook(() => useCollectionSidebar("collapse-account")); expect(second.result.current.collapsed).toBe(true); second.unmount();
});

it("col_2h_drawer_below_1024", async () => {
  const originalWidth = window.innerWidth; const originalMatchMedia = window.matchMedia;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 980 });
  window.matchMedia = vi.fn(() => ({ matches: true, media: "(max-width: 1024px)", onchange: null, addEventListener: vi.fn(), removeEventListener: vi.fn(), addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn() }));
  const { port } = await setup();
  render(<CollectionsPage port={port} sessionId="drawer" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  expect(await screen.findByRole("button", { name: "显示片单树（Ctrl+Shift+B）" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" }));
  expect(await screen.findByRole("tree", { name: "片单树" })).toBeVisible();
  fireEvent.keyDown(document.querySelector(".mp-collections")!, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("tree", { name: "片单树" })).toBeNull());
  Object.defineProperty(window, "innerWidth", { configurable: true, value: originalWidth }); window.matchMedia = originalMatchMedia;
});

it("col_2h_breadcrumb_usable_when_collapsed", async () => {
  const fake = createSyntheticCollections(() => "account", () => null); await fake.port.create({ expectedSessionId: "crumb", name: "面包屑" });
  render(<CollectionsPage port={fake.port} sessionId="crumb" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "面包屑" }));
  fireEvent.click(screen.getByRole("button", { name: "收起片单树" }));
  expect(screen.getByRole("navigation", { name: "片单路径" })).toHaveTextContent("面包屑");
  expect(screen.getByRole("button", { name: "显示片单树（Ctrl+Shift+B）" })).toBeVisible();
});

it("col_2h_toggle_is_button_not_hover", async () => {
  const { port } = await setup(); render(<CollectionsPage port={port} sessionId="hover" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  const tree = await screen.findByRole("tree", { name: "片单树" });
  const collapse = screen.getByRole("button", { name: "收起片单树" });
  expect(collapse).toHaveAttribute("title", "收起片单树 (Ctrl+Shift+B)");
  expect(collapse.querySelector('[data-icon="sidebar"]')).toBeInTheDocument();
  expect(collapse).toHaveTextContent("");
  fireEvent.mouseEnter(screen.getByText("我的片单").parentElement!);
  expect(tree).toBeVisible();
  expect(collapse).toBeVisible();
});

it("col_2h_shortcut_scoped_to_page", async () => {
  const { port } = await setup(); render(<CollectionsPage port={port} sessionId="shortcut" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  const page = document.querySelector(".mp-collections")!; await screen.findByRole("tree", { name: "片单树" });
  fireEvent.keyDown(page, { key: "b", ctrlKey: true, shiftKey: true });
  await waitFor(() => expect(screen.queryByRole("tree", { name: "片单树" })).toBeNull());
  fireEvent.keyDown(document.body, { key: "b", ctrlKey: true, shiftKey: true });
  expect(screen.queryByRole("tree", { name: "片单树" })).toBeNull();
});

it("col_2f_recent_submenu", () => {
  const recent = Array.from({ length: 7 }, (_, index) => ({ id: String(index), name: `片单 ${index}` })); const choose = vi.fn(); const picker = vi.fn();
  render(<CollectionRecentSubmenu labels={{ add: "加入片单", recentAria: "最近使用的片单", choose: "选择片单…" }} recent={recent} onChoose={choose} onChoosePicker={picker} />);
  fireEvent.click(screen.getByRole("menuitem", { name: "加入片单" }));
  expect(screen.getByRole("menu", { name: "最近使用的片单" }).querySelectorAll('[role="menuitem"]')).toHaveLength(6);
  fireEvent.click(screen.getByRole("menuitem", { name: "片单 0" })); expect(choose).toHaveBeenCalledWith("0");
});

it("col_2f_quick_add_updates_membership_and_undoes", async () => {
  const { port, a } = await setup(); const feedback = vi.fn();
  const { result } = renderHook(() => useCollectionQuickAdd(port, "s", "quick-account", feedback));
  await act(async () => { await result.current.quickAdd(["quick-entry"], a.collectionId); });
  expect(await port.entryMemberships({ expectedSessionId: "s", entryIds: ["quick-entry"] })).toEqual([{ entryId: "quick-entry", collectionIds: [a.collectionId] }]);
  expect(feedback).toHaveBeenCalledWith(`已加入 ${a.name} 等 1 个片单`, "check", expect.objectContaining({ label: "撤销" }));
  const undo = feedback.mock.calls.at(-1)![2] as { onClick: () => void };
  await act(async () => undo.onClick());
  expect(await port.entryMemberships({ expectedSessionId: "s", entryIds: ["quick-entry"] })).toEqual([{ entryId: "quick-entry", collectionIds: [] }]);
});

it("col_2g_membership_badge_batched", async () => {
  const { port, a, b } = await setup(); const memberships = vi.spyOn(port, "entryMemberships");
  const { result } = renderHook(() => useCollectionMemberships(port, "s"));
  act(() => result.current.onVisibleEntriesChange([{ id: doc.id, name: doc.name, kind: doc.kind, category: doc.category, sizeLabel: "1 B", modifiedLabel: "" }]));
  await waitFor(() => expect(result.current.badges.get(doc.id)?.count).toBe(2));
  expect(memberships).toHaveBeenCalledTimes(1); expect(memberships.mock.calls[0]![0].entryIds).toEqual([doc.id]);
  expect(result.current.badges.get(doc.id)?.tooltip).toBe(`已在 2 个片单：${a.name}、${b.name}`);
});

it("col_2g_badge_tooltip_copy", async () => {
  const { port, a, b } = await setup();
  const { result } = renderHook(() => useCollectionMemberships(port, "s"));
  act(() => result.current.onVisibleEntriesChange([{ id: doc.id, name: doc.name, kind: doc.kind, category: doc.category, sizeLabel: "1 B", modifiedLabel: "" }]));
  await waitFor(() => expect(result.current.badges.get(doc.id)).toBeDefined());
  expect(result.current.badges.get(doc.id)?.tooltip).toBe(`已在 2 个片单：${a.name}、${b.name}`);
});

it("col_2g_badges_never_gate_first_paint", async () => {
  const { port } = await setup(); let release!: (value: { entryId: string; collectionIds: string[] }[]) => void;
  vi.spyOn(port, "entryMemberships").mockImplementation(() => new Promise((resolve) => { release = resolve; }));
  const { result } = renderHook(() => useCollectionMemberships(port, "s"));
  act(() => result.current.onVisibleEntriesChange([{ id: doc.id, name: doc.name, kind: doc.kind, category: doc.category, sizeLabel: "1 B", modifiedLabel: "" }]));
  expect(result.current.badges.size).toBe(0);
  await waitFor(() => expect(release).toBeTypeOf("function"));
  await act(async () => { release([{ entryId: doc.id, collectionIds: [] }]); });
});

it("col_2g_stale_membership_result_dropped", async () => {
  const { port, a, b } = await setup(); const resolvers: ((value: { entryId: string; collectionIds: string[] }[]) => void)[] = [];
  vi.spyOn(port, "entryMemberships").mockImplementation(() => new Promise((resolve) => resolvers.push(resolve)));
  const { result } = renderHook(() => useCollectionMemberships(port, "s"));
  const entry = (id: string) => ({ id, name: id, kind: "file" as const, category: "doc" as const, sizeLabel: "1 B", modifiedLabel: "" });
  act(() => result.current.onVisibleEntriesChange([entry("old")])); act(() => result.current.onVisibleEntriesChange([entry("new")]));
  await waitFor(() => expect(resolvers).toHaveLength(2));
  await act(async () => { resolvers[1]!([{ entryId: "new", collectionIds: [a.collectionId] }]); });
  await act(async () => { resolvers[0]!([{ entryId: "old", collectionIds: [b.collectionId] }]); });
  expect(result.current.badges.has("new")).toBe(true); expect(result.current.badges.has("old")).toBe(false);
});

it("col_2a_nonempty_delete_confirm_then_undo_restores_tree", async () => {
  const { port, a, b } = await setup(); await port.create({ expectedSessionId: "s", parentId: a.collectionId, name: "子" }); const feedback = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={feedback} />);
  await within(await screen.findByRole("tree", { name: "片单树" })).findByRole("button", { name: "演员" }); fireEvent.click(await screen.findByRole("button", { name: "演员 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" }));
  fireEvent.click(await screen.findByRole("button", { name: "删除片单" }));
  await waitFor(() => expect(port.listTree({ expectedSessionId: "s" })).resolves.toHaveLength(1));
  const undo = feedback.mock.calls.at(-1)![2] as { onClick: () => void }; await act(async () => undo.onClick());
  const restored = await port.listTree({ expectedSessionId: "s" });
  expect(restored.map((node) => [node.collectionId,node.parentId,node.name])).toEqual(expect.arrayContaining([[a.collectionId,null,"演员"],[b.collectionId,null,"系列"],[expect.any(String),a.collectionId,"子"]]));
  expect((await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId, includeDescendants: false })).map((item) => item.entryId)).toContain(doc.id);
});

it("col_2a_undo_after_parent_deleted_shows_failure", async () => {
  const fake = createSyntheticCollections(() => "account", () => null); const parent = await fake.port.create({ expectedSessionId: "s", name: "上级" });
  const a = await fake.port.create({ expectedSessionId: "s", parentId: parent.collectionId, name: "演员" }); const child = await fake.port.create({ expectedSessionId: "s", parentId: a.collectionId, name: "子" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [child.collectionId], removeCollectionIds: [] }); const port = fake.port;
  const feedback = vi.fn(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={feedback} />);
  fireEvent.click(await screen.findByRole("button", { name: "展开上级" }));
  await screen.findByRole("button", { name: "演员 操作" }); fireEvent.click(screen.getByRole("button", { name: "演员 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" })); fireEvent.click(await screen.findByRole("button", { name: "删除片单" }));
  await waitFor(() => expect(feedback).toHaveBeenCalled()); const undo = feedback.mock.calls.at(-1)![2] as { onClick: () => void }; await port.delete({ expectedSessionId: "s", collectionId: parent.collectionId }); await act(async () => undo.onClick());
  await waitFor(() => expect(feedback).toHaveBeenCalledWith("无法撤销：上级片单已被删除", "alert"));
});

it("col_2a_confirm_text_n_and_m", async () => {
  const { port, a } = await setup(); const child = await port.create({ expectedSessionId: "s", parentId: a.collectionId, name: "子" });
  await port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [child.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  await screen.findByRole("button", { name: "演员 操作" }); fireEvent.click(screen.getByRole("button", { name: "演员 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" }));
  expect(await screen.findByText("包含 1 个子片单、1 个项目，云盘文件不受影响")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "取消" })); cleanup();
  const emptyTree = createSyntheticCollections(() => "account", () => null); const direct = await emptyTree.port.create({ expectedSessionId: "s", name: "直接项目" });
  await emptyTree.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [direct.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={emptyTree.port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  await screen.findByRole("button", { name: "直接项目 操作" }); fireEvent.click(screen.getByRole("button", { name: "直接项目 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" }));
  expect(await screen.findByText("包含 1 个项目，云盘文件不受影响")).toBeInTheDocument();
});

it("col_2d_row_menu_replaces_three_buttons", async () => {
  const { port } = await setup(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  const row = await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }); const treeRow = row.closest<HTMLElement>(".mp-collection-tree-row")!;
  expect(within(treeRow).getAllByRole("button")).toHaveLength(2); expect(treeRow.querySelector(".mp-collection-count-slot .mp-collection-count")).toBeTruthy();
  fireEvent.keyDown(row, { key: "F10", shiftKey: true });
  expect(await screen.findByRole("menuitem", { name: "新建子片单" })).toBeInTheDocument(); expect(screen.getByRole("menuitem", { name: "重命名" })).toBeInTheDocument(); expect(screen.getByRole("menuitem", { name: "删除片单" })).toBeInTheDocument();
});

it("col_2d_inline_edit_in_place", async () => {
  const newPort = async () => { const fake = createSyntheticCollections(() => "account", () => null); const root = await fake.port.create({ expectedSessionId: "s", name: "原名" }); return { ...fake, root }; };
  {
    const { port } = await newPort(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />); await screen.findByRole("button", { name: "原名 操作" }); fireEvent.click(screen.getAllByRole("button", { name: "原名 操作" })[0]!); fireEvent.click(screen.getByRole("menuitem", { name: "重命名" })); fireEvent.change(screen.getByRole("textbox", { name: "片单新名称" }), { target: { value: "回车保存" } }); fireEvent.keyDown(screen.getByRole("textbox", { name: "片单新名称" }), { key: "Enter" }); await waitFor(async () => expect((await port.listTree({ expectedSessionId: "s" }))[0]?.name).toBe("回车保存")); cleanup();
  }
  {
    const { port } = await newPort(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />); await screen.findByRole("button", { name: "原名 操作" }); fireEvent.click(screen.getAllByRole("button", { name: "原名 操作" })[0]!); fireEvent.click(screen.getByRole("menuitem", { name: "重命名" })); const input = screen.getByRole("textbox", { name: "片单新名称" }); fireEvent.change(input, { target: { value: "取消" } }); fireEvent.keyDown(input, { key: "Escape" }); expect((await port.listTree({ expectedSessionId: "s" }))[0]?.name).toBe("原名"); cleanup();
  }
  {
    const { port } = await newPort(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />); await screen.findByRole("button", { name: "原名 操作" }); fireEvent.click(screen.getAllByRole("button", { name: "原名 操作" })[0]!); fireEvent.click(screen.getByRole("menuitem", { name: "重命名" })); const input = screen.getByRole("textbox", { name: "片单新名称" }); fireEvent.change(input, { target: { value: "失焦保存" } }); fireEvent.blur(input); await waitFor(async () => expect((await port.listTree({ expectedSessionId: "s" }))[0]?.name).toBe("失焦保存")); cleanup();
  }
  {
    const { port } = await newPort(); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />); await screen.findByRole("button", { name: "原名 操作" }); fireEvent.click(screen.getAllByRole("button", { name: "原名 操作" })[0]!); fireEvent.click(screen.getByRole("menuitem", { name: "重命名" })); fireEvent.blur(screen.getByRole("textbox", { name: "片单新名称" })); expect((await port.listTree({ expectedSessionId: "s" }))[0]?.name).toBe("原名"); cleanup();
  }
  {
    const { port } = await newPort(); vi.spyOn(port, "rename").mockRejectedValue(new Error("save failed")); render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />); await screen.findByRole("button", { name: "原名 操作" }); fireEvent.click(screen.getAllByRole("button", { name: "原名 操作" })[0]!); fireEvent.click(screen.getByRole("menuitem", { name: "重命名" })); const input = screen.getByRole("textbox", { name: "片单新名称" }); fireEvent.change(input, { target: { value: "失败保留" } }); fireEvent.keyDown(input, { key: "Enter" }); expect(await screen.findByRole("alert")).toHaveTextContent("无法保存片单，请重试"); expect(input).toHaveValue("失败保留"); cleanup();
  }
});

it("col_2d_focus_after_delete", async () => {
  const fake = createSyntheticCollections(() => "account", () => null); await fake.port.create({ expectedSessionId: "s", name: "A" }); await fake.port.create({ expectedSessionId: "s", name: "B" }); render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  await screen.findByRole("button", { name: "A 操作" }); fireEvent.click(screen.getByRole("button", { name: "A 操作" })); fireEvent.click(await screen.findByRole("menuitem", { name: "删除片单" })); await waitFor(() => expect(screen.getByRole("treeitem", { name: "B" })).toHaveFocus());
});

it("col_2e_overview_and_single_empty_state", async () => {
  const fake = createSyntheticCollections(() => "account", () => null); const navigate = vi.fn(); const feedback = vi.fn();
  const { rerender } = render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onNavigateFiles={navigate} onPublishFeedback={feedback} />);
  expect(await screen.findByRole("heading", { name: "还没有本地片单" })).toBeInTheDocument(); expect(screen.queryByText("还没有片单")).not.toBeInTheDocument(); fireEvent.click(screen.getByRole("button", { name: "去全部文件挑选" })); expect(navigate).toHaveBeenCalledOnce();
  fireEvent.click(document.querySelector<HTMLElement>(".mp-empty-state button")!); expect(screen.getByRole("textbox", { name: "片单名称" })).toBeInTheDocument();
  await fake.port.create({ expectedSessionId: "s", name: "root" }); rerender(<CollectionsPage port={fake.port} sessionId="s2" drivePort={drivePort()} onPublishFeedback={feedback} />); await waitFor(() => expect(document.querySelector(".mp-collection-overview")).not.toBeNull()); const overview = document.querySelector<HTMLElement>(".mp-collection-overview")!; expect(within(overview).getByRole("button", { name: /^root 片单$/ })).toBeInTheDocument(); expect(within(overview).queryByText(/0 个项目/)).toBeNull();
});

it("col_2e_picker_counts_k_of_n", async () => {
  const { port, a } = await setup(); const child = await port.create({ expectedSessionId: "s", parentId: a.collectionId, name: "空" });
  render(<CollectionPickerDialog port={port} sessionId="s" entryIds={[doc.id, "missing"]} onClose={() => {}} />);
  expect(await screen.findAllByText("已含 1/2")).toHaveLength(2); expect(screen.queryByLabelText("已含 0/2")).not.toBeInTheDocument(); expect(await screen.findByRole("checkbox", { name: "空" })).toBeInTheDocument();
  expect(child.parentId).toBe(a.collectionId);
});

it("col_2e_picker_create_under_highlighted", async () => {
  const { port, a } = await setup(); render(<CollectionPickerDialog port={port} sessionId="s" entryIds={[doc.id]} onClose={() => {}} />);
  const label = (await screen.findByRole("checkbox", { name: /^演员/ })).closest("label")!; fireEvent.click(label);
  fireEvent.change(screen.getByRole("textbox", { name: "新片单名称" }), { target: { value: "子片单" } }); fireEvent.click(screen.getByRole("button", { name: "新建片单" }));
  const checkbox = await screen.findByRole("checkbox", { name: "子片单" }); expect(checkbox).toBeChecked(); expect((await port.listTree({ expectedSessionId: "s" })).find((node) => node.name === "子片单")?.parentId).toBe(a.collectionId);
});

it("col_1e_remove_from_collection_vs_trash_original", async () => {
  const { port, a, b } = await setup(); const trash = vi.fn(); const feedback = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} trashPort={{ list: vi.fn(), moveToTrash: trash }} onPublishFeedback={feedback} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: new RegExp(doc.name) }));
  fireEvent.click(screen.getByRole("button", { name: "移出片单" }));
  await waitFor(() => expect(feedback).toHaveBeenCalled());
  expect(trash).not.toHaveBeenCalled();
  expect(await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId, includeDescendants: false })).toHaveLength(0);
  expect(await port.listItems({ expectedSessionId: "s", collectionId: b.collectionId, includeDescendants: false })).toHaveLength(1);
});

it("col_1f_missing_item_cleanup", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["missing"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "drive_not_found" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  expect(await screen.findByText(/云盘中已不存在/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "清理失效项" }));
  await waitFor(() => expect(screen.queryByText(/云盘中已不存在/)).not.toBeInTheDocument());
});


it("col_r10_01_index_miss_is_unknown_not_missing", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["private-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "network" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  expect(await screen.findByText(/项目名称未知/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "清理失效项" })).not.toBeInTheDocument();
  expect(screen.queryByText(/private-id/)).not.toBeInTheDocument();
});


it("col_r10_01_cleanup_removes_only_confirmed_missing", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["missing-id", "unknown-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  const getEntry = vi.fn(({ entryId }: { entryId: string }) => Promise.reject({ code: entryId === "missing-id" ? "not_found" : "network" }));
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  expect(await screen.findByText(/1 个项目在云盘中已不存在/)).toBeInTheDocument();
  expect(screen.queryByText(/missing-id|unknown-id/)).not.toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "清理失效项" }));
  await waitFor(async () => expect((await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId, includeDescendants: false })).map((item) => item.entryId)).toEqual(expect.arrayContaining(["unknown-id", doc.id])));
  expect((await port.listItems({ expectedSessionId: "s", collectionId: a.collectionId, includeDescendants: false })).map((item) => item.entryId)).not.toContain("missing-id");
});

it("col_r10_01_notice_has_no_raw_ids", async () => {
  const { port, a } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["raw-secret-id"], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={{ ...drivePort(), getEntry: vi.fn().mockRejectedValue({ code: "drive_not_found" }) }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  expect(await screen.findByText(/1 个项目在云盘中已不存在/)).toBeInTheDocument();
  expect(screen.queryByText(/raw-secret-id/)).not.toBeInTheDocument();
});

function opener(detail: DriveEntryDetail) {
  return {
    sessionId: "s", getEntry: vi.fn().mockResolvedValue(detail), activeSessionIdRef: { current: "s" },
    canPlayMedia: true, openMediaEntry: vi.fn(), setFilesNavigate: vi.fn(),
    clearFilesSearchOrigin: vi.fn(), openFilesPage: vi.fn(),
    navSeqRef: { current: 0 },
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

it("col_r10_02_open_document_opens_viewer", async () => {
  // LC-41 / VWR-B05: every file reaches the viewer; an unsupported format shows its card there.
  const locationPath = [rootCrumb, { id: folder.id, name: folder.name }];
  const deps = opener({ ...doc, locationPath, createdAt: null, folderStats: null });
  openDriveEntry(deps, { id: doc.id, kind: "file", category: "doc" });
  await waitFor(() => expect(deps.openMediaEntry).toHaveBeenCalledWith(doc.id, false, "doc"));
  expect(deps.openMediaEntry).toHaveBeenCalledTimes(1);
  expect(deps.setFilesNavigate).not.toHaveBeenCalled();
  expect(deps.openFilesPage).not.toHaveBeenCalled();
});

it("col_3a_plain_folder_browses_in_place", async () => {
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === folder.id ? folder : null);
  const a = await fake.port.create({ expectedSessionId: "s", name: "演员" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [folder.id], addCollectionIds: [a.collectionId], removeCollectionIds: [] });
  const openEntry = vi.fn(); const openMedia = vi.fn();
  render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onOpenMedia={openMedia} onOpenEntry={openEntry} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.doubleClick(await screen.findByRole("option", { name: /旅行/ }));
  await waitFor(() => expect(screen.getByRole("navigation", { name: "片单路径" })).toHaveTextContent("旅行"));
  expect(openEntry).not.toHaveBeenCalled();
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
  const parent = await fake.port.create({ expectedSessionId: "s", name: "父片单", parentId: null });
  const child = await fake.port.create({ expectedSessionId: "s", name: "子片单", parentId: parent.collectionId });
  const { result } = renderHook(() => useCollections(fake.port, "s"));
  act(() => result.current.setActiveId(child.collectionId));
  await waitFor(() => expect(result.current.activeId).toBe(child.collectionId));
  await act(async () => { await result.current.deleteCollection(parent.collectionId); });
  await waitFor(() => expect(result.current.activeId).toBeNull());
});

it("col_r10_06_context_menu_keyboard_and_escape", async () => {
  const { port } = await setup();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenMedia={vi.fn()} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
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

it("col_r10_06b_late_route_focus_frame_keeps_keyboard_menu_focus", async () => {
  // Slow machines (2-core CI) run the route-change focus frame after a keyboard menu has opened.
  const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation((cb) => window.setTimeout(() => cb(performance.now()), 150));
  const caf = vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => window.clearTimeout(id));
  try {
    const { port } = await setup();
    render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenMedia={vi.fn()} onPublishFeedback={() => {}} />);
    fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
    const row = await screen.findByRole("option", { name: /说明/ });
    fireEvent.keyDown(row, { key: "F10", shiftKey: true });
    const menu = await screen.findByRole("menu", { name: "条目操作" });
    const first = within(menu).getAllByRole("menuitem")[0];
    await waitFor(() => expect(document.activeElement).toBe(first));
    await new Promise((resolve) => window.setTimeout(resolve, 400));
    expect(document.activeElement).toBe(first);
  } finally {
    raf.mockRestore();
    caf.mockRestore();
  }
});

it("col_r10_07_trash_confirm_is_destructive_with_body", async () => {
  const { port } = await setup(); const trash = vi.fn().mockResolvedValue([]);
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} trashPort={{ moveToTrash: trash }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(screen.getByRole("button", { name: "移到回收站" }));
  const dialog = await screen.findByRole("dialog");
  expect(within(dialog).getByText(/1 个项目移到回收站，并从所有片单中移除/)).toBeInTheDocument();
  const confirm = within(dialog).getByRole("button", { name: "移到回收站" });
  expect(confirm.className).toContain("mp-btn--danger-tint");
  expect(confirm.className).not.toContain("mp-btn--primary");
});

it("col_r10_08_expansion_survives_relogin_same_account", async () => {
  localStorage.clear();
  const fake = createSyntheticCollections(() => "account", () => null);
  const parent = await fake.port.create({ expectedSessionId: "s1", name: "父片单", parentId: null });
  await fake.port.create({ expectedSessionId: "s1", name: "子片单", parentId: parent.collectionId });
  const view = render(<CollectionsPage port={fake.port} sessionId="s1" accountLabel="acct-r10" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "展开父片单" }));
  await waitFor(() => expect(JSON.parse(localStorage.getItem("mypikpak.collections.expanded:acct-r10") ?? "[]")).toContain(parent.collectionId));
  view.unmount();
  render(<CollectionsPage port={fake.port} sessionId="s2" accountLabel="acct-r10" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  expect(await screen.findByRole("button", { name: "折叠父片单" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "子片单" })).toBeInTheDocument();
});

it("col_ux_delete_active_collection_leaves_no_residue", async () => {
  const { port } = await setup();
  await port.setMemberships({ expectedSessionId: "s", entryIds: ["unknown"], addCollectionIds: [(await port.listTree({ expectedSessionId: "s" }))[0]!.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(screen.getByRole("button", { name: "演员 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" })); fireEvent.click(await screen.findByRole("button", { name: "删除片单" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^演员$/ })).not.toBeInTheDocument());
  await waitFor(() => expect(screen.queryByRole("option", { name: /说明/ })).not.toBeInTheDocument());
  expect(screen.queryByText(/项目名称未知/)).not.toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole("button", { name: "移出片单" })).not.toBeInTheDocument());
  expect(screen.getByRole("heading", { name: "我的影库", level: 1 })).toBeInTheDocument();
  expect(screen.getByText("1 个片单，0 部作品")).toBeInTheDocument();
});

it("col_ux_delete_parent_of_active_leaves_no_residue", async () => {
  localStorage.clear();
  const fake = createSyntheticCollections(() => "account", (_account, id) => id === doc.id ? doc : null);
  const parent = await fake.port.create({ expectedSessionId: "s", name: "父片单" });
  const child = await fake.port.create({ expectedSessionId: "s", name: "子片单", parentId: parent.collectionId });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id], addCollectionIds: [child.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await screen.findByRole("button", { name: "展开父片单" }));
  fireEvent.click(screen.getByRole("button", { name: "子片单" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(screen.getByRole("button", { name: "父片单 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" })); fireEvent.click(await screen.findByRole("button", { name: "删除片单" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: "子片单" })).not.toBeInTheDocument());
  expect(screen.queryByRole("option", { name: /说明/ })).not.toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole("button", { name: "移出片单" })).not.toBeInTheDocument());
  await waitFor(() => expect(JSON.parse(localStorage.getItem("mypikpak.collections.expanded:s") ?? "[]")).toEqual([]));
});

it("col_ux_delete_non_active_preserves_current_collection", async () => {
  const { port } = await setup();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(screen.getByRole("button", { name: "系列 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "删除片单" })); fireEvent.click(await screen.findByRole("button", { name: "删除片单" }));
  await waitFor(() => expect(screen.queryByRole("button", { name: /^系列$/ })).not.toBeInTheDocument());
  expect(screen.getByRole("option", { name: /说明/ })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "移出片单" })).toBeInTheDocument();
});

it("col_ux_selection_bar_is_floating_no_layout_shift", async () => {
  const { port } = await setup();
  const { container } = render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.click(await screen.findByRole("option", { name: /说明/ }));
  expect(container.querySelector('.mp-selection-bar[data-open="true"]')).toBeInTheDocument();
  expect(container.querySelector('.mp-collections-actions')).not.toBeInTheDocument();
});

it("col_ux_context_menu_offers_download_and_reveal", async () => {
  const { port } = await setup(); const download = vi.fn(); const reveal = vi.fn();
  render(<CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onOpenEntry={vi.fn()} onRevealEntry={reveal} onDownload={download} onShare={vi.fn()} trashPort={{ moveToTrash: vi.fn() }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.contextMenu(await screen.findByRole("option", { name: /说明/ }));
  const menu = await screen.findByRole("menu");
  for (const name of ["打开", "下载到 PC", "分享", "打开所在文件夹", "加入片单", "移出片单", "移到回收站"]) expect(within(menu).getByRole("menuitem", { name })).toBeInTheDocument();
  const selectionBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
  const actionNames = Array.from(selectionBar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  const menuNames = within(menu).getAllByRole("menuitem").map((item) => item.textContent?.trim());
  expect(menuNames).toEqual(expect.arrayContaining(actionNames));
  fireEvent.click(within(menu).getByRole("menuitem", { name: "打开所在文件夹" }));
  expect(reveal).toHaveBeenCalledWith(doc);
});

it("ux_04_r2_collections_multi_selection_actions_are_in_the_context_menu", async () => {
  const second = { ...doc, id: "doc-second", name: "第二个说明.pdf" };
  const byId = new Map([[doc.id, doc], [second.id, second]]);
  const fake = createSyntheticCollections(() => "account", (_account, id) => byId.get(id) ?? null);
  const collection = await fake.port.create({ expectedSessionId: "s", name: "片单" });
  await fake.port.setMemberships({ expectedSessionId: "s", entryIds: [doc.id, second.id], addCollectionIds: [collection.collectionId], removeCollectionIds: [] });
  render(<CollectionsPage port={fake.port} sessionId="s" drivePort={drivePort()} onDownload={vi.fn()} onShare={vi.fn()}
    trashPort={{ moveToTrash: vi.fn() }} onPublishFeedback={() => {}} />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "片单" }));
  await screen.findByRole("option", { name: /第二个说明/ });
  const rows = Array.from(document.querySelectorAll<HTMLElement>(".mp-work-poster-card[data-work-id]"));
  const first = rows[0]!;
  const secondRow = rows[1]!;
  expect(rows).toHaveLength(2);
  fireEvent.click(first);
  fireEvent.click(secondRow, { ctrlKey: true });
  const bar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
  fireEvent.contextMenu(secondRow);
  const menu = await screen.findByRole("menu", { name: "条目操作" });
  const actionNames = Array.from(bar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(expect.arrayContaining(actionNames));
});

it("col_ux_download_calls_transfer_port", async () => {
  const { port } = await setup();
  const enqueue = vi.fn().mockResolvedValue({
    acceptedTransferIds: ["collection-transfer"],
    snapshot: { sessionId: "s", revision: 1, tasks: [] },
    partialFailures: [],
  });
  const transfer = {
    getSnapshot: vi.fn().mockResolvedValue({ sessionId: "s", revision: 1, tasks: [] }),
    subscribe: vi.fn(() => () => {}),
    prepareDestination: vi.fn().mockResolvedValue({ destinationGrant: "grant", destinationLabel: "下载" }),
    enqueueDownload: enqueue,
  } as unknown as TransferPort;
  function Harness() {
    const activeSessionIdRef = useRef<string | null>("s");
    const [, setActivePage] = useState<AppRoute>("collections");
    const [, setContentRevision] = useState(0);
    const hub = useTransferHub({ sessionId: "s", activeSessionIdRef, transferPort: transfer, canDownload: true,
      canUpload: false, canListCloud: false, cloudSnapshot: null, askBeforeDownload: false, setActivePage, setContentRevision });
    return <CollectionsPage port={port} sessionId="s" drivePort={drivePort()} onDownload={hub.handleDownload} onPublishFeedback={() => {}} />;
  }
  render(<Harness />);
  fireEvent.click(await within(await screen.findByRole("tree", { name: "片单树" })).getByRole("button", { name: "演员" }));
  fireEvent.contextMenu(await screen.findByRole("option", { name: /说明/ }));
  fireEvent.click(within(await screen.findByRole("menu")).getByRole("menuitem", { name: "下载到 PC" }));
  await waitFor(() => expect(enqueue).toHaveBeenCalledWith(expect.objectContaining({ entryIds: [doc.id], expectedSessionId: "s", destinationGrant: "grant" })));
});

it("col_ux_reveal_media_and_folder_selects_in_parent", async () => {
  for (const detail of [videoDetail, { ...folder, locationPath: [rootCrumb], createdAt: null, folderStats: null }]) {
    const deps = opener(detail);
    openDriveEntry(deps, detail, undefined, true);
    await waitFor(() => expect(deps.setFilesNavigate).toHaveBeenCalledWith(expect.objectContaining({ path: detail.locationPath, selectEntryId: detail.id })));
    expect(deps.openMediaEntry).not.toHaveBeenCalled();
  }
});
