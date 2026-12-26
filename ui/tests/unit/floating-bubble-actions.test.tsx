import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FloatingBubble } from "../../src/features/floating-bubble";
import type {
  QueueSectionSummary,
  QueueSummary,
  QueueSummaryItem,
} from "../../src/domain/queues";

const sessionId = "session-1";

const row = (
  source: QueueSummaryItem["source"],
  taskId: string,
  name: string,
  state: string,
  progressPercent?: number,
): QueueSummaryItem => ({ source, taskId, name, state, progressPercent });

const section = (overrides: Partial<QueueSectionSummary> = {}): QueueSectionSummary => ({
  activeCount: 0, completedCount: 0, failedCount: 0, recent: [], ...overrides,
});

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

function activeRows(kind: "download" | "upload" | "cloud", count: number, state = "running") {
  const prefix = kind === "download" ? "d" : kind === "upload" ? "u" : "c";
  return Array.from({ length: count }, (_, index) =>
    row(kind, `${prefix}${index}`, `${kind}任务-${index}.bin`, state, 40));
}

function ports() {
  return {
    cloudPort: {
      removeTask: vi.fn().mockResolvedValue(true),
      clearTasks: vi.fn().mockResolvedValue({ cleared: 3 }),
    },
    transferPort: {
      removeRecords: vi.fn().mockResolvedValue({ removed: [], retained: [] }),
    },
  };
}

