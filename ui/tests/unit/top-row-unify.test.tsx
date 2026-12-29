// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi, type Mock } from "vitest";
import { FilesPage } from "../../src/features/files";
import { TrashPage } from "../../src/features/trash";
import { SharesPage } from "../../src/features/shares";
import { TransferSegments, TransfersPage } from "../../src/features/transfers";
import { HistoryPage } from "../../src/features/history";
import { selectInList } from "../../src/components/selection/listSelection";
import { HISTORY_DELETE_MAX_ENTRIES } from "../../src/features/history/hooks/useHistory";
import type { HistoryEntry, HistoryPort } from "../../src/features/history";
import { record, sharePort } from "./share-fixture";
import { port as transferPort, snapshot as transferSnapshot, task as transferTask } from "./transfer-fixture";

afterEach(cleanup);

/** TOP-R1: the selection summary is the last element of the title row (rightmost). */
function expectSelectionSummaryLast() {
  const summary = document.querySelector<HTMLElement>(".mp-selection-header");
  expect(summary, "selection summary present").not.toBeNull();
  const row = summary!.closest(".mp-content-title-row, .mp-content-title-row--pinned");
  expect(row, "summary sits in the title row").not.toBeNull();
  let node: Element | null = summary;
  while (node && node !== row) {
    expect(node.nextElementSibling, "nothing may follow the summary in the title row").toBeNull();
    node = node.parentElement;
  }
}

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
    issueClearToken: vi.fn(async () => ({ token: "tok-1", affectedCount: 3 })),
    clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    deleteEntries: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    ...overrides,
  };
}

async function mountHistory(overrides: Partial<HistoryPort> = {}, props: { onPublishFeedback?: Mock; onPlayEntry?: Mock } = {}) {
  const port = makeHistoryPort(overrides);
  render(<HistoryPage sessionId="s" historyPort={port} now={fixedNow}
    onPublishFeedback={props.onPublishFeedback} onPlayEntry={props.onPlayEntry} />);
  await waitFor(() => expect(document.querySelectorAll(".mp-history-row").length).toBeGreaterThan(0));
  return port;
}

const historyRowAt = (index: number): HTMLElement => {
  const row = document.querySelectorAll<HTMLElement>(".mp-history-row")[index];
  if (!row) throw new Error("history row missing: " + index);
  return row;
};

describe("TOP-R1 summary last in the title row", () => {
  it("top_r1_selection_summary_is_last_in_title_row", async () => {
    // Files.
    render(<FilesPage sessionId="s1" rootResetSignal={0} onSessionChanged={vi.fn()}
      drivePort={{ listDirectory: vi.fn(async () => ({
        items: [{ id: "f1", name: "报告.docx", kind: "file" as const, category: "doc" as const,
          sizeBytes: 10, modifiedAt: null, starred: false }],
        nextCursor: null,
      })) } as never} />);
    fireEvent.click(await screen.findByRole("option", { name: /报告.docx/ }));
    expectSelectionSummaryLast();
    cleanup();

    // Trash.
    const trashPort = {
      list: vi.fn(async () => ({
        items: [{ id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const, sizeBytes: 10,
          purgeAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
        nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
      })),
      restore: vi.fn(), issueConfirmation: vi.fn(), deletePermanently: vi.fn(), empty: vi.fn(),
    };
    render(<TrashPage sessionId="s" trashPort={trashPort as never} listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("option", { name: /旧项目/ }));
    expectSelectionSummaryLast();
    cleanup();

    // Shares.
    render(<SharesPage sessionId="s" port={sharePort({ list: vi.fn(async () => ({ items: [record], counts: null, nextCursor: null })) })}
      contentRevision={0} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: `选择 ${record.name}` }));
    expectSelectionSummaryLast();
    cleanup();

    // Transfers.
    const source = transferPort();
    vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...transferSnapshot(0, transferTask()) });
      return vi.fn();
    });
    render(<TransfersPage sessionId="session-1" transferPort={source} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("option"));
    expectSelectionSummaryLast();
    cleanup();

    // History.
    await mountHistory();
    fireEvent.click(historyRowAt(0));
    expectSelectionSummaryLast();
  });
});

