// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { HistoryPage, type HistoryEntry, type HistoryListResult, type HistoryPort } from "../../src/features/history";

afterEach(cleanup);

function makeEntry(entryId: string, name: string, overrides: Partial<HistoryEntry> = {}): HistoryEntry {
  return {
    entryId,
    name,
    category: "video",
    status: "resumable",
    updatedAt: "2026-11-22T18:00:00+08:00",
    positionMs: 60_000,
    durationMs: 300_000,
    ...overrides,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function createPort(list: HistoryPort["list"]): HistoryPort {
  return {
    list,
    issueClearToken: vi.fn(async ({ scope }) => ({ token: "tok-1", affectedCount: 1, scope })),
    clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
  };
}

describe("HistoryPage keep-alive and silent refresh", () => {
  it("prefetched_snapshot_paints_rows_on_first_mount", () => {
    const port = createPort(vi.fn(() => new Promise<HistoryListResult>(() => undefined)));
    render(<HistoryPage sessionId="prefetch-session" historyPort={port} prefetchedSnapshot={{ entries: [makeEntry("prefetched", "预取快照首帧.mp4")] }} />);
    expect(screen.getByText("预取快照首帧.mp4")).toBeVisible();
  });

  it("hs_05_first_paint_from_snapshot_then_revalidate", async () => {
    const refresh = deferred<HistoryListResult>();
    const port = createPort(vi.fn(() => refresh.promise));
    port.snapshot = vi.fn(async () => ({ entries: [makeEntry("cached-hs05", "服务端快照.mp4")] }));
    render(<HistoryPage sessionId="hs05-session" historyPort={port} />);
    expect(await screen.findByText("服务端快照.mp4")).toBeVisible();
    expect(port.list).toHaveBeenCalledTimes(1);
    await act(async () => refresh.resolve({ entries: [makeEntry("cached-hs05", "服务端快照.mp4")] }));
  });

  it("opt_u01_history_paints_snapshot_then_revalidates", async () => {
    const refresh = deferred<HistoryListResult>();
    const port = createPort(vi.fn(() => refresh.promise));
    port.snapshot = vi.fn(async () => ({ entries: [makeEntry("cached", "快照历史.mp4")] }));
    render(<HistoryPage sessionId="sess-1" historyPort={port} />);

    expect(await screen.findByText("快照历史.mp4")).toBeVisible();
    expect(port.snapshot).toHaveBeenCalledWith({ filter: "all", expectedSessionId: "sess-1" });
    expect(port.list).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("正在加载…")).not.toBeInTheDocument();
    await act(async () => refresh.resolve({ entries: [makeEntry("cached", "快照历史.mp4")] }));
  });

  it("opt_u01_history_loading_without_snapshot", async () => {
    const refresh = deferred<HistoryListResult>();
    const port = createPort(vi.fn(() => refresh.promise));
    port.snapshot = vi.fn(async () => null);
    render(<HistoryPage sessionId="sess-1" historyPort={port} />);

    expect(await screen.findByText("正在加载…")).toBeVisible();
    expect(screen.queryByText("暂无播放历史")).not.toBeInTheDocument();
    await act(async () => refresh.resolve({ entries: [] }));
  });

  it("opt_p03_history_loads_next_page", async () => {
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({
        entries: [makeEntry("first", "第一页.mp4")],
        nextCursor: { updatedAt: 2, entryId: "first" },
      })
      .mockResolvedValueOnce({ entries: [makeEntry("second", "下一页.mp4")] });
    const port = createPort(list);
    const view = render(
      <div className="mp-content-scroll"><HistoryPage sessionId="sess-1" historyPort={port} /></div>,
    );
    const scroll = view.container.querySelector(".mp-content-scroll")!;
    Object.defineProperty(scroll, "clientHeight", { configurable: true, value: 500 });
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 1000 });
    expect(await screen.findByText("第一页.mp4")).toBeVisible();
    await waitFor(() => expect(list).toHaveBeenCalledTimes(1));
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 500 });
    fireEvent.scroll(scroll);
    expect(await screen.findByText("下一页.mp4")).toBeVisible();
    expect(list).toHaveBeenNthCalledWith(2, {
      filter: "all",
      after: { updatedAt: 2, entryId: "first" },
      pageToken: null,
      expectedSessionId: "sess-1",
    });
  });

  it("keeps the current page when the continuation result is undefined", async () => {
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [makeEntry("first", "第一页.mp4")], nextCursor: { updatedAt: 2, entryId: "first" } })
      .mockResolvedValueOnce(undefined as unknown as HistoryListResult);
    const port = createPort(list);
    const view = render(<div className="mp-content-scroll"><HistoryPage sessionId="sess-1" historyPort={port} /></div>);
    const scroll = view.container.querySelector(".mp-content-scroll")!;
    Object.defineProperty(scroll, "clientHeight", { configurable: true, value: 500 });
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 1000 });
    expect(await screen.findByText("第一页.mp4")).toBeVisible();
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 500 });
    fireEvent.scroll(scroll);
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    expect(screen.getByText("第一页.mp4")).toBeVisible();
  });

  it("shows cached rows synchronously on re-activation and calls list once more", async () => {
    const secondRefresh = deferred<HistoryListResult>();
    const list = vi
      .fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [makeEntry("h-1", "缓存历史.mp4")] })
      .mockReturnValueOnce(secondRefresh.promise);

    const port = createPort(list);
    const now = () => new Date("2026-11-22T20:00:00+08:00");
    const view = render(
      <HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />,
    );

    expect(await screen.findByText("缓存历史.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(1);

    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={false} now={now} />);
    expect(list).toHaveBeenCalledTimes(1);

    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />);
    expect(screen.getByText("缓存历史.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(2);

    await act(async () => {
      secondRefresh.resolve({ entries: [makeEntry("h-1", "缓存历史.mp4")] });
    });
  });

  it("reconciles entries in place on re-activation without clearing the list", async () => {
    const list = vi
      .fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({
        entries: [makeEntry("h-1", "保留视频.mp4"), makeEntry("h-2", "已删除视频.mp4")],
      })
      .mockResolvedValueOnce({
        entries: [makeEntry("h-0", "新播放视频.mp4"), makeEntry("h-1", "保留视频.mp4", { positionMs: 120_000 })],
      });

    const port = createPort(list);
    const now = () => new Date("2026-11-22T20:00:00+08:00");
    const view = render(
      <HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />,
    );

    expect(await screen.findByText("已删除视频.mp4")).toBeVisible();

    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={false} now={now} />);
    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />);

    await waitFor(() => {
      expect(screen.getByText("新播放视频.mp4")).toBeVisible();
      expect(screen.getByText("保留视频.mp4")).toBeVisible();
      expect(screen.queryByText("已删除视频.mp4")).not.toBeInTheDocument();
    });
  });

  it("keeps cached rows and shows an inline notice when silent refresh fails", async () => {
    const list = vi
      .fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [makeEntry("h-1", "保留的历史.mp4")] })
      .mockRejectedValueOnce({ code: "storage_failed", messageKey: "history.storage_failed", retry: "manual" });

    const port = createPort(list);
    const now = () => new Date("2026-11-22T20:00:00+08:00");
    const view = render(
      <HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />,
    );

    expect(await screen.findByText("保留的历史.mp4")).toBeVisible();

    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={false} now={now} />);
    view.rerender(<HistoryPage sessionId="sess-1" historyPort={port} active={true} now={now} />);

    await waitFor(() => {
      expect(screen.getByText("无法读取播放历史，请重试。")).toBeVisible();
    });
    expect(screen.getByText("保留的历史.mp4")).toBeVisible();
    expect(screen.queryByText("暂无播放历史")).not.toBeInTheDocument();
  });

  it("remounts empty on session change", async () => {
    const nextSessionPending = deferred<HistoryListResult>();
    const list = vi
      .fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [makeEntry("h-1", "旧会话历史.mp4")] })
      .mockReturnValueOnce(nextSessionPending.promise);

    const port = createPort(list);
    const now = () => new Date("2026-11-22T20:00:00+08:00");
    const view = render(
      <HistoryPage key="sess-1" sessionId="sess-1" historyPort={port} active={true} now={now} />,
    );

    expect(await screen.findByText("旧会话历史.mp4")).toBeVisible();

    view.rerender(
      <HistoryPage key="sess-2" sessionId="sess-2" historyPort={port} active={true} now={now} />,
    );

    expect(screen.queryByText("旧会话历史.mp4")).not.toBeInTheDocument();
  });
});
