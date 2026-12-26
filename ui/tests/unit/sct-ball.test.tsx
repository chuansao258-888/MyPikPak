import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type {
  QueueSectionSummary,
  QueueSummary,
  QueueSummaryItem,
  ScrapeRowState,
  ScrapeSection,
} from "../../src/domain/queues";
import { FloatingBubble, shownTabs, TAB_ORDER } from "../../src/features/floating-bubble";

const sessionId = "sct-session";

const section = (overrides: Partial<QueueSectionSummary> = {}): QueueSectionSummary => ({
  activeCount: 0,
  completedCount: 0,
  failedCount: 0,
  recent: [],
  ...overrides,
});

const completedRow: QueueSummaryItem = {
  source: "download",
  taskId: "done-1",
  name: "已完成.mkv",
  state: "completed",
};

function summary(overrides: Partial<QueueSummary> = {}): QueueSummary {
  return {
    sessionId,
    cloud: section(),
    upload: section(),
    download: section(),
    completedRows: [],
    ...overrides,
  };
}

function scrape(overrides: Partial<ScrapeSection> = {}): ScrapeSection {
  return {
    phase: "looking",
    done: 812,
    total: 2879,
    matched: 640,
    unmatched: 31,
    activeCount: 1,
    action: "stop",
    recent: [
      { folderId: "f-118", name: "ABP-118 · 影库示例作品 19", state: "running" },
      { folderId: "f-112", name: "ABP-112 · 影库示例作品 13", state: "matched" },
      { folderId: "f-106", name: "ABP-106 · 影库示例作品 07", state: "not_found" },
    ],
    ...overrides,
  };
}

function testPorts() {
  return {
    cloudPort: {
      removeTask: vi.fn().mockResolvedValue(true),
      clearTasks: vi.fn().mockResolvedValue({ cleared: 1 }),
    },
    transferPort: {
      removeRecords: vi.fn().mockResolvedValue({ removed: [], retained: [] }),
    },
    folderJobsPort: {
      controlUploadFolders: vi.fn().mockResolvedValue({}),
    },
  };
}

interface RenderOptions {
  value?: QueueSummary;
  scrapeValue?: ScrapeSection;
  onScrapeAction?: (action: ScrapeSection["action"]) => void;
  onOpenFull?: (tab: Parameters<NonNullable<React.ComponentProps<typeof FloatingBubble>["onOpenFull"]>>[0]) => void;
  ports?: ReturnType<typeof testPorts>;
}

function bubbleElement({
  value = summary(),
  scrapeValue,
  onScrapeAction = vi.fn(),
  onOpenFull = vi.fn(),
  ports = testPorts(),
}: RenderOptions) {
  return (
    <FloatingBubble
      sessionId={sessionId}
      summary={value}
      scrape={scrapeValue}
      onScrapeAction={onScrapeAction}
      canRemoveCloud
      onOpenCreate={vi.fn()}
      onOpenFull={onOpenFull}
      onOpenFailed={vi.fn()}
      cloudPort={ports.cloudPort}
      transferPort={ports.transferPort}
      folderJobsPort={ports.folderJobsPort}
    />
  );
}

function renderBubble(options: RenderOptions = {}) {
  const ports = options.ports ?? testPorts();
  const onScrapeAction = options.onScrapeAction ?? vi.fn();
  const onOpenFull = options.onOpenFull ?? vi.fn();
  const view = render(bubbleElement({ ...options, ports, onScrapeAction, onOpenFull }));
  const ball = screen.getByRole("button", { name: /云下载，\d+ 个活动任务/ });
  return { view, ball, ports, onScrapeAction, onOpenFull };
}

function openBubble(ball: HTMLElement): HTMLElement {
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  return screen.getByRole("region", { name: "传输摘要" });
}

const tab = (panel: HTMLElement, name: string) => within(panel).getByRole("tab", { name });

function expectSelected(panel: HTMLElement, name: string) {
  expect(tab(panel, name)).toHaveAttribute("aria-selected", "true");
}