describe("TOP-R2b: selecting never removes a page-level button", () => {
  /** Button names per `.mp-header-actions` group in the title row, left to right. */
  function actionGroups(): string[][] {
    return Array.from(document.querySelectorAll<HTMLElement>(".mp-content-title-row .mp-header-actions"))
      .map((group) => Array.from(group.querySelectorAll("button")).map((b) => (b.textContent ?? "").trim()));
  }

  it("top_r2_page_actions_stay_when_selected", async () => {
    // Trash: 清空回收站 is the page-level group; 恢复/永久删除 are appended after it.
    const trashPort = {
      list: vi.fn(async () => ({
        items: [{ id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const, sizeBytes: 10,
          purgeAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
        nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
      })),
      restore: vi.fn(), issueConfirmation: vi.fn(), deletePermanently: vi.fn(), empty: vi.fn(),
    };
    render(<TrashPage sessionId="s" trashPort={trashPort as never} listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
    const trashBefore = actionGroups();
    expect(trashBefore).toEqual([["清空回收站"]]);
    fireEvent.click(await screen.findByRole("option", { name: /旧项目/ }));
    expect(actionGroups()[0]).toEqual(trashBefore[0]);
    expect(actionGroups()[1]).toEqual(["恢复", "永久删除"]);
    expectSelectionSummaryLast();
    cleanup();

    // Transfers download queue: 全选/全部暂停/全部开始 stay; bulk delete lives in the selection bar.
    const dlSource = transferPort();
    vi.mocked(dlSource.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...transferSnapshot(0, transferTask()) });
      return vi.fn();
    });
    render(<TransfersPage sessionId="session-1" transferPort={dlSource} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
    const dlBefore = actionGroups();
    expect(dlBefore).toEqual([["全选", "全部暂停", "全部开始"]]);
    fireEvent.click(await screen.findByRole("option"));
    const dlAfter = actionGroups();
    expect(dlAfter).toEqual([["取消全选", "全部暂停", "全部开始"]]); // the toggle renames, never disappears
    const dlBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(within(dlBar).getByRole("button", { name: "删除" })).toBeTruthy();
    expectSelectionSummaryLast();
    cleanup();

    // Transfers upload queue: same page-level set; removal lives in the selection bar.
    const upSource = transferPort();
    vi.mocked(upSource.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...transferSnapshot(0, { ...transferTask("running"), queueKind: "upload" }) });
      return vi.fn();
    });
    render(<TransfersPage sessionId="session-1" queueKind="upload" canUpload transferPort={upSource}
      segments={<TransferSegments segments={["download", "upload"]} value="upload" onChange={vi.fn()} />} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
    expect(actionGroups()).toEqual([["全选", "全部暂停", "全部开始"]]);
    expect(document.querySelector(".mp-transfer-scope")).toBeTruthy();
    fireEvent.click(await screen.findByRole("option"));
    const upAfter = actionGroups();
    expect(upAfter).toEqual([["取消全选", "全部暂停", "全部开始"]]);
    const upBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(within(upBar).getByRole("button", { name: "移除任务" })).toBeTruthy();
    expect(document.querySelector(".mp-transfer-scope")).toBeTruthy();
    expectSelectionSummaryLast();
    cleanup();

    // History: 清除播放历史 stays; 删除记录 is appended.
    await mountHistory();
    const historyBefore = actionGroups();
    expect(historyBefore).toEqual([["清除播放历史"]]);
    fireEvent.click(historyRowAt(0));
    expect(actionGroups()[0]).toEqual(historyBefore[0]);
    expect(actionGroups()[1]).toEqual(["删除记录"]);
    expectSelectionSummaryLast();
    cleanup();

    // Shares: no page-level header buttons; the selection actions only append and the
    // refresh tool (the page-level control) stays available in both states.
    render(<SharesPage sessionId="s" port={sharePort({ list: vi.fn(async () => ({ items: [record], counts: null, nextCursor: null })) })}
      contentRevision={0} onSessionChanged={vi.fn()} />);
    expect(screen.getByRole("button", { name: "刷新" })).toBeTruthy();
    expect(actionGroups()).toEqual([]);
    fireEvent.click(await screen.findByRole("checkbox", { name: `选择 ${record.name}` }));
    expect(screen.getByRole("button", { name: "刷新" })).toBeTruthy();
    expect(actionGroups()).toEqual([["复制链接", "取消分享"]]);
    expectSelectionSummaryLast();
  });
});

