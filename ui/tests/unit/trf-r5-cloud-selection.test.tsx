import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { IconName } from "../../src/components";
import { CloudTasksPage } from "../../src/features/cloud-downloads";
import type {
  CloudPage,
  CloudPort,
  CloudSnapshot,
  CloudTask,
  CloudTaskFilter,
} from "../../src/features/cloud-downloads";

const sessionId = "session-1";

const task = (taskId: string, fileName: string, state: CloudTask["state"] = "completed"): CloudTask => ({
  taskId,
  kind: "url",
  state,
  fileName,
  sizeBytes: 1024,
  progressPermille: state === "completed" ? 1000 : 400,
  errorCode: null,
});

const snapshot = (revision: number, completedCount = 0): CloudSnapshot => ({
  sessionId,
  revision,
  polling: true,
  unavailable: false,
  active: [],
  unresolved: [],
  completedCount,
  failedCount: 0,
  transferredBytes: 0,
  totalBytes: 0,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function fakeCloud(page: CloudPage, overrides: Partial<CloudPort> = {}) {
  const listTasks = vi.fn().mockImplementation(() => Promise.resolve(page));
  const port: CloudPort = {
    pickTorrent: vi.fn(),
    precheck: vi.fn(),
    createTasks: vi.fn(),
    reconcileSubmission: vi.fn(),
    listTasks,
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockResolvedValue({ enabled: true }),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn(),
    ...overrides,
  };
  return { port, listTasks };
}

interface RenderOptions {
  canRemove?: boolean;
  initialFilter?: CloudTaskFilter;
  snapshot?: CloudSnapshot;
  onPublishFeedback?: (message: string, icon?: IconName) => void;
}

function pageElement(port: CloudPort, page: CloudPage, options: RenderOptions = {}) {
  return (
    <CloudTasksPage
      sessionId={sessionId}
      port={port}
      snapshot={options.snapshot ?? snapshot(1, page.tasks.length)}
      snapshotError={null}
      canCreate
      canRemove={options.canRemove ?? true}
      canReconcile
      initialFilter={options.initialFilter ?? "completed"}
      refreshToken={0}
      onNewTask={vi.fn()}
      onSessionChanged={vi.fn()}
      onPublishFeedback={options.onPublishFeedback}
      prefetchedPage={page}
    />
  );
}

function renderCloud(port: CloudPort, page: CloudPage, options: RenderOptions = {}) {
  return render(pageElement(port, page, options));
}

function option(fileName: string): HTMLElement {
  const row = screen.getByText(fileName).closest<HTMLElement>('[role="option"]');
  if (!row) throw new Error(`option not found: ${fileName}`);
  return row;
}

function options(): HTMLElement[] {
  return within(screen.getByRole("listbox", { name: "云任务列表" })).getAllByRole("option");
}

afterEach(cleanup);

it("trf_r5_range_and_ctrl", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4"), task("c3", "任务 3.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  renderCloud(port, page);

  const list = await screen.findByRole("listbox", { name: "云任务列表" });
  expect(list).toHaveAttribute("aria-multiselectable", "true");
  const rows = options();
  expect(rows).toHaveLength(3);
  expect(rows.every((row) => row.tabIndex === 0)).toBe(true);

  fireEvent.click(rows[0]!);
  expect(rows[0]).toHaveAttribute("aria-selected", "true");
  expect(list).toHaveClass("mp-selecting");

  fireEvent.click(rows[2]!, { ctrlKey: true });
  expect(rows[0]).toHaveAttribute("aria-selected", "true");
  expect(rows[1]).toHaveAttribute("aria-selected", "false");
  expect(rows[2]).toHaveAttribute("aria-selected", "true");

  fireEvent.click(rows[2]!, { metaKey: true });
  expect(rows[2]).toHaveAttribute("aria-selected", "false");

  fireEvent.click(rows[0]!);
  fireEvent.click(rows[2]!, { shiftKey: true });
  expect(rows.map((row) => row.getAttribute("aria-selected"))).toEqual(["true", "true", "true"]);

  fireEvent.keyDown(rows[0]!, { key: "Escape" });
  expect(rows.every((row) => row.getAttribute("aria-selected") === "false")).toBe(true);
  expect(list).not.toHaveClass("mp-selecting");

  fireEvent.click(within(rows[0]!).getByRole("button", { name: "移除记录 任务 1.mp4" }));
  expect(rows[0]).toHaveAttribute("aria-selected", "false");
  const dialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
  fireEvent.click(within(dialog).getByRole("button", { name: "保留记录" }));

  rows[0]!.focus();
  fireEvent.keyDown(rows[0]!, { key: " " });
  expect(rows[0]).toHaveAttribute("aria-selected", "true");
  fireEvent.keyDown(rows[0]!, { key: "ArrowDown" });
  expect(document.activeElement).toBe(rows[1]);

  fireEvent.keyDown(rows[1]!, { key: "Escape" });
  expect(rows[0]).toHaveAttribute("aria-selected", "false");

  fireEvent.click(rows[0]!);
  const pageRoot = screen.getByRole("heading", { name: "传输" }).closest<HTMLElement>(".mp-page")!;
  fireEvent.pointerDown(pageRoot, { button: 0 });
  fireEvent.pointerUp(pageRoot, { button: 0 });
  fireEvent.click(pageRoot, { button: 0 });
  expect(rows[0]).toHaveAttribute("aria-selected", "false");
  expect(list).not.toHaveClass("mp-selecting");
});

it("trf_r5_one_dialog_for_all", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4"), task("c3", "任务 3.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  const publishFeedback = vi.fn();
  renderCloud(port, page, { onPublishFeedback: publishFeedback });

  await screen.findByText("任务 1.mp4");
  fireEvent.click(option("任务 1.mp4"));
  fireEvent.click(option("任务 2.mp4"), { ctrlKey: true });
  fireEvent.click(screen.getByRole("button", { name: "删除" }));

  const dialog = await screen.findByRole("dialog", { name: "移除 2 条记录？" });
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  expect(within(dialog).getByText("仅移除本地任务记录，不会删除云端文件，也不会停止云端下载。")).toBeVisible();
  expect(port.removeTask).not.toHaveBeenCalled();

  const first = deferred<boolean>();
  const second = deferred<boolean>();
  vi.mocked(port.removeTask).mockImplementation(({ taskId }) => taskId === "c1" ? first.promise : second.promise);

  fireEvent.click(within(dialog).getByRole("button", { name: "移除记录" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(port.removeTask).toHaveBeenCalledTimes(1);
  expect(port.removeTask).toHaveBeenNthCalledWith(1, { expectedSessionId: sessionId, taskId: "c1" });
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(screen.queryByText("任务 2.mp4")).toBeNull();
  expect(screen.getByText("任务 3.mp4")).toBeVisible();

  await act(async () => {
    page.tasks = page.tasks.filter((item) => item.taskId !== "c1");
    first.resolve(true);
    await first.promise;
  });
  await waitFor(() => expect(port.removeTask).toHaveBeenCalledTimes(2));
  expect(port.removeTask).toHaveBeenNthCalledWith(2, { expectedSessionId: sessionId, taskId: "c2" });

  await act(async () => {
    page.tasks = page.tasks.filter((item) => item.taskId !== "c2");
    second.resolve(true);
    await second.promise;
  });
  await waitFor(() => expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已移除任务记录。", "check"));
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(screen.queryByText("任务 2.mp4")).toBeNull();
});

it("trf_r5_rows_leave_before_the_answer", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  renderCloud(port, page);
  await screen.findByText("任务 1.mp4");

  const header = screen.getByRole("heading", { name: "传输" }).closest("header")!;
  fireEvent.click(within(header).getByRole("button", { name: "全选" }));
  fireEvent.click(screen.getByRole("button", { name: "删除" }));
  const dialog = await screen.findByRole("dialog", { name: "移除 2 条记录？" });

  const first = deferred<boolean>();
  vi.mocked(port.removeTask)
    .mockImplementationOnce(() => first.promise)
    .mockResolvedValueOnce(true);
  fireEvent.click(within(dialog).getByRole("button", { name: "移除记录" }));

  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(screen.queryByText("任务 2.mp4")).toBeNull();
  expect(screen.queryByText(/^已加载/)).toBeNull();
  expect(port.removeTask).toHaveBeenCalledTimes(1);

  await act(async () => {
    page.tasks = [];
    first.resolve(true);
    await first.promise;
  });
  await waitFor(() => expect(port.removeTask).toHaveBeenCalledTimes(2));
  expect(await screen.findByText("已移除任务记录。")).toBeVisible();
});

it("trf_r5_failed_ones_come_back_and_stay_selected", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4"), task("c3", "任务 3.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  const publishFeedback = vi.fn();
  const view = renderCloud(port, page, { onPublishFeedback: publishFeedback });
  await screen.findByText("任务 1.mp4");

  vi.mocked(port.removeTask).mockImplementation(({ taskId }) => {
    if (taskId === "c1") {
      page.tasks = page.tasks.filter((item) => item.taskId !== taskId);
      return Promise.resolve(true);
    }
    return Promise.reject({ code: "cloud_remove_failed", messageKey: "cloud.remove_failed", retry: "manual" });
  });

  const header = screen.getByRole("heading", { name: "传输" }).closest("header")!;
  fireEvent.click(within(header).getByRole("button", { name: "全选" }));
  fireEvent.click(screen.getByRole("button", { name: "删除" }));
  const dialog = await screen.findByRole("dialog", { name: "移除 3 条记录？" });
  fireEvent.click(within(dialog).getByRole("button", { name: "移除记录" }));

  await waitFor(() => expect(port.removeTask).toHaveBeenCalledTimes(3));
  expect(vi.mocked(port.removeTask).mock.calls.map(([input]) => input.taskId)).toEqual(["c1", "c2", "c3"]);
  expect(await screen.findByText("2 条记录没有移除，请重试")).toBeVisible();
  expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已移除任务记录。", "check");
  await waitFor(() => expect(option("任务 2.mp4")).toHaveAttribute("aria-selected", "true"));
  expect(option("任务 3.mp4")).toHaveAttribute("aria-selected", "true");
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(within(header).getByLabelText("已选 2 项")).toBeInTheDocument();

  view.unmount();
  const singleTask = task("single", "单条失败.mp4");
  const singlePage: CloudPage = { tasks: [singleTask], nextCursor: null, pending: [] };
  const single = fakeCloud(singlePage, {
    removeTask: vi.fn().mockRejectedValue({
      code: "cloud_remove_failed",
      messageKey: "cloud.remove_failed",
      retry: "manual",
    }),
  });
  renderCloud(single.port, singlePage);
  await screen.findByText("单条失败.mp4");
  fireEvent.click(within(option("单条失败.mp4")).getByRole("button", { name: "移除记录 单条失败.mp4" }));
  const singleDialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
  expect(within(singleDialog).getByText("单条失败.mp4")).toBeVisible();
  fireEvent.click(within(singleDialog).getByRole("button", { name: "移除记录" }));
  expect(await screen.findByText("移除任务记录失败，任务仍保留。")).toBeVisible();
  await waitFor(() => expect(option("单条失败.mp4")).toHaveAttribute("aria-selected", "true"));
});

it("trf_r5_refresh_during_removal_does_not_bring_rows_back", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port, listTasks } = fakeCloud(page);
  const view = renderCloud(port, page);
  await screen.findByText("任务 1.mp4");
  await waitFor(() => expect(listTasks).toHaveBeenCalledTimes(1));

  fireEvent.click(screen.getByRole("button", { name: "全选" }));
  fireEvent.click(screen.getByRole("button", { name: "删除" }));
  const dialog = await screen.findByRole("dialog", { name: "移除 2 条记录？" });
  const first = deferred<boolean>();
  const second = deferred<boolean>();
  vi.mocked(port.removeTask)
    .mockImplementationOnce(() => first.promise)
    .mockImplementationOnce(() => second.promise);
  fireEvent.click(within(dialog).getByRole("button", { name: "移除记录" }));

  const refresh = deferred<CloudPage>();
  listTasks.mockImplementationOnce(() => refresh.promise);
  fireEvent.click(screen.getByRole("button", { name: "刷新" }));
  expect(screen.getByRole("button", { name: "刷新" })).toHaveAttribute("aria-busy", "true");
  expect(screen.queryByRole("listbox")).toBeNull();
  await act(async () => {
    refresh.resolve({ ...page, tasks: [...page.tasks] });
    await refresh.promise;
  });
  expect(await screen.findByText("暂无已完成的云任务")).toBeVisible();
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(screen.queryByText("任务 2.mp4")).toBeNull();

  view.rerender(pageElement(port, page, { snapshot: snapshot(2, 2) }));
  expect(screen.queryByText("任务 1.mp4")).toBeNull();
  expect(screen.queryByText("任务 2.mp4")).toBeNull();

  await act(async () => {
    page.tasks = page.tasks.filter((item) => item.taskId !== "c1");
    first.resolve(true);
    await first.promise;
  });
  await waitFor(() => expect(port.removeTask).toHaveBeenCalledTimes(2));
  await act(async () => {
    page.tasks = page.tasks.filter((item) => item.taskId !== "c2");
    second.resolve(true);
    await second.promise;
  });
  await waitFor(() => expect(screen.queryByText("任务 1.mp4")).toBeNull());
  expect(screen.queryByText("任务 2.mp4")).toBeNull();
});

