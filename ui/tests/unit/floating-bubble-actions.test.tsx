import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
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
): QueueSummaryItem => ({ source, taskId, name, state });

const section = (overrides: Partial<QueueSectionSummary> = {}): QueueSectionSummary => ({
  activeCount: 0, completedCount: 0, failedCount: 0, recent: [], ...overrides,
});

/** A summary whose every tab carries far more than the old 3-row cap. */
function bigSummary(overrides: Partial<QueueSummary> = {}): QueueSummary {
  return {
    sessionId,
    cloud: section({
      activeCount: 6, completedCount: 4, failedCount: 1, unresolvedCount: 1,
      transferredBytes: 512, totalBytes: 2048,
      recent: Array.from({ length: 6 }, (_, i) =>
        row("cloud", `c${i}`, `云下载任务-${i}.mkv`, "running")),
    }),
    upload: section({
      activeCount: 5, completedCount: 2, failedCount: 3,
      recent: Array.from({ length: 5 }, (_, i) =>
        row("upload", `u${i}`, `上传任务-${i}.pdf`, "queued")),
    }),
    download: section({ activeCount: 0, completedCount: 5, failedCount: 2 }),
    completedRows: [
      row("cloud", "c-done", "已完成云任务.zip", "completed"),
      row("upload", "u-done", "已完成上传.pdf", "completed"),
      row("download", "d-done", "已完成下载.mkv", "failed"),
    ],
    ...overrides,
  };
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

function openBubble(summary = bigSummary(), extra: Record<string, unknown> = {}) {
  const handlers = ports();
  render(
    <FloatingBubble sessionId={sessionId} summary={summary} canRemoveCloud
      onOpenCreate={vi.fn()} onOpenFull={vi.fn()} onOpenFailed={vi.fn()}
      {...handlers} {...extra} />,
  );
  const ball = screen.getByRole("button", { name: "云下载，11 个活动任务" });
  fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!);
  const panel = screen.getByRole("region", { name: "传输摘要" });
  return { panel, ball, onChanged: extra.onChanged, ...handlers };
}

const checkboxFor = (name: string) =>
  screen.getByRole("checkbox", { name: `选择任务 ${name}` });

describe("BUB-2a full scrollable lists", () => {
  it("renders every cloud row instead of only the first three", () => {
    const { panel } = openBubble();
    const list = panel.querySelector(".mp-bubble-list");
    expect(list).not.toBeNull();
    for (let i = 0; i < 6; i += 1) {
      expect(panel).toHaveTextContent(`云下载任务-${i}.mkv`);
    }
    expect(panel.querySelectorAll(".mp-bubble-recent-row")).toHaveLength(6);
  });

  it("lists the full upload queue too", () => {
    const { panel } = openBubble();
    fireEvent.click(within(panel).getByRole("tab", { name: "本地上传" }));
    expect(panel.querySelectorAll(".mp-bubble-recent-row")).toHaveLength(5);
  });

  it("merges completed/failed rows across all three queues with source badges", async () => {
    const { panel } = openBubble();
    // The panel's MutationObserver reacts to its own DOM, so settle it inside
    // act() before asserting.
    await act(async () => {
      fireEvent.click(within(panel).getByRole("tab", { name: "已完成" }));
    });
    // The failed-count quick jumps survive the new list.
    expect(within(panel).getByRole("button", { name: "1 项失败" })).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "3 项失败" })).toBeInTheDocument();
    expect(within(panel).getByRole("button", { name: "2 项失败" })).toBeInTheDocument();
    expect(panel).toHaveTextContent("已完成云任务.zip");
    expect(panel).toHaveTextContent("已完成上传.pdf");
    expect(panel).toHaveTextContent("已完成下载.mkv");
    const badges = [...panel.querySelectorAll(".mp-bubble-source")];
    expect(badges.map((badge) => badge.textContent)).toEqual(["云下载", "本地上传", "本地下载"]);
  });
});

