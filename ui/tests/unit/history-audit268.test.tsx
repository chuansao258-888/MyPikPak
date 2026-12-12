// @vitest-environment jsdom
// AUD-R02 / AUD-R10 / AUD-R11 (audit 268): clear/delete fencing, short-page auto fill,
// and saved-filter-gated prefetch consumption for the history page.
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ReactElement } from "react";
import {
  HistoryPage,
  type HistoryEntry,
  type HistoryListResult,
  type HistoryPort,
  type HistoryViewPreference,
} from "../../src/features/history";

afterEach(cleanup);

const fixedNow = () => new Date("2026-11-22T20:00:00+08:00");
const sessionId = "sess-268";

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

function makePage(count: number, prefix: string): HistoryEntry[] {
  return Array.from({ length: count }, (_, i) => makeEntry(`${prefix}-${i + 1}`, `${prefix}${i + 1}.mp4`));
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

function basePort(list: HistoryPort["list"], overrides: Partial<HistoryPort> = {}): HistoryPort {
  return {
    list,
    issueClearToken: vi.fn(async ({ scope }: { scope: { kind: string } }) => ({
      token: "tok-1",
      affectedCount: 1,
      scope: scope as never,
    })),
    clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 2 })),
    ...overrides,
  };
}

function mountInScroll(port: HistoryPort, extraProps: Record<string, unknown> = {}) {
  const view = render(
    <div className="mp-content-scroll">
      <HistoryPage sessionId={sessionId} historyPort={port} now={fixedNow} {...extraProps} />
    </div>,
  );
  const scroll = view.container.querySelector(".mp-content-scroll") as HTMLElement;
  Object.defineProperty(scroll, "clientHeight", { configurable: true, value: 720 });
  Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 0 });
  return { view, scroll };
}

function rerenderInScroll(
  view: { rerender: (ui: ReactElement) => void },
  port: HistoryPort,
  extraProps: Record<string, unknown> = {},
) {
  view.rerender(
    <div className="mp-content-scroll">
      <HistoryPage sessionId={sessionId} historyPort={port} now={fixedNow} {...extraProps} />
    </div>,
  );
}

async function settle(times = 2) {
  for (let i = 0; i < times; i += 1) {
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 10));
    });
  }
}

async function clearAll() {
  fireEvent.click(screen.getByRole("button", { name: "清除播放历史" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "确认清除" })).toBeEnabled());
  fireEvent.click(screen.getByRole("button", { name: "确认清除" }));
  await waitFor(() => expect(document.querySelectorAll(".mp-history-row")).toHaveLength(0));
}

describe("AUD-R02 clear/delete discards earlier list, append and snapshot", () => {
  it("history_clear_discards_inflight_list_and_append", async () => {
    const append = deferred<HistoryListResult>();
    const refresh = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({
        entries: makePage(5, "历史"),
        nextCursor: { updatedAt: 5, entryId: "历史-5" },
        nextPageToken: "t1",
      })
      .mockReturnValueOnce(append.promise)
      .mockReturnValueOnce(refresh.promise);
    const port = basePort(list);
    const { view, scroll } = mountInScroll(port);
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 2000 });

    expect(await screen.findByText("历史1.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(1);

    // In-flight append continuation (page 2).
    scroll.scrollTop = 1200;
    fireEvent.scroll(scroll);
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));

    // In-flight silent refresh started while the append is still open.
    rerenderInScroll(view, port, { reloadToken: 1 });
    await waitFor(() => expect(list).toHaveBeenCalledTimes(3));

    await clearAll();
    expect(screen.getByText("暂无播放历史")).toBeVisible();

    // Both stale responses land after the clear and must not restore rows, cursors or loading.
    await act(async () => {
      append.resolve({ entries: makePage(5, "迟到页"), nextCursor: { updatedAt: 4, entryId: "迟到-5" }, nextPageToken: "t0" });
    });
    await act(async () => {
      refresh.resolve({ entries: makePage(5, "刷新页"), nextCursor: { updatedAt: 3, entryId: "刷新-5" }, nextPageToken: "t9" });
    });
    expect(document.querySelectorAll(".mp-history-row")).toHaveLength(0);
    expect(screen.queryByText("迟到页1.mp4")).not.toBeInTheDocument();
    expect(screen.queryByText("刷新页1.mp4")).not.toBeInTheDocument();
    expect(screen.getByText("暂无播放历史")).toBeVisible();
    await settle();
    expect(list).toHaveBeenCalledTimes(3);
  });

  it("hs04_old_page_cannot_restore_resume", async () => {
    const append = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: makePage(5, "旧首页"), nextCursor: { updatedAt: 9, entryId: "旧首页-5" } })
      .mockReturnValueOnce(append.promise);
    const port = basePort(list);
    const { scroll } = mountInScroll(port);
    Object.defineProperty(scroll, "scrollHeight", { configurable: true, value: 2000 });

    expect(await screen.findByText("旧首页1.mp4")).toBeVisible();
    expect(screen.getAllByRole("button", { name: "继续播放" })).toHaveLength(5);

    scroll.scrollTop = 1200;
    fireEvent.scroll(scroll);
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));

    await clearAll();

    // The page that was open for 37s finally resolves after the clear.
    await act(async () => {
      append.resolve({ entries: makePage(3, "迟到页"), nextCursor: { updatedAt: 8, entryId: "迟到-3" } });
    });
    expect(screen.queryByText("迟到页1.mp4")).not.toBeInTheDocument();
    expect(screen.queryAllByRole("button", { name: "继续播放" })).toHaveLength(0);
    expect(screen.getByText("暂无播放历史")).toBeVisible();
    await settle();
    expect(list).toHaveBeenCalledTimes(2);
  });
});