it("trf_r5_delete_key_asks_for_the_selection", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  renderCloud(port, page);
  await screen.findByText("任务 1.mp4");
  fireEvent.click(screen.getByRole("button", { name: "全选" }));
  option("任务 1.mp4").focus();
  fireEvent.keyDown(option("任务 1.mp4"), { key: "Delete" });
  expect(await screen.findByRole("dialog", { name: "移除 2 条记录？" })).toBeVisible();
  expect(port.removeTask).not.toHaveBeenCalled();
});

it("trf_r5_not_removable_stay", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  renderCloud(port, page, { canRemove: false });
  await screen.findByText("任务 1.mp4");

  fireEvent.click(screen.getByRole("button", { name: "全选" }));
  expect(option("任务 1.mp4")).toHaveAttribute("aria-selected", "true");
  expect(option("任务 2.mp4")).toHaveAttribute("aria-selected", "true");
  expect(screen.queryByRole("button", { name: /^移除记录 / })).toBeNull();
  expect(screen.getByRole("button", { name: "删除" })).toBeDisabled();

  fireEvent.contextMenu(option("任务 1.mp4"));
  const menu = await screen.findByRole("menu", { name: "云下载记录操作" });
  expect(within(menu).getByRole("menuitem", { name: "删除" })).toBeDisabled();
  fireEvent.keyDown(menu, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(port.removeTask).not.toHaveBeenCalled();
  expect(option("任务 1.mp4")).toHaveAttribute("aria-selected", "true");
  expect(option("任务 2.mp4")).toHaveAttribute("aria-selected", "true");
});

