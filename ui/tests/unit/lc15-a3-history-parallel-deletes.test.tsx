// Review UI-A, A3 and U2: removals from the play history run side by side, each with its own answer.
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HistoryPage } from "../../src/features/history";
import type { HistoryEntry, HistoryPort } from "../../src/features/history";
import { deferred } from "./transfer-fixture";

const NOW = Date.parse("2026-12-25T12:00:00+08:00");
const FAILED = "删除播放记录失败，请重试。";
const failure = { code: "storage_failed", retry: "manual" };
type Answer = { entries: HistoryEntry[]; historyClearEpoch: number };
type Page = Awaited<ReturnType<HistoryPort["list"]>>;
const done: Answer = { entries: [], historyClearEpoch: 2 };

/** `row(3)` was played three hours ago: the list is ordered from new to old. */
const row = (hoursAgo: number, name = `视频${hoursAgo}`): HistoryEntry => ({
  entryId: name, name: `${name}.mp4`, category: "video", status: "resumable",
  updatedAt: new Date(NOW - hoursAgo * 3_600_000).toISOString(), positionMs: 1_000, durationMs: 100_000,
});
const page = (...entries: HistoryEntry[]): Page => ({ entries, nextCursor: null });
const never = () => new Promise<never>(() => undefined);

beforeEach(() => { vi.useFakeTimers({ toFake: ["Date"], now: NOW }); });
afterEach(() => { vi.useRealTimers(); });

async function mount(list: HistoryPort["list"], removal: Partial<HistoryPort>) {
  const onPublishFeedback = vi.fn();
  const port: HistoryPort = {
    list,
    issueClearToken: vi.fn(async () => ({ token: "t", affectedCount: 1 })),
    clear: vi.fn(async () => done),
    ...removal,
  };
  render(<div className="mp-content-scroll">
    <HistoryPage sessionId="s" historyPort={port} now={() => new Date(NOW)} onPublishFeedback={onPublishFeedback} />
  </div>);
  await act(async () => {});
  return { port, onPublishFeedback };
}
const shown = () => [...document.querySelectorAll<HTMLElement>(".mp-history-row")].map((node) => node.dataset.entryId);
const ask = async (name: string) => {
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: `删除记录 ${name}.mp4` })); });
};
const confirm = async (label = "删除记录") => {
  await act(async () => { fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: label })); });
};
const cancel = async () => {
  await act(async () => { fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" })); });
};
const remove = async (name: string) => { await ask(name); await confirm(); };
const refresh = async () => { await act(async () => { fireEvent.click(screen.getByRole("button", { name: "刷新" })); }); };

describe("A3 deletes run side by side", () => {
  it("cancelling a second dialog neither hides the failure of the first request nor blocks later deletes", async () => {
    const first = deferred<Answer>();
    const deleteEntries = vi.fn<NonNullable<HistoryPort["deleteEntries"]>>()
      .mockReturnValueOnce(first.promise).mockResolvedValue(done);
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3))).mockImplementation(never);
    await mount(list, { deleteEntries });

    await remove("视频1");
    await ask("视频2");
    await cancel();
    await act(async () => first.reject(failure));
    expect(screen.getByText(FAILED)).toBeInTheDocument();
    expect(shown()).toEqual(["视频1", "视频2", "视频3"]);

    await remove("视频3");
    expect(deleteEntries).toHaveBeenLastCalledWith({ entryIds: ["视频3"], expectedSessionId: "s" });
    expect(shown()).toEqual(["视频1", "视频2"]);
  });

  it("a second delete is sent while the first is open, and only the failed one comes back", async () => {
    const first = deferred<Answer>();
    const second = deferred<Answer>();
    const deleteEntries = vi.fn<NonNullable<HistoryPort["deleteEntries"]>>()
      .mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3))).mockImplementation(never);
    const { onPublishFeedback } = await mount(list, { deleteEntries });

    await remove("视频2");
    await remove("视频3");
    expect(deleteEntries).toHaveBeenCalledTimes(2);
    expect(shown()).toEqual(["视频1"]);
    await act(async () => second.resolve(done));
    expect(onPublishFeedback).toHaveBeenCalledExactlyOnceWith("已删除 1 条记录", "check");
    await act(async () => first.reject(failure));
    expect(shown()).toEqual(["视频1", "视频2"]);
    expect(screen.getByText(FAILED)).toBeInTheDocument();
  });

  it.each([[["视频1", "视频2"], [0, 1]], [["视频1", "视频2"], [1, 0]], [["视频2", "视频1"], [0, 1]], [["视频2", "视频1"], [1, 0]]])(
    "two failures put both rows back at their places (removed %j, answered %j)", async (names, order) => {
      const answers = [deferred<Answer>(), deferred<Answer>()];
      const deleteEntries = vi.fn<NonNullable<HistoryPort["deleteEntries"]>>()
        .mockReturnValueOnce(answers[0]!.promise).mockReturnValueOnce(answers[1]!.promise);
      const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3))).mockImplementation(never);
      await mount(list, { deleteEntries });
      for (const name of names) await remove(name);
      for (const index of order) await act(async () => answers[index]!.reject(failure));
      expect(shown()).toEqual(["视频1", "视频2", "视频3"]);
    });

  it("a list that was read during the request stays, the failed row goes back into it", async () => {
    const answer = deferred<Answer>();
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3)))
      .mockResolvedValueOnce(page(row(0.5, "新播放"), row(1), row(2), row(3))).mockImplementation(never);
    await mount(list, { deleteEntries: () => answer.promise });
    await remove("视频2");
    await refresh();
    expect(shown()).toEqual(["新播放", "视频1", "视频3"]);
    await act(async () => answer.reject(failure));
    expect(shown()).toEqual(["新播放", "视频1", "视频2", "视频3"]);
  });

  it("a failure that arrives behind an open dialog is still there after that dialog is confirmed", async () => {
    const first = deferred<Answer>();
    const deleteEntries = vi.fn<NonNullable<HistoryPort["deleteEntries"]>>()
      .mockReturnValueOnce(first.promise).mockResolvedValue(done);
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2))).mockImplementation(never);
    await mount(list, { deleteEntries });
    await remove("视频1");
    await ask("视频2");
    await act(async () => first.reject(failure));
    await confirm();
    expect(screen.getByText(FAILED)).toBeInTheDocument();
    expect(shown()).toEqual(["视频1"]);
  });
});

