// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  HistoryPage,
  getHistoryGroupKey,
  groupHistoryEntries,
  type HistoryEntry,
  type HistoryPort,
} from "../../src/features/history";
import { createSidebarNavItems } from "../../src/app/routes";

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
      name: "海岸日落.jpg",
      category: "image",
      status: "resumable",
      updatedAt: "2026-11-22T15:00:00+08:00",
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

describe("HistoryPage interactions, M8-R27, MU-15..MU-18", () => {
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

  it("loads getView before listing once (MU-15), renders 打开 for images (MU-14), and reverts on setView failure (MU-18)", async () => {
    const onPublishFeedback = vi.fn();
    const { port } = createTestHistoryPort({
      getView: vi.fn(async () => ({ viewMode: "list" as const, filter: "resumable" as const })),
      setView: vi.fn(async () => {
        throw new Error("pref failed");
      }),
    });

    render(
      <HistoryPage
        sessionId="s-1"
        historyPort={port}
        now={() => new Date("2026-11-22T20:00:00+08:00")}
        onPublishFeedback={onPublishFeedback}
      />,
    );

    await waitFor(() => expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument());
    expect(port.list).toHaveBeenCalledTimes(1);
    expect(port.list).toHaveBeenCalledWith({ filter: "resumable", expectedSessionId: "s-1" });

    // Image row shows 打开 and no size/progress (M8-R27).
    expect(screen.getByRole("button", { name: "打开" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "继续播放" })).toBeInTheDocument();

    // setView failure reverts viewMode and notifies.
    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    await waitFor(() => {
      expect(onPublishFeedback).toHaveBeenCalledWith("视图偏好保存失败，已恢复原视图。", "alert");
    });
    expect(screen.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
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
        now={() => new Date("2026-11-22T20:00:00+08:00")}
      />,
    );

    await waitFor(() => expect(screen.getByText("可续播视频.mp4")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "可续播" }));
    await waitFor(() => expect(screen.queryByText("失效视频.mp4")).not.toBeInTheDocument());

    fireEvent.click(screen.getByRole("button", { name: "清除记录 可续播视频.mp4" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "确认清除" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "确认清除" }));

    await waitFor(() => {
      expect(screen.getByText("确认状态已过期，已刷新待清除范围，请再次确认。")).toBeInTheDocument();
    });
    await waitFor(() => expect(screen.getByRole("button", { name: "确认清除" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "确认清除" }));

    await waitFor(() => expect(screen.queryByText("失效视频.mp4")).not.toBeInTheDocument());
  });
});