describe("TOP-R2/R3 few-action pages: title buttons + capsule", () => {
  it("top_r2_few_action_pages_show_top_buttons_and_capsule", async () => {
    // TOP-R2b: selection actions are appended after 清空回收站; capsule mirrors the top buttons.
    const trashPort = {
      list: vi.fn(async () => ({
        items: [{ id: "t1", name: "旧项目.zip", kind: "file" as const, category: "archive" as const, sizeBytes: 10,
          purgeAt: null, originalParentId: null, originalPathLabel: "根目录", retentionLabel: null }],
        nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 0,
      })),
      restore: vi.fn(), issueConfirmation: vi.fn(), deletePermanently: vi.fn(), empty: vi.fn(),
    };
    render(<TrashPage sessionId="s" trashPort={trashPort as never} listFolders={vi.fn()} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("option", { name: /旧项目/ }));
    const trashRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    expect(within(trashRow).getByRole("button", { name: "恢复" })).toHaveClass("mp-header-action");
    expect(within(trashRow).getByRole("button", { name: "永久删除" })).toHaveClass("mp-btn--danger-tone");
    expect(within(trashRow).getByRole("button", { name: "清空回收站" })).toBeTruthy(); // TOP-R2b: stays visible
    const trashBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(trashBar).toBeTruthy();
    for (const label of ["恢复", "永久删除"]) {
      expect((within(trashRow).getByRole("button", { name: label }) as HTMLButtonElement).disabled)
        .toBe((within(trashBar).getByRole("button", { name: label }) as HTMLButtonElement).disabled);
    }
    cleanup();

    // Shares: without get/revoke ports both actions are disabled top and capsule alike.
    render(<SharesPage sessionId="s" port={sharePort({ list: vi.fn(async () => ({ items: [record], counts: null, nextCursor: null })) })}
      contentRevision={0} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: `选择 ${record.name}` }));
    const shareRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    expect(within(shareRow).getByRole("button", { name: "复制链接" })).toBeDisabled();
    expect(within(shareRow).getByRole("button", { name: "取消分享" })).toBeDisabled();
    const shareBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(within(shareBar).getByRole("button", { name: "复制链接" })).toBeDisabled();
    expect(within(shareBar).getByRole("button", { name: "取消分享" })).toBeDisabled();
    cleanup();

    // Transfers: TOP-R2b keeps the page actions top; bulk delete lives in the selection
    // bar; no summary capsule in the filter row (TRF-UI-02 dropped).
    const source = transferPort();
    vi.mocked(source.subscribe).mockImplementation(({ onEvent }) => {
      onEvent({ kind: "snapshot", ...transferSnapshot(0, transferTask()) });
      return vi.fn();
    });
    render(<TransfersPage sessionId="session-1" transferPort={source} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("option"));
    const transferRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    expect(within(transferRow).getByRole("button", { name: "取消全选" })).toBeTruthy();
    expect(within(transferRow).getByRole("button", { name: "全部暂停" })).toBeTruthy();
    expect(document.querySelector(".mp-transfers-filter-row .mp-selection-header")).toBeNull();
    const transferBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    const barDelete = within(transferBar).getByRole("button", { name: "删除" });
    expect(barDelete).toBeTruthy();
    expect(within(transferBar).getAllByRole("button", { name: /删除/ })).toHaveLength(1);
    expect(within(transferRow).queryByRole("button", { name: /^删除$/ })).toBeNull();
    cleanup();

    // History: TOP-R2b — 删除记录 is appended after 清除播放历史; capsule present; ⊖ keeps both.
    await mountHistory();
    fireEvent.click(historyRowAt(0));
    const historyRow = document.querySelector<HTMLElement>(".mp-content-title-row")!;
    expect(within(historyRow).getByRole("button", { name: /删除记录/ })).toHaveClass("mp-header-action");
    expect(within(historyRow).getByRole("button", { name: "清除播放历史" })).toBeTruthy();
    const historyBar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
    expect(within(historyBar).getByRole("button", { name: "删除记录" })).toBeTruthy();
    fireEvent.click(within(historyRow).getByRole("button", { name: "取消选择" }));
    // TOP-R1/R6: after refresh (the only tool), the unselected page action is a shared
    // header button labelled 清除播放历史 with no ellipsis.
    const clearButton = within(historyRow).getByRole("button", { name: "清除播放历史" });
    expect(clearButton).toHaveClass("mp-header-action");
    expect(clearButton.textContent).toBe("清除播放历史");
    const tools = historyRow.querySelector<HTMLElement>(".mp-page-header-trailing")!;
    expect(tools.textContent).toBe(""); // refresh is icon-only and sits before the action slot
    expect(tools.compareDocumentPosition(clearButton) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });
});

