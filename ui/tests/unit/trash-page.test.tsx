import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashPort } from "../../src/features/trash";

it("uses the shared icon-only selection bar and keeps trash row actions accessible", async () => {
  const list: TrashPort["list"] = async () => ({
    items: [{ id: "a", name: "文档.pdf", kind: "file", category: "doc", sizeBytes: null, purgeAt: null,
      originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
    nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
  });
  const restore = vi.fn<NonNullable<TrashPort["restore"]>>().mockResolvedValue({
    status: "original_parent_missing", missingEntryIds: ["a"], originalPathLabel: "原文件夹",
  });
  render(<TrashPage sessionId="s" trashPort={{ list, restore, issueConfirmation: vi.fn(), deletePermanently: vi.fn() }}
    listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
  const rowElement = await screen.findByRole("option");
  const row = within(rowElement);
  expect(row.queryByText("可在回收站管理")).toBeNull();
  const more = row.getByRole("button", { name: "更多操作 文档.pdf" });
  expect(more).toBeVisible();
  fireEvent.click(more);
  expect(screen.getByRole("menuitem", { name: "删除" })).toBeVisible();
  fireEvent.keyDown(screen.getByRole("menu", { name: "回收站条目操作" }), { key: "Escape" });
  fireEvent.click(rowElement);
  const selectionBar = document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!;
  expect(selectionBar).toBeTruthy();
  expect(within(selectionBar).getByRole("button", { name: "恢复" })).toHaveTextContent("");
  expect(within(selectionBar).getByRole("button", { name: "永久删除" })).toHaveTextContent("");
  fireEvent.contextMenu(rowElement);
  const selectionMenu = await screen.findByRole("menu", { name: "回收站条目操作" });
  expect(within(selectionMenu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(
    expect.arrayContaining(Array.from(selectionBar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title)),
  );
  fireEvent.keyDown(selectionMenu, { key: "Escape" });
  fireEvent.click(row.getByRole("button", { name: /恢复/ }));
  expect(await screen.findByRole("button", { name: "重新选择位置" })).toBeVisible();
});

it("ux_04_r2_trash_multi_selection_actions_are_in_the_context_menu", async () => {
  const entry = (id: string, name: string) => ({ id, name, kind: "file" as const, category: "doc" as const,
    sizeBytes: null, purgeAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null });
  const list: TrashPort["list"] = async () => ({ items: [entry("a", "A.pdf"), entry("b", "B.pdf")], nextCursor: null, discoveredTotalCount: 2, scopeEpoch: 0 });
  render(<TrashPage sessionId="s" trashPort={{ list, restore: vi.fn().mockResolvedValue({ status: "restored", restoredEntryIds: ["a", "b"] }),
    issueConfirmation: vi.fn(), deletePermanently: vi.fn() }} onSessionChanged={vi.fn()} />);
  const [first, second] = await screen.findAllByRole("option");
  fireEvent.click(first!);
  fireEvent.click(second!, { ctrlKey: true });
  const bar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
  fireEvent.contextMenu(second!);
  const menu = await screen.findByRole("menu", { name: "回收站条目操作" });
  const actionNames = Array.from(bar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  expect(within(menu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(expect.arrayContaining(actionNames));
});

it("F8 a second trash result during the exit of the first stays open", async () => {
  const item = (id: string, name: string) => ({ id, name, kind: "file" as const, category: "doc" as const, sizeBytes: null, purgeAt: null,
    originalParentId: null, originalPathLabel: "根目录", retentionLabel: null });
  const rows = [item("a", "文档.pdf"), item("b", "清单.txt")];
  const list = vi.fn<TrashPort["list"]>(async () => ({
    items: [...rows], nextCursor: null, discoveredTotalCount: rows.length, scopeEpoch: 0,
  }));
  const issueConfirmation = vi.fn<NonNullable<TrashPort["issueConfirmation"]>>(async ({ scope }) =>
    ({ confirmationToken: "token", scope: scope as { kind: "delete_selected"; targetIds: string[] } }));
  const deletePermanently = vi.fn<NonNullable<TrashPort["deletePermanently"]>>(async () => {
    const [removed] = rows.splice(0, 1);
    return { results: [{ entryId: removed!.id, name: removed!.name, outcome: "failed" }], newScopeEpoch: 0, remainingTotalCount: rows.length };
  });
  render(<TrashPage sessionId="s" trashPort={{ list, issueConfirmation, deletePermanently }} onSessionChanged={vi.fn()} />);
  const bar = () => document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
  const notice = () => document.querySelector<HTMLElement>(".mp-batch-result");
  const deleteSelected = async (name: RegExp) => {
    fireEvent.click(await screen.findByRole("option", { name }));
    fireEvent.click(within(bar()).getByRole("button", { name: "永久删除" }));
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "永久删除" }));
  };
  await deleteSelected(/文档\.pdf/);
  await waitFor(() => expect(notice()).toHaveTextContent("失败 1 项文档.pdf"));
  await act(async () => { await Promise.resolve(); });
  const oldCard = notice()!;
  let rejectExit!: (reason?: unknown) => void;
  let resolveExit!: () => void;
  const finished = new Promise<void>((resolve, reject) => { resolveExit = resolve; rejectExit = reject; });
  const cancel = vi.fn(() => rejectExit(new Error("cancelled")));
  Object.defineProperty(oldCard, "animate", { value: vi.fn(() => ({ finished, cancel })) });
  fireEvent.click(within(oldCard).getByRole("button", { name: "关闭" }));
  await deleteSelected(/清单\.txt/);
  await waitFor(() => expect(notice()).toHaveTextContent("失败 1 项清单.txt"));
  const newCard = notice()!;
  expect(newCard).not.toBe(oldCard);
  expect(newCard).toBeVisible();
  expect(cancel).toHaveBeenCalledOnce();
  resolveExit();
  await act(async () => { await Promise.resolve(); });
  expect(notice()).toBe(newCard);
  expect(newCard).toHaveTextContent("失败 1 项清单.txt");
});
