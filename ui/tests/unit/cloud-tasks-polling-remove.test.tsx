import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { expectStepsAside } from "./helpers/stepsAside";
import { CloudTasksPage } from "../../src/features/cloud-downloads";
import type { IconName } from "../../src/components";
import type {
  CloudPage,
  CloudPort,
  CloudSnapshot,
  CloudTask,
} from "../../src/features/cloud-downloads";

const sessionId = "session-1";

const task = (overrides: Partial<CloudTask> & Pick<CloudTask, "taskId">): CloudTask => ({
  kind: "url",
  state: "running",
  fileName: "任务.bin",
  sizeBytes: 1024,
  progressPermille: 400,
  errorCode: null,
  ...overrides,
});

const snapshot = (revision: number, overrides: Partial<CloudSnapshot> = {}): CloudSnapshot => ({
  sessionId,
  revision,
  polling: true,
  unavailable: false,
  active: [],
  unresolved: [],
  completedCount: 0,
  failedCount: 0,
  transferredBytes: 0,
  totalBytes: 0,
  ...overrides,
});

function fakeCloud(pages: CloudPage | (() => CloudPage), overrides: Partial<CloudPort> = {}) {
  const listTasks = vi.fn().mockImplementation(() =>
    Promise.resolve(typeof pages === "function" ? pages() : pages));
  const port: CloudPort = {
    pickTorrent: vi.fn(),
    precheck: vi.fn(),
    createTasks: vi.fn(),
    reconcileSubmission: vi.fn().mockResolvedValue({ operationId: "op-1", outcome: "confirmed", taskId: "task-new" }),
    listTasks,
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockImplementation(({ enabled }: { enabled: boolean }) => Promise.resolve({ enabled })),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn(),
    ...overrides,
  };
  return { port, listTasks };
}

function renderPage(port: CloudPort, snap: CloudSnapshot | null, options: {
  canCreate?: boolean; canRemove?: boolean; canReconcile?: boolean; initialFilter?: "active" | "completed" | "failed";
  onPublishFeedback?: (message: string, icon?: IconName) => void;
} = {}) {
  const onNewTask = vi.fn();
  const view = render(
    <CloudTasksPage
      sessionId={sessionId}
      port={port}
      snapshot={snap}
      snapshotError={null}
      canCreate={options.canCreate ?? true}
      canRemove={options.canRemove ?? true}
      canReconcile={options.canReconcile ?? true}
      initialFilter={options.initialFilter}
      refreshToken={0}
      onNewTask={onNewTask}
      onSessionChanged={vi.fn()}
      onPublishFeedback={options.onPublishFeedback}
    />,
  );
  return { view, onNewTask };
}

it("appends cursor pages and keeps stop watching separate from removal", async () => {
  const page: CloudPage = {
    tasks: [
      task({ taskId: "cloud-1", fileName: "进行中.mkv", state: "running" }),
      task({ taskId: "cloud-2", fileName: "排队.zip", state: "queued" }),
      task({ taskId: "cloud-3", fileName: "已完成.mp4", state: "completed" }),
    ],
    nextCursor: "3",
    pending: [],
  };
  const { port, listTasks } = fakeCloud(({ ...page }));
  listTasks.mockResolvedValueOnce(page).mockResolvedValue({
    tasks: [
      ...page.tasks,
      task({ taskId: "cloud-4", fileName: "已完成-2.mp4", state: "completed" }),
      task({ taskId: "cloud-5", fileName: "失败.bin", state: "failed", errorCode: "cloud_source_invalid" }),
    ],
    nextCursor: null,
    pending: [],
  });
  const publishFeedback = vi.fn();
  const { view } = renderPage(port, snapshot(1, {
    polling: true,
    active: [page.tasks[0]!, page.tasks[1]!],
    completedCount: 1,
    failedCount: 1,
    transferredBytes: 409,
    totalBytes: 1024,
  }), { onPublishFeedback: publishFeedback });
  const user = userEvent.setup();
  expect(await screen.findByText("已加载 3 项")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "加载更多" }));
  expect(await screen.findByText("已加载 5 项")).toBeVisible();
  expect(screen.queryByRole("button", { name: "加载更多" })).toBeNull();
  expect(listTasks).toHaveBeenLastCalledWith({ expectedSessionId: sessionId, cursor: "3" });
  expect(port.setPolling).not.toHaveBeenCalled();
  expect(screen.queryByRole("button", { name: "停止观察" })).toBeNull();
  view.rerender(
    <CloudTasksPage sessionId={sessionId} port={port} snapshot={snapshot(2, { polling: false })}
      snapshotError={null} canCreate canRemove canReconcile refreshToken={0}
      onNewTask={vi.fn()} onSessionChanged={vi.fn()} />,
  );
  expect(screen.getByText("已停止自动刷新。")).toBeVisible();
  await user.click(screen.getAllByRole("button", { name: "恢复自动刷新" })[0]!);
  expect(port.setPolling).toHaveBeenLastCalledWith({ expectedSessionId: sessionId, enabled: true });
  expect(port.removeTask).not.toHaveBeenCalled();
});