describe("AUD-R10 short-page auto fill", () => {
  it("history_empty_filtered_page_advances_cursor", async () => {
    const second = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [], nextPageToken: "t1" })
      .mockReturnValueOnce(second.promise);
    const port = basePort(list, {
      getView: vi.fn<NonNullable<HistoryPort["getView"]>>(async () => ({ viewMode: "list", filter: "resumable" })),
      snapshot: vi.fn<NonNullable<HistoryPort["snapshot"]>>(async () => null),
    });
    mountInScroll(port);

    // 720-high viewport, nothing scrolls: the empty first page must advance, not finalize.
    expect(await screen.findByText("正在加载…")).toBeVisible();
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    expect(screen.queryByText("没有符合条件的播放记录")).not.toBeInTheDocument();
    expect(list).toHaveBeenLastCalledWith({
      filter: "resumable",
      after: null,
      pageToken: "t1",
      expectedSessionId: sessionId,
    });
    await act(async () => {
      second.resolve({ entries: makePage(2, "补页") });
    });
    expect(screen.getByText("补页1.mp4")).toBeVisible();
    expect(screen.queryByText("正在加载…")).not.toBeInTheDocument();
  });

  it("history_empty_filtered_page_advances_cursor_caps_after_three_auto_appends", async () => {
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: [], nextPageToken: "t1" })
      .mockResolvedValueOnce({ entries: [], nextPageToken: "t2" })
      .mockResolvedValueOnce({ entries: [], nextPageToken: "t3" })
      .mockResolvedValueOnce({ entries: makePage(1, "第四页"), nextPageToken: "t4" })
      .mockResolvedValue({ entries: makePage(1, "后续页"), nextPageToken: "t9" });
    const port = basePort(list);
    mountInScroll(port);

    // One bootstrap page + at most three automatic appends.
    expect(await screen.findByText("已自动加载 3 页，仍有更多播放记录。")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(4);
    expect(screen.getByText("第四页1.mp4")).toBeVisible();
    expect(screen.queryByText("暂无播放历史")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "继续加载" }));
    await waitFor(() => expect(list).toHaveBeenCalledTimes(5));
  });

  it("history_empty_filtered_page_advances_cursor_stops_on_duplicate_cursor", async () => {
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: makePage(1, "首"), nextPageToken: "t1" })
      .mockResolvedValueOnce({ entries: makePage(1, "重"), nextPageToken: "t1" })
      .mockResolvedValue({ entries: makePage(1, "越界") });
    const port = basePort(list);
    mountInScroll(port);

    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    await settle();
    expect(list).toHaveBeenCalledTimes(2);
    expect(screen.queryByText("已自动加载 3 页，仍有更多播放记录。")).not.toBeInTheDocument();
    expect(screen.getByText("重1.mp4")).toBeVisible();
    expect(screen.queryByText("越界1.mp4")).not.toBeInTheDocument();
  });

  it("history_empty_filtered_page_advances_cursor_offers_retry_after_failure", async () => {
    const retry = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>()
      .mockResolvedValueOnce({ entries: makePage(1, "首"), nextPageToken: "t1" })
      .mockRejectedValueOnce({ code: "storage_failed", messageKey: "history.storage_failed", retry: "manual" })
      .mockReturnValueOnce(retry.promise);
    const port = basePort(list);
    mountInScroll(port);

    expect(await screen.findByText("加载后续播放记录失败，请重试。")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    await waitFor(() => expect(list).toHaveBeenCalledTimes(3));
    await act(async () => {
      retry.resolve({ entries: makePage(1, "补") });
    });
    expect(screen.getByText("补1.mp4")).toBeVisible();
    expect(screen.queryByText("加载后续播放记录失败，请重试。")).not.toBeInTheDocument();
  });

  it("history_empty_filtered_page_advances_cursor_filter_switch_stops_old_chain", async () => {
    const stale = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>((input) => {
      if (input.filter === "resumable") return Promise.resolve({ entries: makePage(1, "续播") });
      if (input.pageToken === "t1") return stale.promise;
      return Promise.resolve({ entries: makePage(1, "全部"), nextPageToken: "t1" });
    });
    const port = basePort(list);
    mountInScroll(port);

    // Bootstrap page 1 (all) + one automatic append, which stays in flight.
    await waitFor(() => expect(list).toHaveBeenCalledTimes(2));
    fireEvent.click(screen.getByRole("button", { name: "可续播" }));
    await waitFor(() => expect(list).toHaveBeenLastCalledWith(expect.objectContaining({ filter: "resumable" })));
    expect(await screen.findByText("续播1.mp4")).toBeVisible();

    // The old filter's page arrives late and must not merge or rearm the chain.
    await act(async () => {
      stale.resolve({ entries: makePage(2, "迟到"), nextPageToken: "t9" });
    });
    expect(screen.queryByText("迟到1.mp4")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "可续播" })).toHaveAttribute("aria-pressed", "true");
    await settle();
    expect(list).toHaveBeenCalledTimes(3);
  });
});