describe("A3 the same for 清除播放历史 and the removal by token", () => {
  it("a cancelled second dialog does not hide the failure of the first removal", async () => {
    const first = deferred<Answer>();
    const clear = vi.fn<HistoryPort["clear"]>().mockReturnValueOnce(first.promise).mockResolvedValue(done);
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3))).mockImplementation(never);
    await mount(list, { clear });
    await remove("视频1");
    await ask("视频2");
    await cancel();
    await act(async () => first.reject(failure));
    expect(shown()).toEqual(["视频1", "视频2", "视频3"]);
    expect(screen.getByText(FAILED)).toBeInTheDocument();
    await remove("视频2");
    expect(clear).toHaveBeenCalledTimes(2);
  });

  it("a failed 清除播放历史 gives the rows back and the list can load on from there", async () => {
    const answer = deferred<Answer>();
    // The page is shorter than its container, so it reads the next page by itself.
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [row(1), row(2)], nextPageToken: "p2" })
      .mockImplementationOnce(never)
      .mockResolvedValueOnce(page(row(3)));
    await mount(list, { clear: () => answer.promise });
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "清除播放历史" })); });
    await confirm("确认清除");
    expect(shown()).toEqual([]);
    expect(screen.getByText("暂无播放历史")).toBeInTheDocument();
    await act(async () => answer.reject(failure));
    expect(screen.getByText("清除播放历史失败，请重试。")).toBeInTheDocument();
    expect(list).toHaveBeenLastCalledWith(expect.objectContaining({ pageToken: "p2" }));
    expect(shown()).toEqual(["视频1", "视频2", "视频3"]);
  });

  it.each([failure, { code: "confirmation_invalidated", retry: "none" }])("a failed 清除播放历史 ($code) reads the list again when another filter was chosen meanwhile", async (reason) => {
    const answer = deferred<Answer>();
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValue(page(row(1), row(2)));
    await mount(list, { clear: () => answer.promise });
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "清除播放历史" })); });
    await confirm("确认清除");
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "可续播" })); });
    expect(shown()).toEqual([]);
    await act(async () => answer.reject(reason));
    expect(shown()).toEqual(["视频1", "视频2"]);
    expect(list).toHaveBeenLastCalledWith(expect.objectContaining({ filter: "resumable" }));
  });
});