describe("TOP-PR-6 guard: few-action title rows use the shared component", () => {
  it("top_r2_header_actions_use_shared_component", async () => {
    // Source: every one of the four pages imports the shared button (L-09 facade).
    const fs = await import("node:fs");
    const path = await import("node:path");
    const srcRoot = path.resolve(__dirname, "../../src/features");
    for (const file of [
      "trash/TrashPage.tsx", "shares/SharesPage.tsx", "transfers/TransfersPage.tsx", "history/HistoryPage.tsx",
    ]) {
      const source = fs.readFileSync(path.join(srcRoot, file), "utf8");
      expect(source, file).toContain("HeaderActionButton");
    }

    // DOM: every labelled button inside the trailing header group carries .mp-header-action.
    await mountHistory();
    fireEvent.click(historyRowAt(0));
    const end = document.querySelector<HTMLElement>(".mp-header-end")!;
    for (const button of Array.from(end.querySelectorAll("button"))) {
      if (button.closest(".mp-selection-header")) continue; // the ⊖ clear button is icon-only
      expect(button.classList.contains("mp-header-action"), button.textContent ?? "icon button").toBe(true);
    }
    cleanup();

    render(<SharesPage sessionId="s" port={sharePort({ list: vi.fn(async () => ({ items: [record], counts: null, nextCursor: null })) })}
      contentRevision={0} onSessionChanged={vi.fn()} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: `选择 ${record.name}` }));
    const shareEnd = document.querySelector<HTMLElement>(".mp-header-end")!;
    expect(within(shareEnd).getAllByRole("button", { name: /复制链接|取消分享/ })
      .every((button) => button.classList.contains("mp-header-action"))).toBe(true);
  });
});