it("removes only the local record with confirmation, hides removed controls, and resubmits failures", async () => {
  const page: CloudPage = {
    tasks: [
      task({ taskId: "cloud-done", fileName: "已完成.mp4", state: "completed", kind: "torrent" }),
      task({ taskId: "cloud-failed", fileName: "失败.bin", state: "failed", errorCode: "cloud_source_invalid" }),
    ],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(() => page);
  const { view, onNewTask } = renderPage(port, snapshot(1, {
    active: [], completedCount: 1, failedCount: 1,
  }), { canRemove: false });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "已完成" }));
  expect(await screen.findByText("已完成.mp4")).toBeVisible();
  expect(screen.queryByRole("button", { name: "移除记录" })).toBeNull();
  await user.click(screen.getByRole("button", { name: "失败" }));
  const failedRow = (await screen.findByText("失败.bin")).closest("[data-task-id]") as HTMLElement;
  await user.click(within(failedRow).getByRole("button", { name: "重新提交" }));
  expect(onNewTask).toHaveBeenCalledTimes(1);
  expect(port.createTasks).not.toHaveBeenCalled();

  let answerRemove!: (removed: boolean) => void;
  port.removeTask = vi.fn().mockImplementation(() => new Promise<boolean>((resolve) => {
    answerRemove = resolve;
  }));
  view.rerender(
    <CloudTasksPage sessionId={sessionId} port={port} snapshot={snapshot(2, { completedCount: 1 })}
      snapshotError={null} canCreate canRemove canReconcile refreshToken={0}
      onNewTask={vi.fn()} onSessionChanged={vi.fn()} />,
  );
  await user.click(screen.getByRole("button", { name: "已完成" }));
  const completedRow = screen.getByText("已完成.mp4").closest("[data-task-id]") as HTMLElement;
  await user.click(within(completedRow).getByRole("button", { name: "移除记录 已完成.mp4" }));
  const dialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
  expect(within(dialog).getByText(/仅移除本地任务记录，不会删除云端文件，也不会停止云端下载。/)).toBeVisible();
  await user.click(within(dialog).getByRole("button", { name: "移除记录" }));
  expect(port.removeTask).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: sessionId, taskId: "cloud-done" });
  expect(screen.queryByRole("dialog", { name: "移除云任务记录？" })).toBeNull();
  expect(screen.queryByText("已完成.mp4")).toBeNull();
  page.tasks = page.tasks.filter((item) => item.taskId !== "cloud-done");
  await act(async () => { answerRemove(true); });
  expect(await screen.findByText("已移除任务记录。")).toBeVisible();
  await waitFor(() => expect(screen.queryByText("已完成.mp4")).toBeNull());
});

it("reconciles pending submissions by operation id and reloads when an active task vanishes", async () => {
  const active = task({ taskId: "cloud-live", fileName: "直播节目.mkv", state: "running" });
  let page: CloudPage = {
    tasks: [active],
    nextCursor: null,
    pending: [{ operationId: "op-1", lineIndex: 0 }],
  };
  const { port, listTasks } = fakeCloud(() => page);
  const { view } = renderPage(port, snapshot(1, { active: [active] }));
  const user = userEvent.setup();
  const pendingPanel = await screen.findByRole("region", { name: "待确认提交" });
  expect(within(pendingPanel).getByText("第 1 行")).toBeVisible();
  expect(screen.getByText("直播节目.mkv")).toBeVisible();
  page = { ...page, pending: [] };
  await user.click(within(pendingPanel).getByRole("button", { name: "核对状态" }));
  expect(port.reconcileSubmission).toHaveBeenCalledExactlyOnceWith({
    expectedSessionId: sessionId,
    operationId: "op-1",
  });
  expect(await screen.findByText("已核对，任务已创建。")).toBeVisible();
  await waitFor(() => expect(listTasks.mock.calls.length).toBeGreaterThanOrEqual(2));

  page = { tasks: [task({ taskId: "cloud-live", fileName: "直播节目.mkv", state: "outcome_unknown" })], nextCursor: null, pending: [] };
  const unknowns = page.tasks;
  const before = listTasks.mock.calls.length;
  act(() => {
    view.rerender(
      <CloudTasksPage sessionId={sessionId} port={port}
        snapshot={snapshot(2, { active: [], unresolved: unknowns })}
        snapshotError={null} canCreate canRemove canReconcile refreshToken={0}
        onNewTask={vi.fn()} onSessionChanged={vi.fn()} />,
    );
  });
  await waitFor(() => expect(listTasks.mock.calls.length).toBeGreaterThan(before));
  const unresolvedPanel = await screen.findByRole("region", { name: "待确认任务" });
  expect(within(unresolvedPanel).getByText("直播节目.mkv")).toBeVisible();
  expect(screen.queryByRole("button", { name: "移除记录" })).toBeNull();
});