describe("review ui9, O1 to O3: 清除播放历史 and what else is under way", () => {
  const clearHistory = async () => {
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "清除播放历史" })); });
    await confirm("确认清除");
  };

  it("O1 a failed clear leaves a 重试 that works, also when a visible read was still open", async () => {
    const answer = deferred<Answer>();
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2)))
      .mockImplementationOnce(never).mockRejectedValueOnce(failure).mockResolvedValue(page(row(1)));
    await mount(list, { clear: () => answer.promise });
    await clearHistory();
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "可续播" })); });
    await act(async () => answer.reject(failure));
    expect(list).toHaveBeenCalledTimes(3);
    const retry = screen.getByRole("button", { name: "重试" });
    expect(retry).toBeEnabled();
    expect(screen.getByRole("button", { name: "刷新" })).toBeEnabled();
    await act(async () => { fireEvent.click(retry); });
    expect(shown()).toEqual(["视频1"]);
  });

  it.each(["open", "answered"])("O2 a delete that fails after a later clear (%s) gives back no row", async (state) => {
    const first = deferred<Answer>();
    const answer = deferred<Answer>();
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2), row(3))).mockImplementation(never);
    await mount(list, { deleteEntries: () => first.promise, clear: () => answer.promise });
    await remove("视频2");
    await clearHistory();
    if (state === "answered") await act(async () => answer.resolve(done));
    await act(async () => first.reject(failure));
    expect(shown()).toEqual([]);
    if (state === "answered") return;
    // The clear fails as well: now the server still has every row.
    await act(async () => answer.reject(failure));
    expect(shown()).toEqual(["视频1", "视频2", "视频3"]);
  });

  it("O3 an answer that the clear hides completely ends the list", async () => {
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2)))
      .mockResolvedValue({ entries: [row(1), row(2)], nextPageToken: "p2" });
    await mount(list, {});
    await clearHistory();
    await refresh();
    expect(list).toHaveBeenCalledTimes(2);
    expect(shown()).toEqual([]);
    expect(screen.getByText("暂无播放历史")).toBeInTheDocument();
  });

  it("O3 a clear that fails after such an answer lets the list load on", async () => {
    const answer = deferred<Answer>();
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2)))
      .mockResolvedValueOnce({ entries: [row(1), row(2)], nextPageToken: "p2" })
      .mockResolvedValueOnce({ entries: [row(1), row(2)], nextPageToken: "p2" })
      .mockResolvedValueOnce(page(row(3))).mockImplementation(never);
    await mount(list, { clear: () => answer.promise });
    await clearHistory();
    await refresh();
    await act(async () => answer.reject(failure));
    expect(shown()).toEqual(["视频1", "视频2", "视频3"]);
  });
});

describe("U2 清除播放历史 keeps the cleared rows hidden while the server list is behind", () => {
  async function clearAll(list: HistoryPort["list"]) {
    await mount(list, {});
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "清除播放历史" })); });
    await confirm("确认清除");
    expect(shown()).toEqual([]);
  }

  it("old rows stay away, also rows that were never loaded; a newer play shows", async () => {
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2)))
      .mockResolvedValueOnce(page(row(1), row(2), row(5, "第二页")))
      .mockResolvedValueOnce(page(row(0, "视频2"), row(1), row(5, "第二页")));
    await clearAll(list);
    await refresh();
    expect(shown()).toEqual([]);
    await refresh();
    expect(shown()).toEqual(["视频2"]);
  });

  it("an answer without the old rows ends the hiding, and so do 60 seconds", async () => {
    const list = vi.fn<HistoryPort["list"]>().mockResolvedValueOnce(page(row(1), row(2)))
      .mockResolvedValueOnce(page()).mockResolvedValue(page(row(1), row(5, "第二页")));
    await clearAll(list);
    await refresh();
    expect(shown()).toEqual([]);
    await refresh();
    expect(shown()).toEqual(["视频1", "第二页"]);

    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "清除播放历史" })); });
    await confirm("确认清除");
    await refresh();
    expect(shown()).toEqual([]);
    vi.setSystemTime(NOW + 60_000);
    await refresh();
    expect(shown()).toEqual(["视频1", "第二页"]);
  });
});