it("trf_r6_header_has_no_delete", async () => {
  const page: CloudPage = {
    tasks: [task("c1", "任务 1.mp4"), task("c2", "任务 2.mp4"), task("c3", "任务 3.mp4")],
    nextCursor: null,
    pending: [],
  };
  const { port } = fakeCloud(page);
  renderCloud(port, page);
  await screen.findByText("任务 1.mp4");

  fireEvent.click(option("任务 1.mp4"));
  fireEvent.click(option("任务 2.mp4"), { ctrlKey: true });
  const header = screen.getByRole("heading", { name: "传输" }).closest("header")!;
  expect(within(header).getByRole("button", { name: "全选" })).toBeVisible();
  expect(within(header).getByLabelText("已选 2 项")).toBeInTheDocument();
  expect(within(header).getByRole("button", { name: "取消选择" })).toBeVisible();
  expect(within(header).queryByRole("button", { name: "删除" })).toBeNull();
  expect(screen.getByRole("button", { name: "删除" })).toBeEnabled();

  fireEvent.contextMenu(option("任务 1.mp4"));
  const selectedMenu = await screen.findByRole("menu", { name: "云下载记录操作" });
  expect(within(selectedMenu).getByRole("menuitem", { name: "删除" })).toBeEnabled();
  fireEvent.click(within(selectedMenu).getByRole("menuitem", { name: "删除" }));
  const batchDialog = await screen.findByRole("dialog", { name: "移除 2 条记录？" });
  fireEvent.click(within(batchDialog).getByRole("button", { name: "保留记录" }));

  fireEvent.contextMenu(option("任务 3.mp4"));
  await waitFor(() => expect(option("任务 1.mp4")).toHaveAttribute("aria-selected", "false"));
  expect(option("任务 2.mp4")).toHaveAttribute("aria-selected", "false");
  expect(option("任务 3.mp4")).toHaveAttribute("aria-selected", "true");
  const singleMenu = screen.getByRole("menu", { name: "云下载记录操作" });
  fireEvent.click(within(singleMenu).getByRole("menuitem", { name: "删除" }));
  const singleDialog = await screen.findByRole("dialog", { name: "移除云任务记录？" });
  expect(within(singleDialog).getByText("任务 3.mp4")).toBeVisible();
  fireEvent.click(within(singleDialog).getByRole("button", { name: "保留记录" }));
  expect(port.removeTask).not.toHaveBeenCalled();
});