describe("AUD-R11 prefetch respects the saved filter", () => {
  it("history_prefetch_respects_saved_filter", async () => {
    const listGate = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>(() => listGate.promise);
    const port = basePort(list, {
      getView: vi.fn<NonNullable<HistoryPort["getView"]>>(async () => ({ viewMode: "list", filter: "all" })),
      snapshot: vi.fn<NonNullable<HistoryPort["snapshot"]>>(async () => ({ entries: makePage(1, "快照") })),
    });
    render(
      <HistoryPage sessionId="s-a" historyPort={port} now={fixedNow}
        prefetchedSnapshot={{ entries: makePage(1, "预取") }} />,
    );

    // Saved preference matches `all`: the prefetch is consumed once, synchronously after the
    // preference read, without a second local snapshot read, and stays painted until the
    // revalidation lands.
    expect(await screen.findByText("预取1.mp4")).toBeVisible();
    expect(screen.queryByText("快照1.mp4")).not.toBeInTheDocument();
    expect(port.getView).toHaveBeenCalledTimes(1);
    expect(port.snapshot).not.toHaveBeenCalled();
    expect(list).toHaveBeenCalledTimes(1);
    expect(list).toHaveBeenCalledWith({ filter: "all", expectedSessionId: "s-a" });
    await act(async () => {
      listGate.resolve({ entries: makePage(1, "线上") });
    });
    expect(screen.getByText("线上1.mp4")).toBeVisible();
    expect(screen.queryByText("预取1.mp4")).not.toBeInTheDocument();
    expect(list).toHaveBeenCalledTimes(1);
  });

  it("history_prefetch_respects_saved_filter_late_prefetch_arrival", async () => {
    const getView = deferred<HistoryViewPreference>();
    const listGate = deferred<HistoryListResult>();
    const port = basePort(vi.fn(() => listGate.promise), {
      getView: vi.fn(() => getView.promise),
    });
    const view = render(<HistoryPage sessionId="s-b" historyPort={port} now={fixedNow} />);
    view.rerender(
      <HistoryPage sessionId="s-b" historyPort={port} now={fixedNow}
        prefetchedSnapshot={{ entries: makePage(1, "迟到预取") }} />,
    );
    await act(async () => {
      getView.resolve({ viewMode: "list", filter: "all" });
    });
    expect(await screen.findByText("迟到预取1.mp4")).toBeVisible();
    await act(async () => {
      listGate.resolve({ entries: makePage(1, "迟到预取") });
    });
    expect(port.list).toHaveBeenCalledTimes(1);
  });

  it("history_prefetch_respects_saved_filter_mismatch_reads_filtered_snapshot", async () => {
    const listGate = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>(() => listGate.promise);
    const port = basePort(list, {
      getView: vi.fn<NonNullable<HistoryPort["getView"]>>(async () => ({ viewMode: "list", filter: "resumable" })),
      snapshot: vi.fn<NonNullable<HistoryPort["snapshot"]>>(async () => ({ entries: makePage(1, "筛选快照") })),
    });
    render(
      <HistoryPage sessionId="s-c" historyPort={port} now={fixedNow}
        prefetchedSnapshot={{ entries: makePage(1, "全量预取") }} />,
    );

    // The `all`-filter prefetch must not paint under a `resumable` saved preference;
    // the filtered local snapshot paints first and survives until revalidation lands.
    expect(await screen.findByText("筛选快照1.mp4")).toBeVisible();
    expect(screen.queryByText("全量预取1.mp4")).not.toBeInTheDocument();
    expect(port.snapshot).toHaveBeenCalledWith({ filter: "resumable", expectedSessionId: "s-c" });
    expect(list).toHaveBeenCalledTimes(1);
    await act(async () => {
      listGate.resolve({ entries: makePage(1, "线上") });
    });
    expect(list).toHaveBeenCalledWith({ filter: "resumable", expectedSessionId: "s-c" });
    expect(screen.getByText("线上1.mp4")).toBeVisible();
    expect(screen.queryByText("筛选快照1.mp4")).not.toBeInTheDocument();
  });

  it("history_prefetch_respects_saved_filter_missing", async () => {
    const listGate = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>(() => listGate.promise);
    const port = basePort(list, {
      getView: vi.fn<NonNullable<HistoryPort["getView"]>>(async () => ({ viewMode: "list", filter: "all" })),
      snapshot: vi.fn<NonNullable<HistoryPort["snapshot"]>>(async () => ({ entries: makePage(1, "本地快照") })),
    });
    render(<HistoryPage sessionId="s-d" historyPort={port} now={fixedNow} />);
    // Without a prefetch the filtered local snapshot paints the list, then revalidation replaces it.
    expect(await screen.findByText("本地快照1.mp4")).toBeVisible();
    expect(port.snapshot).toHaveBeenCalledWith({ filter: "all", expectedSessionId: "s-d" });
    expect(list).toHaveBeenCalledTimes(1);
    await act(async () => {
      listGate.resolve({ entries: makePage(1, "线上") });
    });
    expect(screen.getByText("线上1.mp4")).toBeVisible();
    expect(screen.queryByText("本地快照1.mp4")).not.toBeInTheDocument();
  });

  it("history_prefetch_respects_saved_filter_pref_failure_uses_default", async () => {
    const listGate = deferred<HistoryListResult>();
    const list = vi.fn<HistoryPort["list"]>(() => listGate.promise);
    const port = basePort(list, {
      getView: vi.fn<NonNullable<HistoryPort["getView"]>>(async () => {
        throw { code: "storage_failed", messageKey: "history.storage_failed", retry: "manual" };
      }),
    });
    render(
      <HistoryPage sessionId="s-e" historyPort={port} now={fixedNow}
        prefetchedSnapshot={{ entries: makePage(1, "预取") }} />,
    );
    // A failed preference read falls back to `all`, so the prefetch paints and survives
    // until the revalidating list response lands.
    expect(await screen.findByText("预取1.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledTimes(1);
    await act(async () => {
      listGate.resolve({ entries: makePage(1, "线上") });
    });
    expect(list).toHaveBeenCalledWith({ filter: "all", expectedSessionId: "s-e" });
    expect(screen.getByText("线上1.mp4")).toBeVisible();
    expect(screen.queryByText("预取1.mp4")).not.toBeInTheDocument();
  });

  it("history_prefetch_respects_saved_filter_late_ops_and_session", async () => {
    const list = vi.fn<HistoryPort["list"]>(async ({ filter }) => ({ entries: makePage(1, `线上-${filter}`) }));
    const port = basePort(list);
    const view = render(<HistoryPage sessionId="s-f" historyPort={port} now={fixedNow} />);
    expect(await screen.findByText("线上-all1.mp4")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: "已失效" }));
    expect(await screen.findByText("线上-unavailable1.mp4")).toBeVisible();

    // A late prefetch prop must not reset the chosen filter or repaint the list.
    const stalePrefetch: HistoryListResult = { entries: makePage(1, "迟到预取") };
    view.rerender(
      <HistoryPage sessionId="s-f" historyPort={port} now={fixedNow} prefetchedSnapshot={stalePrefetch} />,
    );
    expect(screen.queryByText("迟到预取1.mp4")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "已失效" })).toHaveAttribute("aria-pressed", "true");
    expect(list).toHaveBeenLastCalledWith({ filter: "unavailable", expectedSessionId: "s-f" });

    // Session switch: the previous session's prefetch must not paint into the new session.
    view.rerender(
      <HistoryPage sessionId="s-g" historyPort={port} now={fixedNow} prefetchedSnapshot={stalePrefetch} />,
    );
    expect(screen.queryByText("迟到预取1.mp4")).not.toBeInTheDocument();
    expect(await screen.findByText("线上-all1.mp4")).toBeVisible();
    expect(list).toHaveBeenCalledWith({ filter: "all", expectedSessionId: "s-g" });
  });
});