describe("TOP-R5 history selection model", () => {
  it("top_r5_history_selection_model", async () => {
    await mountHistory();
    fireEvent.click(historyRowAt(0));
    expect(historyRowAt(0)).toHaveAttribute("aria-selected", "true");
    expect(within(document.querySelector<HTMLElement>(".mp-selection-header")!).getByLabelText("已选 1 项")).toBeTruthy();

    fireEvent.click(historyRowAt(1), { ctrlKey: true });
    expect(historyRowAt(1)).toHaveAttribute("aria-selected", "true");
    expect(within(document.querySelector<HTMLElement>(".mp-selection-header")!).getByLabelText("已选 2 项")).toBeTruthy();

    // Ctrl again removes only that row.
    fireEvent.click(historyRowAt(1), { ctrlKey: true });
    expect(historyRowAt(1)).toHaveAttribute("aria-selected", "false");

    // Shift extends from the current anchor (row 1 → row 2, replacing the set — BRW-B14 parity).
    fireEvent.click(historyRowAt(2), { shiftKey: true });
    expect(within(document.querySelector<HTMLElement>(".mp-selection-header")!).getByLabelText("已选 2 项")).toBeTruthy();
    expect(historyRowAt(1)).toHaveAttribute("aria-selected", "true");
    expect(historyRowAt(2)).toHaveAttribute("aria-selected", "true");
    expect(historyRowAt(0)).toHaveAttribute("aria-selected", "false");

    // Esc clears; unavailable rows select like any other row.
    fireEvent.keyDown(historyRowAt(2), { key: "Escape" });
    expect(document.querySelector(".mp-selection-header")).toBeNull();
    cleanup();

    await mountHistory({
      list: vi.fn(async (): Promise<{ entries: HistoryEntry[] }> => ({
        entries: [{
          entryId: "gone", eventId: "gone-ev", name: "已失效.mp4", category: "video",
          status: "unavailable", updatedAt: "2026-11-22T10:00:00Z", positionMs: 1, durationMs: 100,
        }],
      })),
    });
    fireEvent.click(historyRowAt(0));
    expect(historyRowAt(0)).toHaveAttribute("aria-selected", "true");

    // The shared model behaves the same as the page wiring (range without Ctrl replaces).
    const ids = ["a", "b", "c"];
    let sel = selectInList(ids, { selectedIds: [], anchorId: null }, "a", false);
    sel = selectInList(ids, sel, "c", { additive: true, range: false });
    sel = selectInList(ids, sel, "b", { additive: false, range: true });
    expect(sel.selectedIds).toEqual(["b", "c"]);
  });

  it("top_r5_history_enter_resumes_and_inline_buttons_do_not_select", async () => {
    const play = vi.fn();
    await mountHistory({}, { onPlayEntry: play });
    const row = historyRowAt(0);
    fireEvent.keyDown(row, { key: "Enter" });
    expect(play).toHaveBeenCalledTimes(1);
    expect(play.mock.calls[0]![0]).toMatchObject({ entryId: "h-1" });
    expect(document.querySelector(".mp-selection-header")).toBeNull();

    fireEvent.dblClick(row);
    expect(play).toHaveBeenCalledTimes(2);

    // Row actions keep the selection untouched (TOP-PR-13).
    fireEvent.click(within(row).getByRole("button", { name: "继续播放" }));
    expect(play).toHaveBeenCalledTimes(3);
    expect(document.querySelector(".mp-selection-header")).toBeNull();
    // CON-P-5 (CONS-R8): the row removal verb is 删除记录.
    fireEvent.click(within(row).getByRole("button", { name: /删除记录/ }));
    expect(document.querySelector(".mp-selection-header")).toBeNull();
    fireEvent.click(await screen.findByRole("button", { name: "取消" }));
    // Keyboard arrows move focus across rows.
    historyRowAt(0).focus();
    fireEvent.keyDown(historyRowAt(0), { key: "ArrowDown" });
    expect(historyRowAt(1)).toHaveFocus();
  });
});

