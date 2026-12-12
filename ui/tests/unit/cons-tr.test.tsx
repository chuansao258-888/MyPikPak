// @vitest-environment jsdom
// CONS lane tr (transfers): one test per finding ID from the 2026-12-13 consistency
// reviews — SEL-A01/CONS-R1, CON-P-2/CONS-R7, CON-R-2 & CON-R-6/CONS-R5, CONS-R2, CONS-R5.
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TransfersPage } from "../../src/features/transfers";
import type { TransferEvent, TransferTask } from "../../src/features/transfers";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

const caption = (count: number) => document.querySelector(`.mp-selection-header [aria-label="已选 ${count} 项"]`);
const row = (name: string) => screen.getByRole("option", { name: new RegExp(name) });
const badge = (name: string) => screen.getByRole("checkbox", { name: new RegExp(`选择 ${name}`) });
const barDeleteButton = () => {
  const button = document.querySelector<HTMLElement>(".mp-selection-bar button");
  if (!button) throw new Error("selection bar delete button missing");
  return button;
};

function mountLive(...tasks: TransferTask[]) {
  const transferPort = port();
  let emit: ((event: TransferEvent) => void) | null = null;
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    emit = onEvent;
    onEvent({ kind: "snapshot", ...snapshot(0, ...tasks) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort}
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  return {
    transferPort,
    sendEvent: (event: TransferEvent) => { act(() => { emit!(event); }); },
  };
}

const running = { ...task("running"), transferId: "t-1", sourceEntryId: "e-1", name: "海岸日出.jpg" };
const paused = { ...task("paused"), transferId: "t-2", sourceEntryId: "e-2", name: "拍摄清单.pdf" };
const failed = {
  ...task("failed"), transferId: "t-3", sourceEntryId: "e-3", name: "配乐参考.zip",
  error: { code: "network_failed", messageKey: "transfer.source_failed", retry: "manual" as const },
};

it("SEL-A01 selection is one visible set: a completing task leaves 2 selected and the dialog lists 2", async () => {
  const { sendEvent } = mountLive(running, paused, failed);
  await screen.findByText("海岸日出.jpg");

  fireEvent.click(screen.getByRole("button", { name: "全选" }));
  expect(caption(3)).not.toBeNull();

  // The paused PDF resumes and completes — it leaves the 未完成 view.
  sendEvent({ kind: "delta", sessionId: "session-1", revision: 1,
    update: { type: "task", task: { ...running, state: "completed", completedAt: "2026-11-22T12:00:00Z" } } });

  // CONS-R1: count, badges, the 全选 state and the delete target all read the pruned set.
  expect(caption(2)).not.toBeNull();
  expect(document.querySelectorAll(".mp-task-row [role=checkbox][aria-checked=true]")).toHaveLength(2);
  expect(screen.getByRole("button", { name: "取消全选" })).toBeVisible();

  fireEvent.click(barDeleteButton());
  const items = Array.from(document.querySelectorAll(".mp-delete-item-name")).map((node) => node.textContent);
  expect(items).toHaveLength(2);
  expect(items).toContain("拍摄清单.pdf");
  expect(items).toContain("配乐参考.zip");
  expect(items).not.toContain("海岸日出.jpg");
});

it("CON-P-2 cancel is optimistic: the dialog closes and the row is removed in the same frame, failure rolls back with an in-page notice", async () => {
  const { transferPort } = mountLive(running);
  fireEvent.click(row("海岸日出"));
  const control = deferred<Awaited<ReturnType<typeof transferPort.controlTask>>>();
  vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
  vi.mocked(transferPort.getSnapshot).mockResolvedValue(snapshot(2, running));

  fireEvent.click(barDeleteButton());
  fireEvent.click(screen.getByRole("button", { name: "取消这项下载" }));

  // Same frame, before the port answers: dialog gone, row gone (UX-01).
  expect(document.querySelector("dialog.mp-delete-dialog")).toBeNull();
  expect(document.querySelector('[data-task-id="t-1"]')).toBeNull();

  await act(async () => { control.reject({ code: "network_failed", messageKey: "transfer.source_failed", retry: "manual" }); });
  // Rollback: the row is back and the page shows an in-page error with 重试 (CONS-R10 shape).
  expect(document.querySelector('[data-task-id="t-1"]')).not.toBeNull();
  const notice = screen.getByRole("alert");
  expect(notice).toHaveTextContent("读取云端文件失败");
  expect(within(notice).getByRole("button", { name: "重试" })).toBeVisible();
});

it("CON-P-2 remove-records is optimistic and the authoritative snapshot settles it", async () => {
  const done = { ...task("completed"), transferId: "c-1", sourceEntryId: "e-c", name: "旧下载.zip", completedAt: "2026-11-21T10:00:00Z" };
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, done) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} initialFilter="completed"
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  fireEvent.click(row("旧下载"));
  const removal = deferred<Awaited<ReturnType<typeof transferPort.removeRecords>>>();
  vi.mocked(transferPort.removeRecords).mockReturnValue(removal.promise);

  fireEvent.click(barDeleteButton());
  fireEvent.click(screen.getByRole("button", { name: "仅移除记录" }));
  // Same frame: no dialog left open waiting on the backend (old CON-P-2 failure).
  expect(document.querySelector("dialog.mp-delete-dialog")).toBeNull();
  expect(document.querySelector('[data-task-id="c-1"]')).toBeNull();

  await act(async () => { removal.resolve({ snapshot: snapshot(1), missingLocalFileNames: [], failedFileDeletes: [] }); });
  expect(document.querySelector('[data-task-id="c-1"]')).toBeNull();
});

