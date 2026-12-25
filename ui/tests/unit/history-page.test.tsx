// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  HistoryPage,
  getHistoryGroupKey,
  groupHistoryEntries,
  type HistoryEntry,
  type HistoryPort,
} from "../../src/features/history";
import { createSidebarNavItems } from "../../src/app/routes";
import type { DrivePort } from "../../src/features/files";

afterEach(cleanup);

function createTestHistoryPort(overrides: Partial<HistoryPort> = {}): {
  port: HistoryPort;
  setViewCalls: { viewMode: string; filter: string }[];
  clearCalls: { scope: unknown; token: string }[];
} {
  const setViewCalls: { viewMode: string; filter: string }[] = [];
  const clearCalls: { scope: unknown; token: string }[] = [];
  let entries: HistoryEntry[] = [
    {
      entryId: "h-1",
      name: "可续播视频.mp4",
      category: "video",
      status: "resumable",
      updatedAt: "2026-11-22T18:00:00+08:00",
      positionMs: 60_000,
      durationMs: 300_000,
    },
    {
      entryId: "h-2",
      name: "失效视频.mp4",
      category: "video",
      status: "unavailable",
      updatedAt: "2026-11-21T10:00:00+08:00",
      positionMs: 10_000,
      durationMs: 120_000,
    },
    {
      entryId: "h-3",
      name: "旧歌曲.mp3",
      category: "audio",
      status: "resumable",
      updatedAt: "2026-11-22T15:00:00+08:00",
      positionMs: 0,
      durationMs: 0,
    },
    {
      entryId: "h-4",
      name: "海岸日落.jpg",
      category: "image",
      status: "resumable",
      updatedAt: "2026-11-22T14:00:00+08:00",
      positionMs: 0,
      durationMs: 0,
    },
  ];

  const port: HistoryPort = {
    list: vi.fn(async ({ filter }) => ({
      entries:
        filter === "all" ? [...entries] : entries.filter((e) => e.status === filter),
    })),
    issueClearToken: vi.fn(async ({ scope }) => ({
      token: "tok-1",
      affectedCount: scope.kind === "all" ? entries.length : 1,
      scope,
    })),
    clear: vi.fn(async ({ scope, token }) => {
      clearCalls.push({ scope, token });
      entries =
        scope.kind === "all"
          ? []
          : entries.filter((e) => e.entryId !== scope.entryId);
      return { entries: [...entries], historyClearEpoch: 2 };
    }),
    getView: vi.fn(async () => ({ viewMode: "list" as const, filter: "all" as const })),
    setView: vi.fn(async ({ viewMode, filter }) => {
      setViewCalls.push({ viewMode, filter });
    }),
    ...overrides,
  };

  return { port, setViewCalls, clearCalls };
}

describe("History local date grouping (M8-R16)", () => {
  it("groups entries across midnight and timezones with fixed clock", () => {
    const now = new Date(2026, 10, 22, 0, 15, 0);
    const sameDayMidnight = new Date(2026, 10, 22, 0, 1, 0).toISOString();
    const prevNight = new Date(2026, 10, 21, 23, 55, 0).toISOString();
    const fiveDaysAgo = new Date(2026, 10, 17, 12, 0, 0).toISOString();
    const tenDaysAgo = new Date(2026, 10, 12, 12, 0, 0).toISOString();

    expect(getHistoryGroupKey(sameDayMidnight, now)).toBe("today");
    expect(getHistoryGroupKey(prevNight, now)).toBe("yesterday");
    expect(getHistoryGroupKey(fiveDaysAgo, now)).toBe("last7Days");
    expect(getHistoryGroupKey(tenDaysAgo, now)).toBe("earlier");

    const grouped = groupHistoryEntries(
      [
        { entryId: "1", name: "a", category: "video", status: "resumable", updatedAt: sameDayMidnight, positionMs: 0, durationMs: 1000 },
        { entryId: "2", name: "b", category: "video", status: "resumable", updatedAt: prevNight, positionMs: 0, durationMs: 1000 },
        { entryId: "3", name: "c", category: "video", status: "resumable", updatedAt: fiveDaysAgo, positionMs: 0, durationMs: 1000 },
        { entryId: "4", name: "d", category: "video", status: "resumable", updatedAt: tenDaysAgo, positionMs: 0, durationMs: 1000 },
      ],
      now,
    );
    expect(grouped.map((g) => g.label)).toEqual(["今天", "昨天", "近 7 天", "更早"]);
  });
});

