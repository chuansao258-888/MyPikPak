// @vitest-environment jsdom
// Lane CONS-hi (play history): CON-P-4, CON-P-5, CON-A-3, CON-S-1, CON-S-2, CON-R-4,
// CONS-R5, CONS-R10 from DESIGN.md §跨页一致性 (CONS-R1..R11).
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HistoryPage } from "../../src/features/history";
import type { HistoryEntry, HistoryPort } from "../../src/features/history";

afterEach(cleanup);

const fixedNow = () => new Date("2026-11-22T12:00:00Z");

function historyRows(count = 3): HistoryEntry[] {
  return Array.from({ length: count }, (_, index) => ({
    entryId: `h-${index + 1}`,
    eventId: `h-${index + 1}-ev`,
    name: `视频 ${index + 1}.mp4`,
    category: "video" as const,
    status: "resumable" as const,
    updatedAt: "2026-11-22T10:00:00Z",
    positionMs: 30_000,
    durationMs: 100_000,
  }));
}

function makeHistoryPort(overrides: Partial<HistoryPort> = {}): HistoryPort {
  return {
    list: vi.fn(async () => ({ entries: historyRows() })),
    issueClearToken: vi.fn(async ({ scope }) => ({
      token: "tok-1",
      affectedCount: scope.kind === "all" ? 3 : 1,
    })),
    clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    deleteEntries: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    ...overrides,
  };
}

async function mountHistory(overrides: Partial<HistoryPort> = {}, extra: { onPublishFeedback?: (m: string, i?: "check" | "alert") => void } = {}) {
  const port = makeHistoryPort(overrides);
  render(<HistoryPage sessionId="s" historyPort={port} now={fixedNow} onPublishFeedback={extra.onPublishFeedback} />);
  await waitFor(() => expect(document.querySelectorAll(".mp-history-row").length).toBe(3));
  return port;
}

const rowAt = (index: number): HTMLElement => {
  const row = document.querySelectorAll<HTMLElement>(".mp-history-row")[index];
  if (!row) throw new Error("history row missing: " + index);
  return row;
};

const selectedRowIds = () => Array
  .from(document.querySelectorAll<HTMLElement>(".mp-history-row[aria-selected='true']"))
  .map((row) => row.dataset.entryId);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

describe("CON-P-4 (CONS-R7) optimistic removal", () => {
  it("CON-P-4 bulk delete is optimistic and rolls back on failure", async () => {
    const gate = deferred<{ entries: []; historyClearEpoch: number }>();
    const deleteEntries = vi.fn(() => gate.promise);
    await mountHistory({ deleteEntries });

    fireEvent.click(rowAt(0));
    fireEvent.click(rowAt(1), { ctrlKey: true });
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!)
      .getByRole("button", { name: "删除记录" }));
    const dialog = await screen.findByRole("dialog", { name: "删除 2 条播放记录？" });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除记录" }));

    // Same frame as the confirm: the rows and the dialog are gone while the port hangs.
    expect(document.querySelectorAll(".mp-history-row")).toHaveLength(1);
    expect(document.querySelector("[data-entry-id='h-1']")).toBeNull();
    expect(document.querySelector("[data-entry-id='h-2']")).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();

    await act(async () => { gate.reject({ code: "storage_failed", retry: "manual" }); });
    await waitFor(() => expect(document.querySelectorAll(".mp-history-row")).toHaveLength(3));
    expect(screen.getByText("删除播放记录失败，请重试。")).toBeInTheDocument();
    expect(selectedRowIds()).toEqual(["h-1", "h-2"]);
    expect(deleteEntries).toHaveBeenCalledTimes(1);
  });

  it("CON-P-4 per-item clear is optimistic and rolls back on failure", async () => {
    // LC-34(a): one row uses the token-free deleteEntries path like the selected rows.
    const gate = deferred<{ entries: []; historyClearEpoch: number }>();
    const deleteEntries = vi.fn(() => gate.promise);
    await mountHistory({ deleteEntries });

    fireEvent.click(within(rowAt(0)).getByRole("button", { name: "删除记录 视频 1.mp4" }));
    const dialog = await screen.findByRole("dialog", { name: "删除 1 条播放记录？" });
    fireEvent.click(within(dialog).getByRole("button", { name: "删除记录" }));

    // UX-01: the row leaves before port.clear resolves.
    expect(document.querySelector("[data-entry-id='h-1']")).toBeNull();
    expect(document.querySelectorAll(".mp-history-row")).toHaveLength(2);

    await act(async () => { gate.reject({ code: "storage_failed", retry: "manual" }); });
    await waitFor(() => expect(document.querySelectorAll(".mp-history-row")).toHaveLength(3));
    expect(screen.getByText("删除播放记录失败，请重试。")).toBeInTheDocument();
  });
});