it("CON-P-2 mixed delete is optimistic for both subsets and re-reads the snapshot once on failure", async () => {
  const { transferPort } = mountLive(running, paused);
  fireEvent.click(row("海岸日出"));
  fireEvent.click(row("拍摄清单"), { ctrlKey: true });
  const control = deferred<Awaited<ReturnType<typeof transferPort.controlTask>>>();
  const remove = deferred<Awaited<ReturnType<typeof transferPort.removeRecords>>>();
  vi.mocked(transferPort.controlTask).mockReturnValue(control.promise);
  vi.mocked(transferPort.removeRecords).mockReturnValue(remove.promise);
  vi.mocked(transferPort.getSnapshot).mockResolvedValue(snapshot(2, paused));

  fireEvent.click(barDeleteButton());
  fireEvent.click(screen.getByRole("button", { name: "仅移除记录" }));
  // Mixed rows both hide in the same frame.
  expect(document.querySelector('[data-task-id="t-1"]')).toBeNull();
  expect(document.querySelector('[data-task-id="t-2"]')).toBeNull();

  await act(async () => { control.resolve({ snapshot: snapshot(1, paused), skippedCount: 0 }); });
  await act(async () => { remove.reject({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" }); });
  // Rollback + page notice with retry; removeRecords ran after cancel settled.
  expect(document.querySelector('[data-task-id="t-2"]')).not.toBeNull();
  expect(screen.getByRole("button", { name: "重试" })).toBeVisible();
  expect(transferPort.removeRecords).toHaveBeenCalledOnce();
});

it("CON-R-2 Escape closes the transfer menus and returns focus to the triggering row", async () => {
  mountLive(running, paused);
  const target = row("海岸日出");
  fireEvent.contextMenu(target);
  const menu = await screen.findByRole("menu");
  fireEvent.keyDown(menu, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(document.activeElement).toBe(target);

  // The 更多 button menu returns focus to its anchor button.
  const more = Array.from(target.querySelectorAll<HTMLButtonElement>("button"))
    .find((button) => /更多操作/.test(button.getAttribute("aria-label") ?? ""))!;
  fireEvent.click(more);
  const rowMenu = await screen.findByRole("menu");
  fireEvent.keyDown(rowMenu, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(document.activeElement).toBe(more);
});

it("CON-R-6 the selection bar follows the list in DOM order, after the filter chips", async () => {
  mountLive(running, paused);
  fireEvent.click(row("海岸日出"));
  const list = document.querySelector(".mp-task-list")!;
  const bar = document.querySelector(".mp-selection-bar")!;
  const chips = document.querySelector(".mp-transfers-filter-row")!;
  // Tab from the list reaches the bar at the end, not a jump back to the header chips.
  expect(list.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(chips.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("CONS-R2 transfers have no range: badge Shift equals a plain badge click and body Shift equals a plain body click", async () => {
  // Badge path: Shift+badge toggles exactly like a plain badge click.
  mountLive(running, paused, failed);
  fireEvent.click(row("海岸日出"));
  fireEvent.click(badge("配乐参考"), { shiftKey: true });
  const withShift = Array.from(document.querySelectorAll(".mp-task-row [role=checkbox][aria-checked=true]"))
    .map((node) => node.getAttribute("data-entry-id") ?? node.closest("[data-task-id]")?.getAttribute("data-task-id"));
  cleanup();

  mountLive(running, paused, failed);
  fireEvent.click(row("海岸日出"));
  fireEvent.click(badge("配乐参考"));
  const withoutShift = Array.from(document.querySelectorAll(".mp-task-row [role=checkbox][aria-checked=true]"))
    .map((node) => node.getAttribute("data-entry-id") ?? node.closest("[data-task-id]")?.getAttribute("data-task-id"));
  expect(withShift).toEqual(withoutShift);
  expect(caption(2)).not.toBeNull();
  cleanup();

  // Body path: Shift+click singles exactly like a plain click (never a range of 3).
  mountLive(running, paused, failed);
  fireEvent.click(row("海岸日出"));
  fireEvent.click(row("配乐参考"), { shiftKey: true });
  expect(caption(1)).not.toBeNull();
  cleanup();

  mountLive(running, paused, failed);
  fireEvent.click(row("海岸日出"));
  fireEvent.click(row("配乐参考"));
  expect(caption(1)).not.toBeNull();
});

it("CONS-R5 Ctrl+A matches the 全选 button, Delete runs the same removal as the bar, Esc and blank click clear", async () => {
  mountLive(running, paused, failed);

  // CONS-R5: Ctrl+A selects all visible — the same id set the 全选 button uses (CONS-R1).
  row("海岸日出").focus();
  fireEvent.keyDown(document.activeElement!, { key: "a", ctrlKey: true });
  expect(caption(3)).not.toBeNull();

  // Delete = the page's primary removal, the same requestDelete the bottom bar calls (CONS-R6).
  fireEvent.keyDown(document.activeElement!, { key: "Delete" });
  const dialog = await screen.findByRole("dialog");
  expect(dialog).toHaveTextContent("删除所选任务");
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  // Escape on the list clears the selection (CONS-R3); rows remain.
  row("拍摄清单").focus();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(document.querySelectorAll(".mp-task-row [role=checkbox][aria-checked=true]")).toHaveLength(0);

  // Blank-area left click clears (CONS-R3).
  fireEvent.click(row("拍摄清单"), { ctrlKey: true });
  fireEvent.click(row("配乐参考"), { ctrlKey: true });
  expect(caption(2)).not.toBeNull();
  const page = document.querySelector(".mp-transfers-page")!;
  fireEvent.pointerDown(page, { button: 0, clientX: 5, clientY: 5 });
  fireEvent.pointerUp(page, { button: 0, clientX: 5, clientY: 5 });
  fireEvent.click(page, { button: 0, clientX: 5, clientY: 5 });
  expect(document.querySelectorAll(".mp-task-row [role=checkbox][aria-checked=true]")).toHaveLength(0);
});

it("CONS-R7 while a bulk removal is in flight its rows are not selectable targets and a repeat confirm never re-fires", async () => {
  const { transferPort } = mountLive(paused, failed);
  fireEvent.click(row("拍摄清单"), { ctrlKey: true });
  fireEvent.click(row("配乐参考"), { ctrlKey: true });
  const remove = deferred<Awaited<ReturnType<typeof transferPort.removeRecords>>>();
  vi.mocked(transferPort.removeRecords).mockReturnValue(remove.promise);

  fireEvent.click(barDeleteButton());
  const confirm = screen.getByRole("button", { name: "仅移除记录" });
  fireEvent.click(confirm);
  fireEvent.click(confirm);
  // In flight: the hidden rows are no longer selection targets.
  expect(document.querySelector('[data-task-id="t-2"]')).toBeNull();
  await act(async () => { remove.resolve({ snapshot: snapshot(1, running), missingLocalFileNames: [], failedFileDeletes: [] }); });
  // CONS-R7: a repeat confirm click while in flight fires the command exactly once.
  expect(transferPort.removeRecords).toHaveBeenCalledOnce();
  expect(document.querySelector('[data-task-id="t-2"]')).toBeNull();
});