describe("HistoryPage interactions, M8-R27, FB-1c, MU-15..MU-18", () => {
  it("hs_06_progress_label_and_filters", async () => {
    const list = vi.fn(async ({ filter }: { filter: "all" | "resumable" | "unavailable" }) => ({
      entries: filter === "unavailable" ? [] : [{
        entryId: "finished", name: "已播完.mp4", category: "video" as const, status: "resumable" as const,
        updatedAt: "2026-11-22T10:00:00Z", positionMs: 99_000, durationMs: 100_000,
      }],
    }));
    const port = createTestHistoryPort({ list });
    const view = render(<div className="mp-content-scroll">
      <HistoryPage sessionId="s" historyPort={port.port} now={() => new Date("2026-11-22T12:00:00Z")} />
    </div>);
    expect(await screen.findByText(/· 已播完/)).toBeInTheDocument();
    const scroll = view.container.firstElementChild!;
    scroll.scrollTop = 300;
    fireEvent.click(screen.getByRole("button", { name: "已失效" }));
    expect(scroll.scrollTop).toBe(0);
    await waitFor(() => expect(list).toHaveBeenLastCalledWith(expect.objectContaining({ filter: "unavailable" })));
  });

  it("hides sidebar entry when historyPort is absent and shows it when present", () => {
    const withoutHistory = createSidebarNavItems({
      activePage: "files",
      canListFacet: false,
      hasTransfers: false,
      transferBadge: 0,
      showTrash: false,
      canListShares: false,
      hasHistory: false,
      onFiles: () => undefined,
      onTransfers: () => undefined,
      onTrash: () => undefined,
      onNavigate: () => undefined,
    });
    expect(withoutHistory.some((item) => item.id === "history")).toBe(false);

    const withHistory = createSidebarNavItems({
      activePage: "history",
      canListFacet: false,
      hasTransfers: false,
      transferBadge: 0,
      showTrash: false,
      canListShares: false,
      hasHistory: true,
      onFiles: () => undefined,
      onTransfers: () => undefined,
      onTrash: () => undefined,
      onNavigate: () => undefined,
    });
    expect(withHistory.find((item) => item.id === "history")?.label).toBe("播放历史");
  });

  it("loads getView before listing once and renders only video rows (FB-1c)", async () => {
    const onPublishFeedback = vi.fn();
    const { port } = createTestHistoryPort({
      getView: vi.fn(async () => ({ viewMode: "list" as const, filter: "resumable" as const })),
      setView: vi.fn(async () => {
        throw new Error("pref failed");
      }),
    });

    const drivePort: DrivePort = { listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })) };
    render(
      <HistoryPage
        sessionId="s-1"
        historyPort={port}
        thumbnailPort={drivePort}
        now={() => new Date("2026-11-22T20:00:00+08:00")}
        onPublishFeedback={onPublishFeedback}
      />,
    );

    await waitFor(() => expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument());
    expect(port.list).toHaveBeenCalledTimes(1);
    expect(port.list).toHaveBeenCalledWith({ filter: "resumable", expectedSessionId: "s-1" });

    expect(screen.queryByText("旧歌曲.mp3")).not.toBeInTheDocument();
    expect(screen.queryByText("海岸日落.jpg")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "打开" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "继续播放" })).toBeInTheDocument();

    // The redesigned history has one list view; filter preferences still persist.
    fireEvent.click(screen.getByRole("button", { name: "已失效" }));
    await waitFor(() => {
      expect(onPublishFeedback).toHaveBeenCalledWith("视图偏好保存失败，已恢复原视图。", "alert");
    });
    expect(screen.getByRole("button", { name: /^可续播$/ })).toHaveAttribute("aria-pressed", "true");
  });

  it("filters clear result by active filter (MU-17) and handles confirmation_invalidated", async () => {
    let tokenSeq = 0;
    let invalidateOnce = true;
    const { port } = createTestHistoryPort({
      issueClearToken: vi.fn(async ({ scope }) => ({
        token: `tok-${++tokenSeq}`,
        affectedCount: scope.kind === "all" ? 3 : 1,
        scope,
      })),
      clear: vi.fn<HistoryPort["clear"]>(async () => {
        if (invalidateOnce) {
          invalidateOnce = false;
          throw { code: "confirmation_invalidated", retry: "none" };
        }
        // Return mixed statuses; active filter "resumable" must filter out unavailable!
        return {
          entries: [
            {
              entryId: "h-2",
              name: "失效视频.mp4",
              category: "video",
              status: "unavailable",
              updatedAt: "2026-11-21T10:00:00+08:00",
              positionMs: 10_000,
              durationMs: 120_000,
            },
          ],
          historyClearEpoch: 2,
        };
      }),
    });

    render(
      <HistoryPage
        sessionId="s-1"
        historyPort={port}
        thumbnailPort={{}}
        now={() => new Date("2026-11-22T20:00:00+08:00")}
      />,
    );

    await waitFor(() => expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "可续播" }));
    await waitFor(() => expect(screen.queryByText("失效视频.mp4")).not.toBeInTheDocument());

    // CON-P-5 (CONS-R8, supersedes the TOP-R7 item wording): single-item removal
    // speaks 删除记录 on the row button, dialog title and confirm.
    fireEvent.click(screen.getByRole("button", { name: "删除记录 可续播视频.mp4" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "删除记录" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "删除记录" }));

    await waitFor(() => {
      expect(screen.getByText("确认状态已过期，已刷新待清除范围，请再次确认。")).toBeInTheDocument();
    });
    await waitFor(() => expect(screen.getByRole("button", { name: "删除记录" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "删除记录" }));

    await waitFor(() => expect(screen.queryByText("失效视频.mp4")).not.toBeInTheDocument());
  });

  it("hist_ux_single_panel_groups", async () => {
    const { port } = createTestHistoryPort();
    render(<HistoryPage sessionId="s-1" historyPort={port}
      thumbnailPort={{}}
      onOpenContainingFolder={vi.fn()}
      now={() => new Date("2026-11-22T20:00:00+08:00")} />);
    await screen.findByText("可续播视频.mp4");
    expect(document.querySelectorAll(".mp-history-list-panel")).toHaveLength(1);
    expect(document.querySelectorAll(".mp-history-group-title")).toHaveLength(2);
    expect(screen.queryByRole("button", { name: "网格视图" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^全部$/ })).toHaveTextContent("全部");
    expect(screen.getByRole("button", { name: /^可续播$/ })).toHaveTextContent("可续播");
  });

  it("hist_ux_row_actions_on_hover_and_focus", async () => {
    const { port } = createTestHistoryPort();
    render(<HistoryPage sessionId="s-1" historyPort={port}
      thumbnailPort={{}} onOpenContainingFolder={vi.fn()} />);
    await screen.findByText("可续播视频.mp4");
    const row = document.querySelector('[data-entry-id="h-1"]')!;
    expect(row).toHaveAttribute("tabindex", "0");
    expect(row.querySelector(".mp-history-row-actions")).toBeInTheDocument();
    expect(row.querySelector(".mp-history-open-folder-btn")).toBeInTheDocument();
    fireEvent.focus(row);
    expect(row).toHaveClass("mp-history-row");
    expect(row.querySelector(".mp-history-row-actions")).toBeInTheDocument();
  });

  it("hist_ux_thumbnail_progress", async () => {
    const { port } = createTestHistoryPort();
    const requestThumbnailHandles = vi.fn(async () => [{ entryId: "h-1", url: "https://thumb.test/h-1" }]);
    const drivePort: DrivePort = { listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })), requestThumbnailHandles };
    render(<HistoryPage sessionId="s-1" historyPort={port} thumbnailPort={drivePort} />);
    await screen.findByText("可续播视频.mp4");
    await waitFor(() => expect(requestThumbnailHandles).toHaveBeenCalledWith({
      expectedSessionId: "s-1", entries: [{ entryId: "h-1", modifiedAt: null }],
    }));
    const thumb = document.querySelector('[data-entry-id="h-1"] .mp-history-thumb')!;
    expect(thumb).toHaveClass("mp-history-thumb");
    expect(thumb.querySelector(".mp-history-thumb-duration")).toHaveTextContent("5:00");
    expect(thumb.querySelector(".mp-history-thumb-progress")).toHaveStyle({ width: "20%" });
  });

  it("hist_ux_unavailable_row", async () => {
    const { port } = createTestHistoryPort();
    render(<HistoryPage sessionId="s-1" historyPort={port}
      thumbnailPort={{}} />);
    await screen.findByText("失效视频.mp4");
    const row = document.querySelector('[data-entry-id="h-2"]')!;
    expect(row).toHaveClass("mp-history-row--unavailable");
    expect(row.querySelector(".mp-history-unavailable-tag")).toHaveTextContent("已失效");
    expect(row.querySelector(".mp-history-thumb")).toHaveClass("mp-history-thumb--unavailable");
    expect(row.querySelector(".mp-history-thumb-duration")).toBeNull();
    expect(within(row as HTMLElement).queryByRole("button", { name: "继续播放" })).not.toBeInTheDocument();
  });

  it("LC-34(a) single-row remove button uses token-free deleteEntries, active at once, optimistic with rollback", async () => {
    const issueClearToken = vi.fn();
    let rejectDelete = false;
    let releaseDelete!: () => void;
    const deleteEntries = vi.fn(
      () =>
        new Promise<{ entries: HistoryEntry[]; historyClearEpoch: number }>((resolve, reject) => {
          releaseDelete = () => {
            if (rejectDelete) reject({ code: "storage_failed", retry: "manual" });
            else resolve({ entries: [], historyClearEpoch: 2 });
          };
        }),
    );
    const { port } = createTestHistoryPort({ issueClearToken, deleteEntries });
    render(<HistoryPage sessionId="s-1" historyPort={port} thumbnailPort={{}} />);
    await screen.findByText("可续播视频.mp4");

    fireEvent.click(screen.getByRole("button", { name: "删除记录 可续播视频.mp4" }));
    const dialog = await screen.findByRole("dialog", { name: "删除 1 条播放记录？" });
    expect(issueClearToken).not.toHaveBeenCalled();
    const confirmBtn = within(dialog).getByRole("button", { name: "删除记录" });
    expect(confirmBtn).toBeEnabled();

    fireEvent.click(confirmBtn);
    // Row leaves in the same frame before backend answers.
    expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();
    expect(deleteEntries).toHaveBeenCalledWith({ entryIds: ["h-1"], expectedSessionId: "s-1" });

    rejectDelete = true;
    await act(async () => {
      releaseDelete();
    });
    await waitFor(() => expect(screen.getByText("删除播放记录失败，请重试。")).toBeInTheDocument());
    expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument();
  });

  it("LC-34(b) filters stale server list answers for deleted ids until absent or 60s, and re-shows newer plays", async () => {
    vi.useFakeTimers();
    try {
      const baseTime = new Date("2026-11-22T20:00:00+08:00").getTime();
      vi.setSystemTime(baseTime);
      let serverEntries: HistoryEntry[] = [
        {
          entryId: "h-1",
          name: "可续播视频.mp4",
          category: "video",
          status: "resumable",
          updatedAt: "2026-11-22T18:00:00+08:00",
          positionMs: 60_000,
          durationMs: 300_000,
        },
        {
          entryId: "h-3",
          name: "旧歌曲.mp3",
          category: "audio",
          status: "resumable",
          updatedAt: "2026-11-22T15:00:00+08:00",
          positionMs: 0,
          durationMs: 0,
        },
      ];
      const deleteEntries = vi.fn(async () => ({ entries: serverEntries, historyClearEpoch: 2 }));
      const { port } = createTestHistoryPort({
        deleteEntries,
        list: vi.fn(async () => ({ entries: [...serverEntries] })),
      });
      render(<HistoryPage sessionId="s-1" historyPort={port} thumbnailPort={{}} />);
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: "删除记录 可续播视频.mp4" }));
      const dialog = screen.getByRole("dialog", { name: "删除 1 条播放记录？" });
      fireEvent.click(within(dialog).getByRole("button", { name: "删除记录" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();

      // Refresh while server list is still behind (returns h-1 with same updatedAt): still hidden!
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();

      // A newer play of the same file (newer updatedAt) shows again immediately!
      serverEntries = [
        { ...serverEntries[0]!, updatedAt: "2026-11-22T20:01:00+08:00" },
        serverEntries[1]!,
      ];
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument();

      // Delete again, test 60s expiry and clean server response clearing tombstone.
      fireEvent.click(screen.getByRole("button", { name: "删除记录 可续播视频.mp4" }));
      fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "删除记录" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();

      // Server catches up (returns list without h-1), clearing tombstone; then if h-1 later appears it shows.
      serverEntries = [serverEntries[1]!];
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();

      serverEntries = [
        {
          entryId: "h-1",
          name: "可续播视频.mp4",
          category: "video",
          status: "resumable",
          updatedAt: "2026-11-22T20:01:00+08:00",
          positionMs: 60_000,
          durationMs: 300_000,
        },
        ...serverEntries,
      ];
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument();

      // Delete again, advance 60s while server still returns stale h-1: after 60s it shows again.
      fireEvent.click(screen.getByRole("button", { name: "删除记录 可续播视频.mp4" }));
      fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "删除记录" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.queryByText("可续播视频.mp4")).not.toBeInTheDocument();

      vi.setSystemTime(baseTime + 60_001);
      fireEvent.click(screen.getByRole("button", { name: "刷新" }));
      await act(async () => { await Promise.resolve(); });
      expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });
});