function mount(value: QueueSummary = summary(), extra: { cloudPort?: Record<string, unknown>; transferPort?: Record<string, unknown> } = {}) {
  const handlers = ports();
  const onOpenCreate = vi.fn();
  const onOpenFull = vi.fn();
  const onOpenFailed = vi.fn();
  const onChanged = vi.fn();
  const onError = vi.fn();
  const view = render(
    <FloatingBubble sessionId={sessionId} summary={value} canRemoveCloud
      onOpenCreate={onOpenCreate} onOpenFull={onOpenFull} onOpenFailed={onOpenFailed}
      onChanged={onChanged} onError={onError}
      cloudPort={{ ...handlers.cloudPort, ...(extra.cloudPort ?? {}) }}
      transferPort={{ ...handlers.transferPort, ...(extra.transferPort ?? {}) }} />,
  );
  const ball = screen.getByRole("button", { name: /云下载，\d+ 个活动任务/ });
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  const panel = screen.getByRole("region", { name: "传输摘要" });
  return { view, panel, ball, onOpenCreate, onOpenFull, onOpenFailed, onChanged, onError, ...handlers };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

const tab = (panel: HTMLElement, name: string) => within(panel).getByRole("tab", { name });

const expectSelected = async (panel: HTMLElement, name: string) => {
  await waitFor(() => expect(tab(panel, name)).toHaveAttribute("aria-selected", "true"));
};

describe("BUB-3-01 four tabs and smart default", () => {
  it("bub_3_01_four_tabs_and_smart_default_active_tab", async () => {
    const first = mount(summary({
      download: section({ activeCount: 2, recent: activeRows("download", 2) }),
      upload: section({ activeCount: 1, recent: activeRows("upload", 1) }),
      cloud: section({ activeCount: 3, recent: activeRows("cloud", 3) }),
      completedRows: [row("download", "done", "已完成记录.mkv", "completed")],
    }));
    const tabs = within(first.panel).getAllByRole("tab");
    expect(tabs).toHaveLength(4);
    expect(tabs.map((item) => item.textContent?.replace(/\d+/g, ""))).toEqual([
      "下载", "上传", "云端", "完成",
    ]);
    // Highest-priority active queue wins on open.
    await expectSelected(first.panel, "下载");
    expect(tab(first.panel, "下载")).toHaveTextContent("2");
    expect(tab(first.panel, "上传")).toHaveTextContent("1");
    expect(tab(first.panel, "云端")).toHaveTextContent("3");
    // Arrow keys still walk the tablist in order.
    tab(first.panel, "下载").focus();
    fireEvent.keyDown(tab(first.panel, "下载"), { key: "ArrowRight" });
    await expectSelected(first.panel, "上传");
    fireEvent.keyDown(tab(first.panel, "上传"), { key: "ArrowRight" });
    await expectSelected(first.panel, "云端");
    fireEvent.keyDown(tab(first.panel, "云端"), { key: "ArrowRight" });
    await expectSelected(first.panel, "完成");
    fireEvent.keyDown(tab(first.panel, "完成"), { key: "ArrowRight" });
    await expectSelected(first.panel, "下载");
    first.view.unmount();

    const uploadOnly = mount(summary({
      download: section({ activeCount: 0 }),
      upload: section({ activeCount: 2, recent: activeRows("upload", 2) }),
      cloud: section({ activeCount: 1, recent: activeRows("cloud", 1) }),
    }));
    await expectSelected(uploadOnly.panel, "上传");
    uploadOnly.view.unmount();

    const cloudOnly = mount(summary({
      cloud: section({ activeCount: 2, recent: activeRows("cloud", 2) }),
    }));
    await expectSelected(cloudOnly.panel, "云端");
    cloudOnly.view.unmount();

    const completedOnly = mount(summary({
      completedRows: [row("upload", "u-done", "已完成上传.pdf", "completed")],
    }));
    await expectSelected(completedOnly.panel, "完成");
    completedOnly.view.unmount();

    const idle = mount(summary());
    await expectSelected(idle.panel, "云端");
    idle.view.unmount();
  });
});

describe("BUB-3-02 lightweight rows", () => {
  it("hides checkboxes, reveals one remove action per row and keeps a footer summary", () => {
    const { panel } = mount(summary({
      cloud: section({ activeCount: 2, recent: activeRows("cloud", 2) }),
    }));
    expect(within(panel).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(panel).queryByRole("button", { name: "全选" })).toBeNull();
    expect(panel.querySelectorAll(".mp-bubble-recent-row")).toHaveLength(2);
    expect(within(panel).getByRole("button", { name: "移除任务 cloud任务-0.bin" })).toBeInTheDocument();
    expect(panel).toHaveTextContent("共 2 项任务");
    expect(within(panel).getByRole("button", { name: "清除…" })).toBeInTheDocument();
  });

  it("bub_3_02_completed_tab_hides_zero_failures_and_shows_aggregated_alert_when_failed", () => {
    const failed = mount(summary({
      cloud: section({ failedCount: 1 }),
      upload: section({ failedCount: 3 }),
      download: section({ failedCount: 2 }),
      completedRows: [
        row("download", "d-done", "已完成下载.mkv", "failed"),
        row("upload", "u-done", "已完成上传.pdf", "completed"),
        row("cloud", "c-done", "已完成云端.zip", "completed"),
      ],
    }));
    fireEvent.click(tab(failed.panel, "完成"));
    // The three static 已完成 X · 失败 0 rows are gone.
    expect(failed.panel.querySelectorAll(".mp-bubble-completed-row")).toHaveLength(0);
    expect(failed.panel.querySelectorAll(".mp-bubble-source")).toHaveLength(3);
    const alert = within(failed.panel).getByRole("button", { name: /6 项任务失败/ });
    expect(alert).toBeInTheDocument();
    fireEvent.click(alert);
    expect(failed.onOpenFailed).toHaveBeenCalledWith("download");
    failed.view.unmount();

    const healthy = mount(summary({
      completedRows: [row("upload", "u-done", "已完成上传.pdf", "completed")],
    }));
    fireEvent.click(tab(healthy.panel, "完成"));
    expect(within(healthy.panel).queryByRole("button", { name: /项任务失败/ })).toBeNull();
    expect(within(healthy.panel).getByRole("tab", { name: "完成" })).toHaveAttribute("aria-selected", "true");
    healthy.view.unmount();
  });
});

describe("BUB-3-03 destructive confirmations", () => {
  it("bub_3_03_clear_download_passes_delete_local_files_when_checked_and_false_by_default", async () => {
    const first = mount(summary({
      download: section({ activeCount: 2, recent: activeRows("download", 2) }),
    }));
    await expectSelected(first.panel, "下载");

    fireEvent.click(within(first.panel).getByRole("button", { name: "清除…" }));
    let dialog = screen.getByRole("dialog", { name: "清除下载任务？" });
    const local = within(dialog).getByRole("checkbox", { name: /同时删除已下载到本地的文件（2 个）/ });
    expect(local).not.toBeChecked();
    expect(within(dialog).queryByRole("checkbox", { name: "同时删除云盘文件" })).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(first.transferPort.removeRecords).toHaveBeenCalledTimes(1));
    expect(first.transferPort.removeRecords).toHaveBeenLastCalledWith({
      transferIds: ["d0", "d1"], deleteLocalFiles: false, expectedSessionId: sessionId,
    });
    expect(first.cloudPort.clearTasks).not.toHaveBeenCalled();
    first.view.unmount();

    // A fresh list (as the snapshot refresh supplies after the first clear) checks the destructive choice.
    const second = mount(summary({
      download: section({ activeCount: 2, recent: activeRows("download", 2) }),
    }));
    await expectSelected(second.panel, "下载");
    fireEvent.click(within(second.panel).getByRole("button", { name: "清除…" }));
    dialog = screen.getByRole("dialog", { name: "清除下载任务？" });
    const checked = within(dialog).getByRole("checkbox", { name: /同时删除已下载到本地的文件/ });
    fireEvent.click(checked);
    const destructive = within(dialog).getByRole("button", { name: "清除并删除文件" });
    expect(destructive).toHaveClass("mp-btn--danger-tint"); // CONS-R13: danger-tint secondary, not solid red
    fireEvent.click(destructive);
    await waitFor(() => expect(second.transferPort.removeRecords).toHaveBeenCalledTimes(1));
    expect(second.transferPort.removeRecords).toHaveBeenLastCalledWith({
      transferIds: ["d0", "d1"], deleteLocalFiles: true, expectedSessionId: sessionId,
    });
    second.view.unmount();
  });

  it("bub_3_03_upload_only_clear_never_shows_delete_local_files_option", async () => {
    const { panel, transferPort, view } = mount(summary({
      upload: section({ activeCount: 2, recent: activeRows("upload", 2) }),
    }));
    await expectSelected(panel, "上传");
    fireEvent.click(within(panel).getByRole("button", { name: "清除…" }));
    const dialog = screen.getByRole("dialog", { name: "清除上传任务？" });
    expect(within(dialog).queryAllByRole("checkbox")).toHaveLength(0);
    fireEvent.click(within(dialog).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledWith({
      transferIds: ["u0", "u1"], deleteLocalFiles: false, expectedSessionId: sessionId,
    }));
    view.unmount();
  });

  it("routes a single cloud row through removeTask with the cloud-file choice", async () => {
    const { panel, cloudPort, view } = mount(summary({
      cloud: section({ activeCount: 1, recent: activeRows("cloud", 1) }),
    }));
    fireEvent.click(within(panel).getByRole("button", { name: "移除任务 cloud任务-0.bin" }));
    const dialog = screen.getByRole("dialog", { name: "删除任务？" });
    expect(within(dialog).queryByRole("checkbox", { name: /已下载到本地/ })).toBeNull();
    fireEvent.click(within(dialog).getByRole("checkbox", { name: "同时删除云盘文件" }));
    fireEvent.click(within(dialog).getByRole("button", { name: "删除并清理文件" }));
    await waitFor(() => expect(cloudPort.removeTask).toHaveBeenCalledWith({
      expectedSessionId: sessionId, taskId: "c0", deleteFiles: true,
    }));
    view.unmount();
  });

  it("never deletes upload source files when removing a completed upload row", async () => {
    const { panel, transferPort, view } = mount(summary({
      completedRows: [row("upload", "u-done", "已完成上传.pdf", "completed")],
    }));
    await expectSelected(panel, "完成");
    fireEvent.click(within(panel).getByRole("button", { name: "移除任务 已完成上传.pdf" }));
    const dialog = screen.getByRole("dialog", { name: "删除任务？" });
    expect(within(dialog).queryAllByRole("checkbox")).toHaveLength(0);
    fireEvent.click(within(dialog).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledWith({
      transferIds: ["u-done"], deleteLocalFiles: false, expectedSessionId: sessionId,
    }));
    view.unmount();
  });

  it("keeps the panel open on mouseleave while a confirmation is visible", () => {
    vi.useFakeTimers();
    try {
      const view = render(
        <FloatingBubble sessionId={sessionId} summary={summary({
          cloud: section({ activeCount: 1, recent: activeRows("cloud", 1) }),
        })} canRemoveCloud {...ports()} onOpenCreate={vi.fn()} onOpenFull={vi.fn()} onOpenFailed={vi.fn()} />,
      );
      const ball = screen.getByRole("button", { name: /云下载，1 个活动任务/ });
      const anchor = ball.closest(".mp-bubble-anchor")!;
      fireEvent.pointerEnter(anchor);
      const panel = screen.getByRole("region", { name: "传输摘要" });
      fireEvent.click(within(panel).getByRole("button", { name: "移除任务 cloud任务-0.bin" }));
      fireEvent.pointerLeave(anchor);
      vi.advanceTimersByTime(1_000);
      expect(screen.getByRole("dialog", { name: "删除任务？" })).toBeInTheDocument();
      expect(screen.getByRole("region", { name: "传输摘要" })).toBe(panel);
      view.unmount();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("UI-65 an action that opens a page", () => {
  it.each([
    ["完整传输", "下载", (opened: ReturnType<typeof mount>) => expect(opened.onOpenFull).toHaveBeenCalledExactlyOnceWith("download")],
    [/项任务失败/, "完成", (opened: ReturnType<typeof mount>) => expect(opened.onOpenFailed).toHaveBeenCalledExactlyOnceWith("download")],
  ] as const)("UI-65 %s closes the panel, and the next hover opens it again", (name, from, opensThePage) => {
    const opened = mount(summary({ download: section({ activeCount: 1, failedCount: 1, recent: activeRows("download", 1) }) }));
    fireEvent.click(tab(opened.panel, from));
    fireEvent.click(within(opened.panel).getByRole("button", { name }));
    opensThePage(opened);
    expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
    fireEvent.pointerEnter(opened.ball.closest(".mp-bubble-anchor")!);
    expect(screen.getByRole("region", { name: "传输摘要" })).toBeVisible();
  });
});

describe("LC-38 UX-01 optimistic removal in the bubble panel", () => {
  it("LC-38 removes a cloud row and closes the card in the same frame, then restores it on failure", async () => {
    const pending = deferred<boolean>();
    const value = summary({ cloud: section({ activeCount: 1, recent: activeRows("cloud", 1) }) });
    const { panel, onError, view, ball } = mount(value, { cloudPort: { removeTask: vi.fn(() => pending.promise) } });
    await expectSelected(panel, "云端");
    expect(ball).toHaveAttribute("data-badge", "true");
    fireEvent.click(within(panel).getByRole("button", { name: "移除任务 cloud任务-0.bin" }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "删除任务？" })).getByRole("button", { name: "确定" }));
    // Same frame: the card is gone and the row has left the list before the port answers.
    expect(screen.queryByRole("dialog", { name: "删除任务？" })).toBeNull();
    expect(within(panel).queryByRole("button", { name: "移除任务 cloud任务-0.bin" })).toBeNull();
    expect(ball).toHaveAttribute("data-badge", "false");
    pending.reject({ code: "cloud_remove_failed", messageKey: "cloud.remove_failed", retry: "manual" });
    await waitFor(() => expect(within(panel).getByRole("button", { name: "移除任务 cloud任务-0.bin" })).toBeInTheDocument());
    expect(onError).toHaveBeenCalledWith("移除任务记录失败，任务仍保留。");
    view.unmount();
  });

  it("LC-38 removes a download row and a upload row in the same frame and rolls back", async () => {
    for (const kind of ["download", "upload"] as const) {
      const pending = deferred<{ removed: string[]; retained: string[] }>();
      const rows = activeRows(kind, 1);
      const value = summary({ [kind]: section({ activeCount: 1, recent: rows }) });
      const { panel, onError, view } = mount(value, { transferPort: { removeRecords: vi.fn(() => pending.promise) } });
      await expectSelected(panel, kind === "download" ? "下载" : "上传");
      fireEvent.click(within(panel).getByRole("button", { name: `移除任务 ${rows[0]!.name}` }));
      fireEvent.click(within(screen.getByRole("dialog", { name: "删除任务？" })).getByRole("button", { name: "确定" }));
      expect(screen.queryByRole("dialog", { name: "删除任务？" })).toBeNull();
      expect(within(panel).queryByRole("button", { name: `移除任务 ${rows[0]!.name}` })).toBeNull();
      pending.reject({ code: "network_failed", messageKey: "ipc.failed", retry: "manual" });
      await waitFor(() => expect(within(panel).getByRole("button", { name: `移除任务 ${rows[0]!.name}` })).toBeInTheDocument());
      expect(onError).toHaveBeenCalledWith("暂时无法与桌面应用通信，请重试。");
      view.unmount();
    }
  });

  it("LC-38 清除… closes the card and clears the rows in the same frame, then restores them on failure", async () => {
    const pending = deferred<{ cleared: number }>();
    const value = summary({ cloud: section({ activeCount: 2, recent: activeRows("cloud", 2) }) });
    const { panel, onError, view } = mount(value, { cloudPort: { clearTasks: vi.fn(() => pending.promise) } });
    await expectSelected(panel, "云端");
    fireEvent.click(within(panel).getByRole("button", { name: "清除…" }));
    fireEvent.click(within(screen.getByRole("dialog", { name: "清除云端任务？" })).getByRole("button", { name: "确定" }));
    expect(screen.queryByRole("dialog", { name: "清除云端任务？" })).toBeNull();
    expect(panel.querySelectorAll(".mp-bubble-recent-row")).toHaveLength(0);
    pending.reject({});
    await waitFor(() => expect(panel.querySelectorAll(".mp-bubble-recent-row")).toHaveLength(2));
    expect(onError).toHaveBeenCalledWith("清除任务失败，请重试。");
    view.unmount();
  });
});

describe("BUB-3-01 shared segmented tabs", () => {
  it("bubble_tabs_use_shared_segmented_component", () => {
    const { panel, view } = mount(summary({
      cloud: section({ activeCount: 2, recent: activeRows("cloud", 2) }),
      upload: section({ activeCount: 1, recent: activeRows("upload", 1) }),
    }));
    const root = within(panel).getByRole("tablist");
    expect(root).toHaveClass("mp-bubble-tabs", "mp-segmented", "mp-segmented--sm", "mp-segmented--tabs");
    const tabs = within(panel).getAllByRole("tab");
    expect(tabs).toHaveLength(4);
    for (const item of tabs) expect(item).toHaveClass("mp-segmented-item", "mp-bubble-tab");
    expect(within(panel).getByRole("tab", { name: "云端" })).toHaveTextContent("2");
    view.unmount();
  });
});