it("G6 names the number of loaded tasks only beside rows", async () => {
  const { port } = fakeCloud({ tasks: [task({ taskId: "cloud-1", fileName: "已完成.mp4", state: "completed" })], nextCursor: null, pending: [] });
  renderPage(port, snapshot(1));
  expect(await screen.findByRole("heading", { name: "暂无进行中的云任务" })).toBeVisible();
  expect(screen.queryByText(/^已加载/)).toBeNull();
  await userEvent.click(screen.getByRole("button", { name: "已完成" }));
  expect(screen.getByRole("option")).toHaveTextContent("已完成.mp4");
  expect(screen.getByText("已加载 1 项")).toBeVisible();
});

it("UI-63 a page without rows loads the next one by itself, and the button only stands under rows", async () => {
  const pages: Record<string, CloudPage> = {
    first: { tasks: [], nextCursor: "2", pending: [] },
    2: { tasks: [task({ taskId: "done", fileName: "已完成.mp4", state: "completed" })], nextCursor: "3", pending: [] },
    3: { tasks: [task({ taskId: "running", fileName: "进行中.mkv" })], nextCursor: "4", pending: [] },
  };
  const listTasks = vi.fn(({ cursor }: { cursor?: string | null }) => Promise.resolve(pages[cursor ?? "first"]!));
  renderPage(fakeCloud(pages.first!, { listTasks }).port, snapshot(1));
  expect(await screen.findByText("进行中.mkv")).toBeVisible();
  expect(listTasks.mock.calls.map(([input]) => input.cursor)).toEqual([null, "2", "3"]);
  expect(screen.getByRole("button", { name: "加载更多" })).toBeVisible();
  expect(listTasks).toHaveBeenCalledTimes(3);
});

it("UI-63 it stops after five pages in a row, and the button or another filter starts the next five", async () => {
  const listTasks = vi.fn(({ cursor }: { cursor?: string | null }) =>
    Promise.resolve({ tasks: [], nextCursor: String(Number(cursor ?? 0) + 1), pending: [] } satisfies CloudPage));
  renderPage(fakeCloud({ tasks: [], nextCursor: null, pending: [] }, { listTasks }).port, snapshot(1));
  expect(await screen.findByText("暂无进行中的云任务")).toBeVisible();
  expect(listTasks).toHaveBeenCalledTimes(1 + 5);
  await userEvent.click(screen.getByRole("button", { name: "加载更多" }));
  await waitFor(() => expect(listTasks).toHaveBeenCalledTimes(1 + 5 + 5));
  expect(await screen.findByText("暂无进行中的云任务")).toBeVisible();
  expect(screen.getByRole("button", { name: "加载更多" })).toBeVisible();
  await userEvent.click(screen.getByRole("button", { name: "失败" }));
  expect(await screen.findByText("暂无失败的云任务")).toBeVisible();
  expect(listTasks).toHaveBeenCalledTimes(1 + 5 + 5 + 5);
});

it("A5 UI-63 a next page that fails ends the run and waits for the user", async () => {
  const listTasks = vi.fn().mockResolvedValueOnce({ tasks: [], nextCursor: "2", pending: [] })
    .mockRejectedValueOnce({ code: "network_failed", messageKey: "cloud.network_failed", retry: "manual" })
    .mockResolvedValue({ tasks: [task({ taskId: "running", fileName: "进行中.mkv" })], nextCursor: null, pending: [] });
  renderPage(fakeCloud({ tasks: [], nextCursor: null, pending: [] }, { listTasks }).port, snapshot(1));
  const retry = await screen.findByRole("button", { name: "重试下一页" });
  expect(screen.queryByText("暂无进行中的云任务")).toBeNull();
  expect(screen.queryByRole("button", { name: "加载更多" })).toBeNull();
  await userEvent.click(retry);
  expect(await screen.findByText("进行中.mkv")).toBeVisible();
  expect(listTasks).toHaveBeenCalledTimes(3);
});

it("lc126_cloud_task_remove_steps_aside", async () => {
  let rejectRemove!: (error: unknown) => void;
  const removeTask = vi.fn().mockImplementation(
    () => new Promise<boolean>((_, reject) => { rejectRemove = reject; }),
  );
  const doneTask = task({ taskId: "cloud-done", fileName: "待删除.mkv", state: "completed" });
  renderPage(
    fakeCloud({ tasks: [doneTask], nextCursor: null, pending: [] }, { removeTask }).port,
    snapshot(1, { completedCount: 1 }),
  );
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "已完成" }));
  const row = (await screen.findByText("待删除.mkv")).closest("[data-task-id]") as HTMLElement;
  await user.click(within(row).getByRole("button", { name: "移除记录 待删除.mkv" }));
  const dialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
  await expectStepsAside({
    confirm: () => {
      fireEvent.click(within(dialog).getByRole("button", { name: "移除记录" }));
    },
    fail: async () => {
      await act(async () => {
        rejectRemove({ code: "network_failed", messageKey: "cloud.network_failed", retry: "manual" });
      });
    },
    expectAfterFailure: () => {
      expect(screen.getByText("待删除.mkv")).toBeVisible();
    },
  });
});