describe("TOP-R7 history delete flow", () => {
  it("top_r7_history_delete_flow", async () => {
    const feedback = vi.fn();
    const deleteEntries = vi.fn(async () => ({ entries: [], historyClearEpoch: 2 }));
    const issueClearToken = vi.fn();
    await mountHistory({ deleteEntries, issueClearToken }, { onPublishFeedback: feedback });

    fireEvent.click(historyRowAt(0));
    fireEvent.click(historyRowAt(1), { ctrlKey: true });
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: /删除记录/ }));

    const dialog = await screen.findByRole("dialog", { name: "删除 2 条播放记录？" });
    expect(dialog).toHaveTextContent("只删除记录，不会删除文件。");
    // TOP-PR-7: the confirm is token-free.
    expect(issueClearToken).not.toHaveBeenCalled();
    // CONS-R8 (CON-A-3): the confirm repeats the verb 删除记录.
    fireEvent.click(within(dialog).getByRole("button", { name: "删除记录" }));

    await waitFor(() => expect(deleteEntries).toHaveBeenCalledWith(
      { entryIds: ["h-1", "h-2"], expectedSessionId: "s" }));
    await waitFor(() => expect(screen.queryByText("视频 1.mp4")).toBeNull());
    expect(screen.queryByText("视频 2.mp4")).toBeNull();
    expect(screen.getByText("视频 3.mp4")).toBeTruthy();
    expect(document.querySelector(".mp-selection-header")).toBeNull();
    expect(feedback).toHaveBeenCalledWith("已删除 2 条记录", "check");

    // CON-P-4 (UX-01/CONS-R7, supersedes TOP-PR-5 refresh-wins): a storage_failed
    // rollback restores the rows and the selection, shows the notice, then revalidates.
    cleanup();
    const failing = vi.fn().mockRejectedValue({ code: "storage_failed", retry: "manual" });
    const port = await mountHistory({ deleteEntries: failing });
    fireEvent.click(historyRowAt(0));
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: /删除记录/ }));
    const confirm2 = await screen.findByRole("dialog");
    fireEvent.click(within(confirm2).getByRole("button", { name: "删除记录" }));
    await waitFor(() => expect(screen.getByText("删除播放记录失败，请重试。")).toBeTruthy());
    expect(screen.queryByText("视频 1.mp4")).toBeTruthy();
    expect(within(document.querySelector<HTMLElement>(".mp-selection-header")!).getByLabelText("已选 1 项")).toBeTruthy();
    await waitFor(() => expect((port.list as Mock).mock.calls.length).toBeGreaterThan(1));

    // Validation failure (before any batch): the selection is kept.
    cleanup();
    const rejected = vi.fn().mockRejectedValue({ code: "invalid_input", retry: "none" });
    await mountHistory({ deleteEntries: rejected });
    fireEvent.click(historyRowAt(0));
    fireEvent.click(within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: /删除记录/ }));
    const confirm3 = await screen.findByRole("dialog");
    fireEvent.click(within(confirm3).getByRole("button", { name: "删除记录" }));
    await waitFor(() => expect(screen.getByText("删除播放记录失败，请重试。")).toBeTruthy());
    expect(within(document.querySelector<HTMLElement>(".mp-selection-header")!).getByLabelText("已选 1 项")).toBeTruthy();
  });

  it("top_r7_history_delete_caps_selection_at_5000", async () => {
    const big: HistoryEntry[] = Array.from({ length: HISTORY_DELETE_MAX_ENTRIES + 2 }, (_, index) => ({
      entryId: `c-${index}`,
      name: `视频 ${index}.mp4`,
      category: "video" as const,
      status: "resumable" as const,
      updatedAt: "2026-11-22T10:00:00Z",
      positionMs: 10,
      durationMs: 100,
    }));
    await mountHistory({ list: vi.fn(async () => ({ entries: big })) });
    const rows = document.querySelectorAll<HTMLElement>(".mp-history-row");
    expect(rows.length).toBe(HISTORY_DELETE_MAX_ENTRIES + 2);
    fireEvent.click(rows[0]!);
    fireEvent.click(rows[rows.length - 1]!, { shiftKey: true });
    const deleteButton = within(document.querySelector<HTMLElement>(".mp-content-title-row")!).getByRole("button", { name: /删除记录/ });
    expect(deleteButton).toBeDisabled();
    expect(deleteButton.getAttribute("title")).toBe("一次最多删除 5000 条");
    const capsuleDelete = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"] [aria-label="删除记录"]')!;
    expect(capsuleDelete).toBeDisabled();
  }, 30_000);
});