describe("SCT-6 scrape tab in the floating ball", () => {
  it("sct_6_without_scrape_keeps_the_existing_four_tab_dom", () => {
    expect(TAB_ORDER).toEqual(["download", "upload", "cloud", "scrape", "completed"]);
    expect(shownTabs(false)).toEqual(["download", "upload", "cloud", "completed"]);
    expect(shownTabs(true)).toEqual(["download", "upload", "cloud", "scrape", "completed"]);

    const { ball } = renderBubble({ value: summary({ cloud: section() }) });
    const panel = openBubble(ball);
    const tabs = within(panel).getAllByRole("tab");
    expect(tabs).toHaveLength(4);
    expect(tabs.map((item) => item.textContent?.replace(/\d+/g, ""))).toEqual([
      "下载", "上传", "云端", "完成",
    ]);
  });

  it("sct_6_scrape_tab_stands_between_cloud_and_completed", () => {
    const { ball } = renderBubble({
      value: summary(),
      scrapeValue: scrape({ activeCount: 2 }),
    });
    const panel = openBubble(ball);
    const tabs = within(panel).getAllByRole("tab");
    expect(tabs.map((item) => item.textContent?.replace(/\d+/g, ""))).toEqual([
      "下载", "上传", "云端", "刮削", "完成",
    ]);
    expect(tab(panel, "刮削").querySelector(".mp-bubble-tab-badge")).toHaveTextContent("2");
  });

  it("sct_6_default_opening_uses_download_upload_cloud_scrape_completed_priority", () => {
    const cases: Array<{ value: QueueSummary; scrapeValue?: ScrapeSection; selected: string }> = [
      {
        value: summary({
          download: section({ activeCount: 1 }),
          upload: section({ activeCount: 1 }),
          cloud: section({ activeCount: 1 }),
          completedRows: [completedRow],
        }),
        scrapeValue: scrape(),
        selected: "下载",
      },
      {
        value: summary({
          upload: section({ activeCount: 1 }),
          cloud: section({ activeCount: 1 }),
          completedRows: [completedRow],
        }),
        scrapeValue: scrape(),
        selected: "上传",
      },
      {
        value: summary({
          cloud: section({ activeCount: 1 }),
          completedRows: [completedRow],
        }),
        scrapeValue: scrape(),
        selected: "云端",
      },
      {
        value: summary({ completedRows: [completedRow] }),
        scrapeValue: scrape({ activeCount: 0 }),
        selected: "刮削",
      },
      {
        value: summary({ completedRows: [completedRow] }),
        selected: "完成",
      },
      {
        value: summary(),
        selected: "云端",
      },
    ];

    for (const item of cases) {
      const { ball, view } = renderBubble({ value: item.value, scrapeValue: item.scrapeValue });
      expectSelected(openBubble(ball), item.selected);
      view.unmount();
    }
  });

  it("sct_6_default_opening_falls_back_to_the_last_tab", () => {
    vi.useFakeTimers();
    try {
      const ports = testPorts();
      const onScrapeAction = vi.fn();
      const onOpenFull = vi.fn();
      const view = render(bubbleElement({
        value: summary(), scrapeValue: scrape(), ports, onScrapeAction, onOpenFull,
      }));
      const ball = screen.getByRole("button", { name: /云下载，\d+ 个活动任务/ });
      const anchor = ball.closest(".mp-bubble-anchor")!;
      let panel = openBubble(ball);
      expectSelected(panel, "刮削");
      fireEvent.click(tab(panel, "上传"));
      expectSelected(panel, "上传");

      fireEvent.pointerLeave(anchor);
      act(() => { vi.advanceTimersByTime(200); });
      expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();

      view.rerender(bubbleElement({
        value: summary(), scrapeValue: undefined, ports, onScrapeAction, onOpenFull,
      }));
      panel = openBubble(ball);
      expectSelected(panel, "上传");
    } finally {
      vi.useRealTimers();
    }
  });

  it("sct_6_scrape_has_no_remove_or_clear_and_never_calls_transfer_ports", () => {
    const { ball, ports, onScrapeAction } = renderBubble({
      value: summary({
        completedRows: [completedRow],
        completedHiddenFolderCount: 2,
      }),
      scrapeValue: scrape({ action: "stop" }),
    });
    const panel = openBubble(ball);
    expectSelected(panel, "刮削");
    expect(panel.querySelectorAll(".mp-bubble-row-remove")).toHaveLength(0);
    expect(within(panel).queryByRole("button", { name: /移除任务/ })).toBeNull();
    expect(within(panel).queryByRole("button", { name: "清除…" })).toBeNull();

    fireEvent.click(within(panel).getByRole("button", { name: "停止" }));
    expect(onScrapeAction).toHaveBeenCalledExactlyOnceWith("stop");
    expect(ports.cloudPort.removeTask).not.toHaveBeenCalled();
    expect(ports.cloudPort.clearTasks).not.toHaveBeenCalled();
    expect(ports.transferPort.removeRecords).not.toHaveBeenCalled();
    expect(ports.folderJobsPort.controlUploadFolders).not.toHaveBeenCalled();
  });

  it("sct_6_scrape_going_away_selects_completed_in_the_same_render", () => {
    const ports = testPorts();
    const onScrapeAction = vi.fn();
    const onOpenFull = vi.fn();
    const value = summary({ completedRows: [completedRow] });
    const view = render(bubbleElement({
      value, scrapeValue: scrape(), ports, onScrapeAction, onOpenFull,
    }));
    const ball = screen.getByRole("button", { name: /云下载，\d+ 个活动任务/ });
    let panel = openBubble(ball);
    expectSelected(panel, "刮削");

    view.rerender(bubbleElement({
      value, scrapeValue: undefined, ports, onScrapeAction, onOpenFull,
    }));
    panel = screen.getByRole("region", { name: "传输摘要" });
    expect(within(panel).queryByRole("tab", { name: "刮削" })).toBeNull();
    expectSelected(panel, "完成");
    expect(within(panel).getByText(completedRow.name)).toBeVisible();
  });

  it("sct_6_scrape_active_count_is_added_to_the_ball_and_its_label_and_tab_badge", () => {
    const { ball } = renderBubble({
      value: summary({
        download: section({ activeCount: 1 }),
        upload: section({ activeCount: 2 }),
        cloud: section({ activeCount: 3 }),
      }),
      scrapeValue: scrape({ activeCount: 4 }),
    });
    expect(ball).toHaveAccessibleName("云下载，10 个活动任务");
    expect(ball).toHaveAttribute("data-badge", "true");
    expect(ball.querySelector(".mp-bubble-badge")).toHaveTextContent("10");

    const panel = openBubble(ball);
    expect(tab(panel, "刮削").querySelector(".mp-bubble-tab-badge")).toHaveTextContent("4");
  });

  it.each([
    {
      phase: "reading",
      overrides: { phase: "reading", done: 0, total: 2879, matched: 0, unmatched: 0, action: "stop" },
      primary: "正在读取",
      secondary: null,
      progress: "indeterminate",
      footer: "共 2,879 部",
    },
    {
      phase: "looking",
      overrides: { phase: "looking", done: 812, total: 2879, matched: 640, unmatched: 31, action: "stop" },
      primary: "正在查找 812 / 2,879",
      secondary: "已匹配 640 部 · 未匹配 31 部",
      progress: 28,
      footer: "共 2,879 部",
    },
    {
      phase: "waiting",
      overrides: {
        phase: "waiting", done: 2879, total: 2879, matched: 640, unmatched: 31, activeCount: 0, action: "discard",
      },
      primary: "查找完成 2,879 部",
      secondary: "已匹配 640 部 · 未匹配 31 部",
      progress: null,
      footer: "共 2,879 部",
    },
    {
      phase: "writing",
      overrides: {
        phase: "writing", done: 12, total: 40, matched: 32, unmatched: 8, action: "stop_writing",
      },
      primary: "正在写入 12 / 40",
      secondary: null,
      progress: 30,
      footer: "共 40 部",
    },
  ] as const)("sct_6_phase_$phase_renders_copy_progress_and_list", ({
    overrides, primary, secondary, progress, footer,
  }) => {
    const { ball } = renderBubble({
      value: summary(),
      scrapeValue: scrape(overrides),
    });
    const panel = openBubble(ball);
    const metrics = panel.querySelector(".mp-bubble-metrics")!;
    expect(metrics.querySelector("span")).toHaveTextContent(primary);
    if (secondary === null) expect(metrics.querySelector("small")).toBeNull();
    else expect(metrics.querySelector("small")).toHaveTextContent(secondary);

    const bar = within(panel).queryByRole("progressbar");
    if (progress === null) {
      expect(bar).toBeNull();
    } else if (progress === "indeterminate") {
      expect(bar).toHaveClass("mp-progress--indeterminate");
      expect(bar).not.toHaveAttribute("aria-valuenow");
    } else {
      expect(bar).toHaveAttribute("aria-valuenow", String(progress));
    }
    expect(panel.querySelector(".mp-bubble-actions-count")).toHaveTextContent(footer);
    expect(within(panel).getByText("ABP-118 · 影库示例作品 19")).toBeVisible();
    expect(within(panel).getByText("查找中")).toBeVisible();
  });

  it.each([
    ["stop", "停止"],
    ["stop_writing", "停止写入"],
    ["discard", "放弃结果"],
  ] as const)("sct_6_action_%s_closes_the_panel_then_notifies", (action, label) => {
    const onScrapeAction = vi.fn((received: ScrapeSection["action"]) => {
      expect(received).toBe(action);
      expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
    });
    const { ball } = renderBubble({
      value: summary(),
      scrapeValue: scrape({ action }),
      onScrapeAction,
    });
    const panel = openBubble(ball);
    expect(within(panel).queryByRole("button", { name: "清除…" })).toBeNull();
    fireEvent.click(within(panel).getByRole("button", { name: label }));
    expect(onScrapeAction).toHaveBeenCalledExactlyOnceWith(action);
    expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
  });

  it("sct_6_scrape_rows_show_each_state_word_and_at_most_fifty_newest_rows", () => {
    const states: Array<[ScrapeRowState, string]> = [
      ["queued", "排队中"],
      ["running", "查找中"],
      ["matched", "已匹配"],
      ["ambiguous", "待选择"],
      ["not_found", "未匹配"],
      ["failed", "查找失败"],
      ["write_waiting", "等待写入"],
      ["writing", "写入中"],
      ["written", "已写入"],
    ];
    const cappedRows = Array.from({ length: 55 }, (_, index) => ({
      folderId: `f-${index}`,
      name: `作品 ${index}`,
      state: "queued" as const,
    }));
    const { ball } = renderBubble({
      value: summary(),
      scrapeValue: scrape({
        recent: [
          ...states.map(([state], index) => ({ folderId: `state-${index}`, name: `状态 ${index}`, state })),
          ...cappedRows,
        ],
      }),
    });
    const panel = openBubble(ball);
    const rows = [...panel.querySelectorAll(".mp-bubble-recent-row")];
    expect(rows).toHaveLength(50);
    expect(rows.slice(0, states.length).map((row) => row.querySelector(".mp-bubble-row-meta")?.textContent))
      .toEqual(states.map(([, word]) => word));
    expect(rows[50]).toBeUndefined();
    expect(within(panel).getByText("状态 0")).toBeVisible();
    expect(within(panel).getByText("作品 40")).toBeVisible();
    expect(within(panel).queryByText("作品 41")).toBeNull();
  });

  it("sct_6_arrow_keys_home_and_end_walk_only_the_shown_tabs", () => {
    const first = renderBubble({
      value: summary(),
      scrapeValue: scrape(),
    });
    const panel = openBubble(first.ball);
    const expectSelectedAndFocused = (name: string) => {
      const item = tab(panel, name);
      expect(item).toHaveAttribute("aria-selected", "true");
      expect(item).toHaveFocus();
    };
    tab(panel, "刮削").focus();
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expectSelectedAndFocused("完成");
    fireEvent.keyDown(document.activeElement!, { key: "Home" });
    expectSelectedAndFocused("下载");
    fireEvent.keyDown(document.activeElement!, { key: "End" });
    expectSelectedAndFocused("完成");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
    expectSelectedAndFocused("刮削");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
    expectSelectedAndFocused("云端");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expectSelectedAndFocused("刮削");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expectSelectedAndFocused("完成");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expectSelectedAndFocused("下载");
    first.view.unmount();

    const second = renderBubble({
      value: summary({ completedRows: [completedRow] }),
    });
    const noScrapePanel = openBubble(second.ball);
    const expectNoScrapeSelectedAndFocused = (name: string) => {
      const item = tab(noScrapePanel, name);
      expect(item).toHaveAttribute("aria-selected", "true");
      expect(item).toHaveFocus();
    };
    tab(noScrapePanel, "完成").focus();
    fireEvent.keyDown(document.activeElement!, { key: "ArrowRight" });
    expectNoScrapeSelectedAndFocused("下载");
    fireEvent.keyDown(document.activeElement!, { key: "ArrowLeft" });
    expectNoScrapeSelectedAndFocused("完成");
    fireEvent.keyDown(document.activeElement!, { key: "Home" });
    expectNoScrapeSelectedAndFocused("下载");
    fireEvent.keyDown(document.activeElement!, { key: "End" });
    expectNoScrapeSelectedAndFocused("完成");
  });

  it("sct_6_full_transfers_on_scrape_calls_on_open_full_with_scrape", () => {
    const onOpenFull = vi.fn();
    const { ball } = renderBubble({
      value: summary(),
      scrapeValue: scrape(),
      onOpenFull,
    });
    const panel = openBubble(ball);
    fireEvent.click(within(panel).getByRole("button", { name: "完整传输" }));
    expect(onOpenFull).toHaveBeenCalledExactlyOnceWith("scrape");
    expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
  });
});