describe("CON-P-5 + CON-A-3 (CONS-R8) one verb 删除记录", () => {
  it("CON-P-5 row button, item dialog and toasts use 删除记录 with object/count", async () => {
    const feedback = vi.fn();
    await mountHistory({}, { onPublishFeedback: feedback });

    // CONS-R8: no 移除/清除 synonyms on the row entry point.
    expect(within(rowAt(0)).getByRole("button", { name: "删除记录 视频 1.mp4" })).toBeInTheDocument();
    expect(within(rowAt(0)).queryByRole("button", { name: /移除|清除/ })).toBeNull();

    fireEvent.click(within(rowAt(0)).getByRole("button", { name: "删除记录 视频 1.mp4" }));
    const itemDialog = await screen.findByRole("dialog", { name: "删除 1 条播放记录？" });
    expect(within(itemDialog).getByText("将删除「视频 1.mp4」的播放记录。此操作会同步删除 PikPak 播放历史，不影响云盘文件。")).toBeInTheDocument();
    expect(within(itemDialog).getByRole("button", { name: "删除记录" })).toBeInTheDocument();
    expect(within(itemDialog).queryByText("清除播放历史？")).toBeNull();
    // The close button must not repeat the verb (CONS-R8).
    expect(within(itemDialog).getByRole("button", { name: "取消" })).toBeInTheDocument();
    fireEvent.click(within(itemDialog).getByRole("button", { name: "删除记录" }));
    await waitFor(() => expect(feedback).toHaveBeenCalledWith("已删除 1 条记录", "check"));

    // Bulk path keeps the same verb + count wording (h-2, h-3 remain).
    fireEvent.click(rowAt(0));
    fireEvent.click(rowAt(1), { ctrlKey: true });
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!)
      .getByRole("button", { name: "删除记录" }));
    const bulkDialog = await screen.findByRole("dialog", { name: "删除 2 条播放记录？" });
    fireEvent.click(within(bulkDialog).getByRole("button", { name: "删除记录" }));
    await waitFor(() => expect(feedback).toHaveBeenCalledWith("已删除 2 条记录", "check"));
  });

  it("CON-A-3 bar, header and dialogs speak 删除记录; clear-all keeps its own scope wording", async () => {
    await mountHistory();
    fireEvent.click(rowAt(0));
    const titleRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    expect(within(titleRow).getByRole("button", { name: "删除记录" })).toBeInTheDocument();
    expect(within(titleRow).getByRole("button", { name: "清除播放历史" })).toBeInTheDocument();
    const bar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(within(bar).getByRole("button", { name: "删除记录" })).toBeInTheDocument();
    expect(within(bar).queryByRole("button", { name: /移除|清除/ })).toBeNull();

    // Page-level clear-all is a different scope: its own dialog wording stays.
    fireEvent.click(within(titleRow).getByRole("button", { name: "清除播放历史" }));
    const clearDialog = await screen.findByRole("dialog", { name: "清除播放历史？" });
    expect(within(clearDialog).getByText(/将清除全部 3 条播放记录/)).toBeInTheDocument();
    expect(within(clearDialog).getByRole("button", { name: "确认清除" })).toBeInTheDocument();
    fireEvent.click(within(clearDialog).getByRole("button", { name: "取消" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("CON-S-1 (CONS-R3) blank click / Esc clear", () => {
  it("CON-S-1 blank left-click clears the selection and Esc clears it too", async () => {
    await mountHistory();
    fireEvent.click(rowAt(0));
    fireEvent.click(rowAt(1), { ctrlKey: true });
    expect(selectedRowIds()).toEqual(["h-1", "h-2"]);

    const panel = document.querySelector<HTMLElement>(".mp-list-panel")!;
    fireEvent.pointerDown(panel, { button: 0 });
    fireEvent.pointerUp(panel, { button: 0 });
    fireEvent.click(panel, { button: 0 });
    await waitFor(() => expect(selectedRowIds()).toEqual([]));

    fireEvent.click(rowAt(0));
    expect(selectedRowIds()).toEqual(["h-1"]);
    fireEvent.keyDown(rowAt(0), { key: "Escape" });
    await waitFor(() => expect(selectedRowIds()).toEqual([]));
  });
});

describe("CON-S-2 / CON-R-4 (CONS-R4) row context menu", () => {
  it("CON-S-2 right-click on a selected row keeps the set and opens the bulk menu; Esc restores focus", async () => {
    await mountHistory();
    fireEvent.click(rowAt(0));
    fireEvent.click(rowAt(1), { ctrlKey: true });
    fireEvent.contextMenu(rowAt(0));

    const menu = await screen.findByRole("menu", { name: "播放历史条目操作" });
    expect(within(menu).getByRole("menuitem", { name: "删除记录" })).toBeInTheDocument();
    expect(selectedRowIds()).toEqual(["h-1", "h-2"]);

    fireEvent.keyDown(menu, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
    expect(rowAt(0)).toHaveFocus();
  });

  it("CON-R-4 right-click on an unselected row narrows the set to it; menu equals the bar items", async () => {
    await mountHistory();
    fireEvent.click(rowAt(0));
    fireEvent.click(rowAt(1), { ctrlKey: true });
    fireEvent.contextMenu(rowAt(2));

    await waitFor(() => expect(selectedRowIds()).toEqual(["h-3"]));
    const menu = await screen.findByRole("menu", { name: "播放历史条目操作" });
    // CONS-R4: menu items = the bar items, same names and order.
    const bar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    const barLabels = Array.from(bar.querySelectorAll("button"))
      .map((b) => b.getAttribute("aria-label") ?? b.textContent?.trim());
    const menuLabels = Array.from(menu.querySelectorAll("[role='menuitem']")).map((b) => b.textContent?.trim());
    expect(menuLabels).toEqual(barLabels);

    // CONS-R6: the menu action is the bar's action (same confirm).
    fireEvent.click(within(menu).getByRole("menuitem", { name: "删除记录" }));
    const dialog = await screen.findByRole("dialog", { name: "删除 1 条播放记录？" });
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  });
});

describe("CONS-R5 keyboard contract", () => {
  it("CONS-R5 Ctrl+A selects the 全选 set, Delete opens the bar's confirm, Esc clears", async () => {
    await mountHistory();

    // Ctrl+A must produce the exact id set of the 全选 button (CONS-R1).
    const titleRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    fireEvent.click(within(titleRow).getByRole("button", { name: "全选" }));
    const viaButton = selectedRowIds();
    expect(viaButton).toEqual(["h-1", "h-2", "h-3"]);
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!)
      .getByRole("button", { name: "取消全选" }));
    expect(selectedRowIds()).toEqual([]);
    fireEvent.keyDown(rowAt(0), { key: "a", ctrlKey: true });
    expect(selectedRowIds()).toEqual(viaButton);

    // Delete = the bar's 删除记录 contract: one confirm dialog for the selected set.
    fireEvent.keyDown(rowAt(1), { key: "Delete" });
    const dialog = await screen.findByRole("dialog", { name: "删除 3 条播放记录？" });
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    // Esc clears the selection.
    fireEvent.keyDown(rowAt(0), { key: "Escape" });
    await waitFor(() => expect(selectedRowIds()).toEqual([]));
  });
});

describe("CONS-R10 failure states", () => {
  it("CONS-R10 first-load failure shows the shared failure state with 重试", async () => {
    let first = true;
    const list = vi.fn(async () => {
      if (first) {
        first = false;
        throw { code: "storage_failed", retry: "manual" };
      }
      return { entries: historyRows() };
    });
    const port = makeHistoryPort({ list });
    render(<HistoryPage sessionId="s" historyPort={port} now={fixedNow} />);

    await screen.findByText("播放历史加载失败");
    expect(screen.getByText("无法读取播放历史，请重试。")).toBeInTheDocument();
    expect(document.querySelector(".mp-empty-region")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(document.querySelectorAll(".mp-history-row")).toHaveLength(3));
    expect(screen.queryByText("播放历史加载失败")).toBeNull();
  });

  it("CONS-R10 refresh failure with data shows the inline notice with 重试 and keeps rows", async () => {
    let failNext = false;
    const list = vi.fn(async () => {
      if (failNext) throw { code: "storage_failed", retry: "manual" };
      return { entries: historyRows() };
    });
    const port = makeHistoryPort({ list });
    render(<HistoryPage sessionId="s" historyPort={port} now={fixedNow} />);
    await waitFor(() => expect(document.querySelectorAll(".mp-history-row")).toHaveLength(3));

    failNext = true;
    fireEvent.click(screen.getByRole("button", { name: "刷新" }));
    await screen.findByText("无法读取播放历史，请重试。");
    expect(document.querySelectorAll(".mp-history-row")).toHaveLength(3);
    expect(screen.queryByText("播放历史加载失败")).toBeNull();

    failNext = false;
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(screen.queryByText("无法读取播放历史，请重试。")).toBeNull());
  });
});
