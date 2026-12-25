import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SharesPage } from "../../src/features/shares";
import { detail, record, sharePort } from "./share-fixture";
import type { SharePort, ShareRecord } from "../../src/features/shares/state/types";

const rowB: ShareRecord = { ...record, id: "share-b", name: "行程计划.pdf", fileCount: 3, entryKind: "folder" };
const rowC: ShareRecord = { ...record, id: "share-c", name: "过期素材.zip", status: "expired" };
const records = [record, rowB, rowC];

const list = () => vi.fn().mockResolvedValue({ items: records, counts: null, nextCursor: null });
const renderPage = (overrides: Partial<SharePort> = {}) => {
  const publishFeedback = vi.fn();
  render(<SharesPage sessionId="session" port={sharePort({ list: list(), ...overrides })} contentRevision={0}
    onSessionChanged={vi.fn()} onPublishFeedback={publishFeedback} />);
  return publishFeedback;
};
const bodyRows = async () => (await screen.findAllByRole("row")).slice(1) as HTMLTableRowElement[];

it("SEL-A02 right-click on any cell is a row right-click (bulk menu keeps the set; unselected row narrows to one)", async () => {
  renderPage({ issueConfirmation: vi.fn(), revoke: vi.fn() });
  const rows = await bodyRows();
  fireEvent.click(rows[0]!);
  fireEvent.click(rows[1]!, { ctrlKey: true });
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();
  // A date cell of a selected row: the set survives and the bulk menu shows the bottom-bar actions.
  fireEvent.contextMenu(rows[1]!.cells[1]!);
  const menu = await screen.findByRole("menu", { name: "分享操作" });
  expect(within(menu).getByRole("menuitem", { name: /复制链接/ })).toBeInTheDocument();
  expect(within(menu).getByRole("menuitem", { name: /取消分享/ })).toBeInTheDocument();
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();
  // An unselected row collapses the selection to itself.
  fireEvent.contextMenu(rows[2]!.cells[5]!);
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
  // CONS-R5: Esc closes the menu and returns focus to the triggering row.
  fireEvent.keyDown(screen.getByRole("menu", { name: "分享操作" }), { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(document.activeElement).toBe(rows[2]);
  // Blank space right-click opens the page menu; RCM-4: it never changes the selection.
  fireEvent.contextMenu(document.querySelector(".mp-page-canvas")!);
  const blankMenu = await screen.findByRole("menu", { name: "分享空白处操作" });
  expect(within(blankMenu).getByRole("menuitem", { name: "刷新" })).toBeInTheDocument();
  expect(within(blankMenu).queryByRole("menuitem", { name: /取消分享/ })).toBeNull();
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
});

it("SEL-A03 Shift on the row badge extends the range exactly like Shift on the row body", async () => {
  renderPage();
  const rows = await bodyRows();
  // Badge path: click the row-1 badge, Shift+click the row-3 badge → the whole span.
  fireEvent.click(within(rows[0]!).getByRole("checkbox"));
  fireEvent.click(within(rows[2]!).getByRole("checkbox"), { shiftKey: true });
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
  fireEvent.keyDown(rows[0]!, { key: "Escape" });
  expect(screen.queryByLabelText(/已选/)).toBeNull();
  // Body path over the same two rows selects the same three ids (icon Shift == body Shift).
  fireEvent.click(rows[0]!);
  fireEvent.click(rows[2]!, { shiftKey: true });
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
});

it("SEL-A06 + CON-P-3 wording: one verb 取消分享 in the entry, dialog and feedback", async () => {
  const revoke = vi.fn().mockResolvedValue({ results: [{ entryId: record.id, name: record.name, outcome: "succeeded" }] });
  const publishFeedback = renderPage({ get: vi.fn().mockResolvedValue(detail), issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: [record.id] }), revoke });
  fireEvent.click(await screen.findByRole("button", { name: "更多操作 测试文件.mp4" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
  const dialog = await screen.findByRole("dialog", { name: "取消 1 个分享？" });
  expect(dialog.textContent).not.toMatch(/撤销/);
  expect(within(dialog).getByText("取消后原链接失效；源文件不受影响。")).toBeVisible();
  expect(within(dialog).getByRole("button", { name: "保留" })).toBeInTheDocument();
  fireEvent.click(within(dialog).getByRole("button", { name: "取消分享" }));
  await waitFor(() => expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已取消分享"));
});

it("CON-P-3 cancel is optimistic and rolls back on failure", async () => {
  let rejectRevoke!: (error: unknown) => void;
  const revoke = vi.fn().mockReturnValue(new Promise((_resolve, reject) => { rejectRevoke = reject; }));
  renderPage({ issueConfirmation: vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: [record.id] }), revoke });
  fireEvent.click(await screen.findByRole("button", { name: "更多操作 测试文件.mp4" }));
  fireEvent.click(await screen.findByRole("menuitem", { name: "取消分享" }));
  const dialog = await screen.findByRole("dialog", { name: "取消 1 个分享？" });
  fireEvent.click(within(dialog).getByRole("button", { name: "取消分享" }));
  // UX-01 (CONS-R7): the row is gone in the same frame, before the port answers.
  expect(revoke).toHaveBeenCalledTimes(1);
  expect(screen.getAllByRole("row")).toHaveLength(3); // header + the two untouched shares
  rejectRevoke({ code: "network_failed", retry: "none", messageKey: "share.mutation_failed" });
  await screen.findByText("分享操作未完成，请重试。");
  // Rollback: the row is back and still actionable.
  expect(screen.getAllByRole("row")).toHaveLength(4);
  expect(await screen.findByRole("button", { name: "更多操作 测试文件.mp4" })).toBeEnabled();
});

it("CON-R-1 rows are keyboard operable: focus, arrows, Space, Enter, Ctrl+A, Delete, Esc", async () => {
  const get = vi.fn().mockResolvedValue(detail);
  const issueConfirmation = vi.fn().mockResolvedValue({ confirmationToken: "t1", shareIds: records.map((r) => r.id) });
  renderPage({ get, issueConfirmation, revoke: vi.fn() });
  const rows = await bodyRows();
  for (const row of rows) {
    expect(row.getAttribute("tabindex")).toBe("0");
    expect(row.getAttribute("aria-selected")).toBe("false");
  }
  rows[0]!.focus();
  fireEvent.keyDown(rows[0]!, { key: "Enter" });
  const detailDialog = await screen.findByRole("dialog", { name: "分享详情" });
  fireEvent.click(within(detailDialog).getByRole("button", { name: "关闭" }));
  fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(rows[1]);
  fireEvent.keyDown(rows[1]!, { key: " " });
  expect(rows[1]!.getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(rows[1]!, { key: "Escape" });
  expect(rows[1]!.getAttribute("aria-selected")).toBe("false");
  fireEvent.keyDown(rows[1]!, { key: "a", ctrlKey: true });
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
  fireEvent.keyDown(rows[1]!, { key: "Delete" });
  expect(await screen.findByRole("dialog", { name: "取消 3 个分享？" })).toBeVisible();
});

it("CONS-R9 the page refresh control is the shared sm icon button", async () => {
  renderPage();
  await bodyRows();
  expect(screen.getByRole("button", { name: "刷新" }).className).toContain("mp-icon-button--sm");
});

it("CONS-R10 first-load failure without data shows the centred EmptyState with 重试", async () => {
  const failing = vi.fn().mockRejectedValue({ code: "network_failed", retry: "manual", messageKey: "share.load_failed" });
  renderPage({ list: failing });
  expect(await screen.findByRole("heading", { name: "无法读取分享列表" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  await waitFor(() => expect(failing).toHaveBeenCalledTimes(2));
});

it("CONS-R10 append failure keeps the rows and shows an inline notice with 重试", async () => {
  const onAppend = vi.fn().mockRejectedValue({ code: "network_failed", retry: "manual", messageKey: "share.append_failed" });
  const paging = vi.fn().mockImplementation(async ({ cursor }: { cursor: string | null }) =>
    cursor === null ? { items: [record], counts: null, nextCursor: "second" } : onAppend({ cursor }));
  renderPage({ list: paging });
  await screen.findByRole("button", { name: "加载更多分享" });
  fireEvent.click(screen.getByRole("button", { name: "加载更多分享" }));
  const notice = await screen.findByRole("alert");
  expect(within(notice).getByText("加载下一页失败，已保留当前条目。")).toBeVisible();
  fireEvent.click(within(notice).getByRole("button", { name: "重试" }));
  await waitFor(() => expect(onAppend).toHaveBeenCalledTimes(2));
  expect(screen.getAllByRole("row")).toHaveLength(2);
});