describe("BUB-2b multi-select", () => {
  it("selects rows individually and counts them", () => {
    const { panel } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(checkboxFor("云下载任务-2.mkv"));
    expect(checkboxFor("云下载任务-0.mkv")).toBeChecked();
    expect(checkboxFor("云下载任务-1.mkv")).not.toBeChecked();
    expect(panel).toHaveTextContent("已选 2 项");
    expect(within(panel).getByRole("button", { name: "删除任务" })).toBeEnabled();
  });

  it("select-all then clear-selection round-trips", () => {
    const { panel } = openBubble();
    fireEvent.click(within(panel).getByRole("button", { name: "全选" }));
    expect(panel.querySelectorAll(".mp-bubble-recent-row[data-selected='true']")).toHaveLength(6);
    fireEvent.click(within(panel).getByRole("button", { name: "取消选择" }));
    expect(panel.querySelectorAll(".mp-bubble-recent-row[data-selected='true']")).toHaveLength(0);
  });

  it("keeps the panel open on mouseleave while a row is selected", () => {
    vi.useFakeTimers();
    try {
      const { panel, ball } = openBubble();
      fireEvent.click(checkboxFor("云下载任务-1.mkv"));
      const anchor = ball.closest(".mp-bubble-anchor")!;
      act(() => { fireEvent.pointerLeave(anchor); });
      act(() => { vi.advanceTimersByTime(1_000); });
      expect(screen.queryByRole("region", { name: "传输摘要" })).toBe(panel);
    } finally {
      vi.useRealTimers();
    }
  });

  it("still auto-closes on mouseleave with nothing selected", () => {
    vi.useFakeTimers();
    try {
      const { ball } = openBubble();
      const anchor = ball.closest(".mp-bubble-anchor")!;
      act(() => { fireEvent.pointerLeave(anchor); });
      act(() => { vi.advanceTimersByTime(1_000); });
      expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("clears the selection when the tab changes", () => {
    const { panel } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(within(panel).getByRole("tab", { name: "本地上传" }));
    expect(panel).not.toHaveTextContent("已选 1 项");
    expect(panel.querySelectorAll("[data-selected='true']")).toHaveLength(0);
  });
});

describe("BUB-2c delete with 同时删除云盘文件", () => {
  beforeEach(() => { vi.clearAllMocks(); });

  it("asks for confirmation with the checkbox unchecked by default", () => {
    const { panel } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    const files = within(confirm).getByRole("checkbox", { name: "同时删除云盘文件" });
    expect(files).not.toBeChecked();
    // The panel stays pinned while the confirmation is open.
    expect(panel).toBeInTheDocument();
  });

  it("forwards deleteFiles:false for the default cloud delete", async () => {
    const { panel, cloudPort, transferPort } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(cloudPort.removeTask).toHaveBeenCalledTimes(1));
    expect(cloudPort.removeTask).toHaveBeenCalledWith({
      expectedSessionId: sessionId, taskId: "c0", deleteFiles: false,
    });
    expect(transferPort.removeRecords).not.toHaveBeenCalled();
  });

  it("forwards deleteFiles:true when「同时删除云盘文件」is ticked", async () => {
    const { panel, cloudPort } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(checkboxFor("云下载任务-3.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    fireEvent.click(within(confirm).getByRole("checkbox", { name: "同时删除云盘文件" }));
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(cloudPort.removeTask).toHaveBeenCalledTimes(2));
    expect(cloudPort.removeTask.mock.calls.map(([input]) => input)).toEqual([
      { expectedSessionId: sessionId, taskId: "c0", deleteFiles: true },
      { expectedSessionId: sessionId, taskId: "c3", deleteFiles: true },
    ]);
  });

  it("routes local rows through removeRecords without touching local files", async () => {
    const { panel, cloudPort, transferPort } = openBubble();
    fireEvent.click(within(panel).getByRole("tab", { name: "已完成" }));
    fireEvent.click(checkboxFor("已完成上传.pdf"));
    fireEvent.click(checkboxFor("已完成下载.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    expect(confirm).toHaveTextContent("其中 2 项为本地任务，仅移除记录。");
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledTimes(1));
    expect(transferPort.removeRecords).toHaveBeenCalledWith({
      transferIds: ["u-done", "d-done"], deleteLocalFiles: false, expectedSessionId: sessionId,
    });
    expect(cloudPort.removeTask).not.toHaveBeenCalled();
  });

  it("mixes both sources for a merged selection", async () => {
    const { panel, cloudPort, transferPort } = openBubble();
    fireEvent.click(within(panel).getByRole("tab", { name: "已完成" }));
    fireEvent.click(checkboxFor("已完成云任务.zip"));
    fireEvent.click(checkboxFor("已完成下载.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    fireEvent.click(within(confirm).getByRole("checkbox", { name: "同时删除云盘文件" }));
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(cloudPort.removeTask).toHaveBeenCalledTimes(1));
    expect(cloudPort.removeTask).toHaveBeenCalledWith({
      expectedSessionId: sessionId, taskId: "c-done", deleteFiles: true,
    });
    expect(transferPort.removeRecords).toHaveBeenCalledWith({
      transferIds: ["d-done"], deleteLocalFiles: false, expectedSessionId: sessionId,
    });
  });

  it("cancel closes the confirmation without calling any port", () => {
    const { panel, cloudPort, transferPort } = openBubble();
    fireEvent.click(checkboxFor("云下载任务-0.mkv"));
    fireEvent.click(within(panel).getByRole("button", { name: "删除任务" }));
    const confirm = screen.getByRole("alertdialog", { name: "删除所选任务？" });
    fireEvent.click(within(confirm).getByRole("button", { name: "取消" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(cloudPort.removeTask).not.toHaveBeenCalled();
    expect(transferPort.removeRecords).not.toHaveBeenCalled();
    // Selection survived, so the panel is still pinned and ready to retry.
    expect(panel).toHaveTextContent("已选 1 项");
  });
});

describe("BUB-2d 全部清除", () => {
  it("clears the cloud tab through clearTasks with the active scope", async () => {
    const { panel, cloudPort, onChanged } = openBubble(bigSummary(), {
      onChanged: vi.fn(),
    });
    fireEvent.click(within(panel).getByRole("button", { name: "全部清除" }));
    const confirm = screen.getByRole("alertdialog", { name: "清除云下载任务？" });
    const files = within(confirm).getByRole("checkbox", { name: "同时删除云盘文件" });
    expect(files).not.toBeChecked();
    fireEvent.click(within(confirm).getByRole("checkbox", { name: "同时删除云盘文件" }));
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(cloudPort.clearTasks).toHaveBeenCalledTimes(1));
    expect(cloudPort.clearTasks).toHaveBeenCalledWith({
      expectedSessionId: sessionId, scope: "active", deleteFiles: true,
    });
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it("clears the completed tab through the completed scope plus local records", async () => {
    const { panel, cloudPort, transferPort } = openBubble();
    fireEvent.click(within(panel).getByRole("tab", { name: "已完成" }));
    fireEvent.click(within(panel).getByRole("button", { name: "全部清除" }));
    const confirm = screen.getByRole("alertdialog", { name: "清除已完成任务？" });
    fireEvent.click(within(confirm).getByRole("button", { name: "确定" }));
    await waitFor(() => expect(cloudPort.clearTasks).toHaveBeenCalledTimes(1));
    expect(cloudPort.clearTasks).toHaveBeenCalledWith({
      expectedSessionId: sessionId, scope: "completed", deleteFiles: false,
    });
    await waitFor(() => expect(transferPort.removeRecords).toHaveBeenCalledTimes(1));
    expect(transferPort.removeRecords).toHaveBeenCalledWith({
      transferIds: ["u-done", "d-done"], deleteLocalFiles: false, expectedSessionId: sessionId,
    });
  });

  it("keeps 全部清除 read-only when no port is wired", () => {
    const { panel } = openBubble(bigSummary(), { cloudPort: undefined, transferPort: undefined });
    expect(within(panel).queryByRole("button", { name: "全部清除" })).toBeNull();
    expect(within(panel).queryByRole("button", { name: "全选" })).toBeNull();
  });
});
