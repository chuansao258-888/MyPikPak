import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App, type AppProps } from "../../src/app";
import {
  FilesPage, type DriveEntry, type DrivePort,
} from "../../src/features/files";
import type { TrashPort, TrashEntry, TrashRestoreInput, TrashRestoreResult } from "../../src/features/trash";
import type { TransferPort, TransferStateName, TransferTask } from "../../src/features/transfers";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import { port as transferPortFixture, task as transferTask } from "./transfer-fixture";
import type { SessionPort } from "../../src/features/login";

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

const folder: DriveEntry = {
  id: "travel", name: "旅行", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false,
};
const doc: DriveEntry = {
  id: "doc", name: "说明", kind: "file", category: "doc", sizeBytes: 10, modifiedAt: null, starred: false,
};
const video: DriveEntry = {
  id: "clip", name: "视频", kind: "file", category: "video", sizeBytes: 20, modifiedAt: null, starred: false,
};

function drivePort(extra: Partial<DrivePort> = {}, items: DriveEntry[] = [folder, doc, video]): DrivePort {
  return { listDirectory: async () => ({ items, nextCursor: null }), ...extra };
}

function sessionControl() {
  let projection!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const attach = vi.fn((receive: typeof projection) => {
    projection = receive;
    return () => undefined;
  });
  return {
    attach,
    retryLogout: vi.fn(async () => undefined),
    post: (next: Parameters<typeof projection>[0]) => act(() => projection(next)),
  };
}

function sessionPort(): SessionPort {
  return { startLogin: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn(async () => undefined) };
}

const snapOf = (tasks: TransferTask[], expectedSessionId = "session-1") =>
  ({ sessionId: expectedSessionId, revision: 1, tasks });

function queuePort(
  tasks: TransferTask[],
  getSnapshot: TransferPort["getSnapshot"] = vi.fn(async ({ expectedSessionId }) => snapOf(tasks, expectedSessionId)),
): TransferPort {
  return {
    ...transferPortFixture(),
    getSnapshot,
    subscribe: vi.fn(({ expectedSessionId, onEvent }) => {
      onEvent({ kind: "snapshot", ...snapOf(tasks, expectedSessionId) });
      return () => undefined;
    }),
  };
}

function silentQueuePort(getSnapshot: TransferPort["getSnapshot"]): TransferPort {
  return {
    ...transferPortFixture(),
    getSnapshot,
    subscribe: vi.fn(() => () => undefined),
  };
}

const tasksFor = (...states: TransferStateName[]) =>
  states.map((state, index) => ({ ...transferTask(state), transferId: `${state}-${index}` })) as TransferTask[];

function renderApp(options: {
  transferPort?: TransferPort;
  trashPort?: TrashPort;
  uploadPort?: UploadPort;
  drive?: DrivePort;
  canListTrash?: boolean;
} = {}) {
  const control = sessionControl();
  const port = sessionPort();
  const view = render(
    <App windowLabel="workspace" sessionPort={port} sessionControl={control}
      transferPort={options.transferPort}
      canDownload={Boolean(options.transferPort)}
      trashPort={options.trashPort}
      uploadPort={options.uploadPort}
      canListTrash={options.canListTrash}
      drivePort={options.drive ?? drivePort()} />,
  );
  control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } });
  return { control, port, view };
}

async function waitForFiles() {
  expect(await screen.findByRole("option", { name: /旅行/ })).toBeInTheDocument();
}

function logoutButton() {
  return screen.getByRole("button", { name: "退出登录" });
}

function dialog() {
  return screen.getByRole("dialog");
}

async function openLogoutDialog() {
  fireEvent.click(logoutButton());
  return screen.findByRole("dialog");
}

async function selectEntries(count: number) {
  const options = await screen.findAllByRole("option");
  fireEvent.click(options[0]!);
  for (let index = 1; index < count; index += 1) {
    fireEvent.click(options[index]!, { ctrlKey: true });
  }
}

async function trashEntries(count: number) {
  await selectEntries(count);
  fireEvent.click(await screen.findByRole("button", { name: "移到回收站" }));
}

const succeeded = (entryIds: string[]) =>
  entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const }));

const announcers = () => [...document.querySelectorAll("div.mp-sr-only[aria-live='polite']")];

function announcementSpan(text: string): HTMLElement {
  const match = announcers()
    .map((region) => [...region.querySelectorAll("span")].find((span) => span.textContent === text))
    .find(Boolean);
  if (!match) throw new Error(`announcement not found: ${text}`);
  return match;
}

describe("§2.8 logout three-phase read", () => {
  it("logs out directly when no queue port exists", async () => {
    const { port } = renderApp();
    await waitForFiles();
    fireEvent.click(logoutButton());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
  });

  it("logs out directly for an authoritative snapshot with zero active transfers", async () => {
    const { port } = renderApp({ transferPort: queuePort(tasksFor("paused", "completed", "failed")) });
    await waitForFiles();
    expect(screen.getByRole("button", { name: "传输" })).not.toHaveAttribute("aria-description");
    fireEvent.click(logoutButton());
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
  });

  it("confirms active transfers and rereads the baseline before logging out", async () => {
    const getSnapshot = vi.fn(async ({ expectedSessionId }) => snapOf(tasksFor("queued", "running", "pausing"), expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    const confirmation = await openLogoutDialog();
    expect(within(confirmation).getByText("退出后将暂停 3 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
    expect(getSnapshot).toHaveBeenCalledExactlyOnceWith({ expectedSessionId: "session-1" });
  });

  it("blocks the no-snapshot window for 1s and falls back to the T4 unknown dialog", async () => {
    const getSnapshot = vi.fn(() => new Promise<never>(() => undefined));
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    expect(logoutButton()).toBeDisabled();
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { vi.advanceTimersByTime(999); });
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { vi.advanceTimersByTime(1); });
    const unknown = dialog();
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(within(unknown).getByText("无法确认本地传输状态。退出后本地传输可能会中断。")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();

    // T4 "仍要退出" performs a fresh bounded read; only a failed read exits.
    fireEvent.click(within(unknown).getByRole("button", { name: "仍要退出" }));
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1");
    expect(getSnapshot).toHaveBeenCalledTimes(2);
  });

  it("uses T4 unknown when the snapshot read rejects", async () => {
    const { port } = renderApp({ transferPort: silentQueuePort(vi.fn(async () => { throw new Error("boom"); })) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    const unknown = await screen.findByRole("dialog");
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("ignores a late snapshot that settles after the 1s timeout", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    await act(async () => { settle(snapOf(tasksFor("queued", "running"))); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("reconfirms when the reread count changed and logs out only after a second confirmation", async () => {
    const reads = [tasksFor("running"), tasksFor("running")];
    let index = 0;
    const getSnapshot = vi.fn(async ({ expectedSessionId }) =>
      snapOf(reads[Math.min(index++, reads.length - 1)]!, expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    let confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(within(dialog()).getByText("退出后将暂停 1 个本地传输。云下载任务不受影响。")).toBeInTheDocument());
    expect(port.logout).not.toHaveBeenCalled();
    confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });

  it("moves a normal confirmation to T4 unknown when its required reread times out", async () => {
    const getSnapshot = vi.fn(() => new Promise<never>(() => undefined));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("moves a normal confirmation to T4 unknown when its required reread rejects", async () => {
    const getSnapshot = vi.fn(async () => { throw new Error("snapshot rejected"); });
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    expect(await within(dialog()).findByText("本地传输状态未知")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("shows the zero-transfer confirmation when N drops to zero and still requires a confirm", async () => {
    const reads = [[] as TransferTask[], [] as TransferTask[]];
    let index = 0;
    const getSnapshot = vi.fn(async ({ expectedSessionId }) =>
      snapOf(reads[Math.min(index++, reads.length - 1)]!, expectedSessionId));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("running"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(within(dialog()).getByText("本地传输已结束，确认退出登录？")).toBeInTheDocument());
    expect(port.logout).not.toHaveBeenCalled();
    fireEvent.click(within(dialog()).getByRole("button", { name: "退出登录" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });

  it("returns from T4 unknown to the normal confirmation when the fresh read succeeds", async () => {
    let call = 0;
    const getSnapshot = vi.fn(({ expectedSessionId }) => {
      call += 1;
      if (call === 1) return new Promise<never>(() => undefined);
      return Promise.resolve(snapOf(tasksFor("running", "queued"), expectedSessionId));
    });
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(within(dialog()).getByText("本地传输状态未知")).toBeInTheDocument();
    fireEvent.click(within(dialog()).getByRole("button", { name: "仍要退出" }));
    await act(async () => { await Promise.resolve(); });
    expect(within(dialog()).getByText("退出后将暂停 2 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("logs out once after the unknown retry read rejects", async () => {
    const getSnapshot = vi.fn(async () => { throw new Error("snapshot rejected"); });
    const { port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    const unknown = await screen.findByRole("dialog");
    expect(within(unknown).getByText("本地传输状态未知")).toBeInTheDocument();
    fireEvent.click(within(dialog()).getByRole("button", { name: "仍要退出" }));
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
    expect(getSnapshot).toHaveBeenCalledTimes(2);
  });

  it("drops a late read and clears a stale confirmation after a session switch", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { control, port } = renderApp({ transferPort: silentQueuePort(getSnapshot) });
    await waitForFiles();
    vi.useFakeTimers();
    fireEvent.click(logoutButton());
    control.post({ phase: "authenticated", session: { sessionId: "session-2", accountLabel: "账号 B" } });
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => { settle(snapOf(tasksFor("queued"), "session-1")); });
    await act(async () => { vi.advanceTimersByTime(1000); });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("clears a stale confirmation when the session switches under the dialog", async () => {
    const { control, port } = renderApp({ transferPort: queuePort(tasksFor("running")) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    expect(within(dialog()).getByText("退出后将暂停 1 个本地传输。云下载任务不受影响。")).toBeInTheDocument();
    control.post({ phase: "authenticated", session: { sessionId: "session-2", accountLabel: "账号 B" } });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();
  });

  it("cancels without logging out and reads only once on a double confirm", async () => {
    let settle!: (value: ReturnType<typeof snapOf>) => void;
    const getSnapshot = vi.fn(() => new Promise<ReturnType<typeof snapOf>>((resolve) => { settle = resolve; }));
    const { port } = renderApp({ transferPort: queuePort(tasksFor("queued", "running", "pausing"), getSnapshot) });
    await waitForFiles();
    fireEvent.click(logoutButton());
    fireEvent.click(within(dialog()).getByRole("button", { name: "取消" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(port.logout).not.toHaveBeenCalled();

    fireEvent.click(logoutButton());
    const confirmation = dialog();
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    fireEvent.click(within(confirmation).getByRole("button", { name: "退出登录" }));
    expect(getSnapshot).toHaveBeenCalledTimes(1);
    expect(port.logout).not.toHaveBeenCalled();
    await act(async () => { settle(snapOf(tasksFor("queued", "running", "pausing"))); });
    await waitFor(() => expect(port.logout).toHaveBeenCalledExactlyOnceWith("session-1"));
  });
});

describe("§2.7 App-owned trash undo", () => {
  function undoTrashPort(overrides: {
    moveToTrash?: TrashPort["moveToTrash"];
    restore?: TrashPort["restore"];
    reconcileMutation?: TrashPort["reconcileMutation"];
  } = {}): TrashPort {
    return {
      list: vi.fn(async () => ({ items: [], nextCursor: null, discoveredTotalCount: 0, scopeEpoch: 1 })),
      moveToTrash: overrides.moveToTrash ?? vi.fn(async ({ entryIds }) => succeeded(entryIds)),
      restore: overrides.restore ?? vi.fn(async ({ entryIds }) => ({
        status: "restored" as const, results: succeeded(entryIds), targetLabel: "根目录",
      })),
      reconcileMutation: overrides.reconcileMutation,
    };
  }

  it("shows one App-level T2 for an all-success trash and restores exactly those ids", async () => {
    const restore = vi.fn(async ({ entryIds }: TrashRestoreInput): Promise<TrashRestoreResult> => ({
      status: "restored", results: succeeded(entryIds), targetLabel: "根目录",
    }));
    renderApp({ trashPort: undoTrashPort({ restore }) });
    await trashEntries(2);
    const toast = await screen.findByRole("status");
    expect(within(toast).getByText("已移到回收站 2 项")).toBeInTheDocument();
    expect(toast.closest(".mp-batch-result")).toBeNull();

    const user = userEvent.setup();
    within(toast).getByRole("button", { name: "撤销" }).focus();
    await user.keyboard("{Enter}");
    await waitFor(() => expect(restore).toHaveBeenCalledExactlyOnceWith({
      entryIds: ["travel", "doc"], expectedSessionId: "session-1", requestId: expect.any(String),
    }));
    expect(await screen.findByText("已恢复 2 项")).toBeInTheDocument();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("keeps a partial batch as a single T3 with a one-shot 撤销已移入项 bound to the succeeded ids", async () => {
    const restore = vi.fn(async ({ entryIds }: TrashRestoreInput): Promise<TrashRestoreResult> => ({
      status: "restored", results: succeeded(entryIds), targetLabel: "根目录",
    }));
    const moveToTrash = vi.fn(async ({ entryIds }: { entryIds: string[] }) => [
      { entryId: entryIds[0]!, name: entryIds[0]!, outcome: "succeeded" as const },
      { entryId: entryIds[1]!, name: entryIds[1]!, outcome: "failed" as const },
    ]);
    renderApp({ trashPort: undoTrashPort({ moveToTrash, restore }) });
    await trashEntries(2);
    const notice = await screen.findByRole("status");
    expect(notice.closest(".mp-batch-result")).not.toBeNull();
    expect(document.querySelectorAll(".mp-batch-result")).toHaveLength(1);
    expect(screen.queryByText("已移到回收站 2 项")).toBeNull();

    fireEvent.click(within(notice).getByRole("button", { name: "撤销已移入项" }));
    await waitFor(() => expect(restore).toHaveBeenCalledExactlyOnceWith({
      entryIds: ["travel"], expectedSessionId: "session-1", requestId: expect.any(String),
    }));
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).not.toBeNull());
    expect(screen.getByText("doc")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "仅重试失败项" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销已移入项" })).toBeNull();
    expect(await screen.findByText("已恢复 1 项")).toBeInTheDocument();
  });

  it("is a zero-success T3 without any undo action and never creates a trash target", async () => {
    const restore = vi.fn();
    const moveToTrash = vi.fn(async ({ entryIds }: { entryIds: string[] }) =>
      entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "failed" as const })));
    renderApp({ trashPort: undoTrashPort({ moveToTrash, restore }) });
    await trashEntries(1);
    const notice = await screen.findByRole("status");
    expect(notice.closest(".mp-batch-result")).not.toBeNull();
    expect(screen.queryByRole("button", { name: "撤销已移入项" })).toBeNull();
    expect(screen.queryByRole("button", { name: "撤销" })).toBeNull();
    expect(restore).not.toHaveBeenCalled();
  });

  it("replaces the target on a rapid second all-success trash", async () => {
    const restore = vi.fn(async ({ entryIds }: TrashRestoreInput): Promise<TrashRestoreResult> => ({
      status: "restored", results: succeeded(entryIds), targetLabel: "根目录",
    }));
    renderApp({ trashPort: undoTrashPort({ restore }) });
    await trashEntries(1);
    expect(await screen.findByText("已移到回收站 1 项")).toBeInTheDocument();
    await trashEntries(1);
    await waitFor(() => expect(screen.getByText("已移到回收站 1 项")).toBeInTheDocument());
    expect(screen.getAllByRole("status")).toHaveLength(1);
    fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "撤销" }));
    await waitFor(() => expect(restore).toHaveBeenCalledExactlyOnceWith({
      entryIds: ["doc"], expectedSessionId: "session-1", requestId: expect.any(String),
    }));
  });

  it("replaces a move capsule with the trash undo capsule", async () => {
    const restore = vi.fn();
    const getEntry = vi.fn(async () => ({
      ...folder, id: "target", name: "归档", locationPath: [], createdAt: null, folderStats: null,
    }));
    const moveEntries = vi.fn(async ({ entryIds }: { entryIds: string[] }) => ({
      results: succeeded(entryIds), targetLabel: "归档",
    }));
    renderApp({
      trashPort: undoTrashPort({ restore }),
      drive: drivePort({
        getEntry,
        moveEntries,
        listFolders: async () => ({
          items: [{ id: "target", name: "归档", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false }],
          nextCursor: null,
        }),
      }),
    });
    await selectEntries(1);
    fireEvent.click(screen.getByRole("button", { name: "移动到" }));
    const picker = await screen.findByRole("dialog", { name: "移动到" });
    const pickerList = within(picker).getByRole("listbox", { name: "移动到" });
    fireEvent.click(await within(pickerList).findByRole("option", { name: "归档" }));
    fireEvent.click(within(picker).getByRole("button", { name: "移动到此处" }));
    const confirm = await screen.findByRole("dialog", { name: "移动到" });
    fireEvent.click(within(confirm).getByRole("button", { name: "移动到" }));

    const moveToast = await screen.findByText("已移动 1 项");
    const toast = moveToast.closest(".mp-toast") as HTMLElement;
    expect(within(toast).getByRole("button", { name: "查看" })).toBeInTheDocument();
    await trashEntries(1);
    expect(await screen.findByText("已移到回收站 1 项")).toBeInTheDocument();
    expect(screen.queryByText("已移动 1 项")).toBeNull();
    expect(document.querySelectorAll(".mp-toast")).toHaveLength(1);
    expect(screen.getByRole("button", { name: "撤销" })).toBeInTheDocument();
    expect(getEntry).not.toHaveBeenCalled();
    expect(restore).not.toHaveBeenCalled();
  });

  it("turns a missing original parent or a partial restore into a T3 pointing at the trash", async () => {
    const restore = vi.fn()
      .mockResolvedValueOnce({ status: "original_parent_missing", missingEntryIds: ["travel"], originalPathLabel: "我的云盘" })
      .mockResolvedValueOnce({ status: "restored", results: [
        { entryId: "travel", name: "旅行", outcome: "failed" },
      ], targetLabel: "根目录" })
      .mockRejectedValueOnce(new Error("network"));
    renderApp({ trashPort: undoTrashPort({ restore }) });
    for (const message of [
      "原位置已不存在，请在回收站中选择恢复位置",
      "无法恢复已移入回收站的项目",
      "无法恢复已移入回收站的项目",
    ]) {
      await trashEntries(1);
      expect(await screen.findByText("已移到回收站 1 项")).toBeInTheDocument();
      fireEvent.click(within(screen.getByRole("status")).getByRole("button", { name: "撤销" }));
      expect(await screen.findByText(message)).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "在回收站查看" })).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByText("已移到回收站 1 项")).toBeNull());
    }
  });

  it("clears the App target when the trash page raises its own T2", async () => {
    const entry: TrashEntry = {
      id: "trashed", name: "旧文件", kind: "file", category: "doc", sizeBytes: 1,
      deletedAt: "2026-11-20T00:00:00Z", originalParentId: null, originalPathLabel: "我的云盘", retentionLabel: null,
    };
    const restore = vi.fn()
      .mockResolvedValueOnce({ status: "restored", results: succeeded(["travel"]), targetLabel: "根目录" })
      .mockResolvedValueOnce({ status: "restored", results: succeeded(["trashed"]), targetLabel: "根目录" });
    renderApp({ canListTrash: true, trashPort: { ...undoTrashPort({ restore }), list: vi.fn(async () => ({
      items: [entry], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1,
    })) } });
    await trashEntries(1);
    expect(await screen.findByText("已移到回收站 1 项")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "撤销" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "回收站" }));
    const option = await screen.findByRole("option", { name: /旧文件/ });
    fireEvent.click(option);
    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    expect(await screen.findByText("已恢复 1 项")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销" })).toBeNull();
    expect(restore).toHaveBeenCalledTimes(1);
  });

  it("removes a stale partial undo action after a cross-page T2 consumes the App target", async () => {
    const entry: TrashEntry = {
      id: "trashed", name: "旧文件", kind: "file", category: "doc", sizeBytes: 1,
      deletedAt: "2026-11-20T00:00:00Z", originalParentId: null, originalPathLabel: "我的云盘", retentionLabel: null,
    };
    const moveToTrash = vi.fn(async ({ entryIds }: { entryIds: string[] }) => [
      { entryId: entryIds[0]!, name: entryIds[0]!, outcome: "succeeded" as const },
      { entryId: entryIds[1]!, name: entryIds[1]!, outcome: "failed" as const },
    ]);
    renderApp({ canListTrash: true, trashPort: {
      ...undoTrashPort({ moveToTrash }),
      list: vi.fn(async () => ({ items: [entry], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1 })),
    } });
    await trashEntries(2);
    expect((await screen.findByRole("status")).closest(".mp-batch-result")).not.toBeNull();
    expect(screen.getByRole("button", { name: "撤销已移入项" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "回收站" }));
    fireEvent.click(await screen.findByRole("option", { name: /旧文件/ }));
    fireEvent.click(screen.getByRole("button", { name: "恢复" }));
    expect(await screen.findByText("已恢复 1 项")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "全部文件" }));
    expect(await screen.findByText("doc")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销已移入项" })).toBeNull();
  });

  it("retains an unknown undo-restore receipt and offers reconciliation without a blind resend", async () => {
    const restore = vi.fn(async ({ entryIds }: TrashRestoreInput): Promise<TrashRestoreResult> => ({
      status: "restored", results: entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "unknown" as const, operationId: "restore-receipt" })), targetLabel: "根目录",
    }));
    const reconcileMutation = vi.fn(async () => ({ status: "unresolved" as const, results: [
      { entryId: "travel", name: "travel", outcome: "unknown" as const, operationId: "restore-receipt" },
    ] }));
    renderApp({ trashPort: undoTrashPort({ restore, reconcileMutation }) });
    await trashEntries(1);
    fireEvent.click(within(await screen.findByRole("status")).getByRole("button", { name: "撤销" }));
    expect(await screen.findByText("结果未知 1 项")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重新核对" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "仅重试失败项" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "重新核对" }));
    await waitFor(() => expect(reconcileMutation).toHaveBeenCalledExactlyOnceWith({ mutationReceiptId: "restore-receipt", expectedSessionId: "session-1" }));
    expect(restore).toHaveBeenCalledTimes(1);
  });

  it("clears the target on session switch without restoring", async () => {
    const restore = vi.fn();
    const { control } = renderApp({ trashPort: undoTrashPort({ restore }) });
    await trashEntries(1);
    expect(await screen.findByText("已移到回收站 1 项")).toBeInTheDocument();
    control.post({ phase: "authenticated", session: { sessionId: "session-2", accountLabel: "账号 B" } });
    expect(await screen.findByRole("option", { name: /旅行/ })).toBeInTheDocument();
    expect(screen.queryByText("已移到回收站 1 项")).toBeNull();
    expect(screen.queryByRole("button", { name: "撤销" })).toBeNull();
    expect(restore).not.toHaveBeenCalled();
  });

  it("re-announces an identical restore count through a fresh live-region node", async () => {
    const restore = vi.fn(async ({ entryIds }: TrashRestoreInput): Promise<TrashRestoreResult> => ({
      status: "restored", results: succeeded(entryIds), targetLabel: "根目录",
    }));
    renderApp({ trashPort: undoTrashPort({ restore }) });
    await trashEntries(1);
    fireEvent.click(within(await screen.findByRole("status")).getByRole("button", { name: "撤销" }));
    await screen.findByText("已恢复 1 项");
    const first = announcementSpan("已恢复 1 项");
    await waitFor(() => expect(screen.queryByRole("button", { name: "撤销" })).toBeNull());
    await waitForFiles();
    await trashEntries(1);
    fireEvent.click(within(await screen.findByRole("status")).getByRole("button", { name: "撤销" }));
    await waitFor(() => expect(restore).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(announcementSpan("已恢复 1 项")).not.toBe(first));
    const second = announcementSpan("已恢复 1 项");
    expect(second).not.toBe(first);
  });
});

it("T0 star appears in place with a polite announcement instead of a toast", async () => {
  const setStarred = vi.fn<NonNullable<DrivePort["setStarred"]>>(async ({ entryIds }) => succeeded(entryIds));
  render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()}
    drivePort={drivePort({ setStarred })} />);
  await selectEntries(1);
  fireEvent.click(screen.getByRole("button", { name: "加星标" }));
  expect(await screen.findByRole("img", { name: "已加星标" })).toBeInTheDocument();
  expect(screen.getByText("已加星标 1 项")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "取消星标" })).toBeInTheDocument();
  expect(document.querySelector(".mp-toast")).toBeNull();
});

it("T0 create and rename announce politely and never toast", async () => {
  const created: DriveEntry = { ...folder, id: "new", name: "新目录" };
  const createFolder = vi.fn(async () => ({ status: "created" as const, entry: created }));
  const renameEntry = vi.fn(async () => ({ status: "renamed" as const, entry: { ...doc, name: "改名" } }));
  const host = document.createElement("div");
  document.body.append(host);
  const view = render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()}
    toolbarActionsHost={host}
    drivePort={drivePort({ createFolder, renameEntry })} />);
  await screen.findByRole("option", { name: /旅行/ });
  fireEvent.click(screen.getByRole("button", { name: "新建文件夹" }));
  const createDialog = await screen.findByRole("dialog");
  fireEvent.change(within(createDialog).getByRole("textbox", { name: "文件夹名称" }), { target: { value: "新目录" } });
  fireEvent.click(within(createDialog).getByRole("button", { name: "创建" }));
  expect(await screen.findByText("已新建文件夹")).toBeInTheDocument();
  expect(document.querySelector(".mp-toast")).toBeNull();
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  await selectEntries(1);
  fireEvent.click(screen.getByRole("button", { name: "重命名" }));
  const renameDialog = await screen.findByRole("dialog");
  fireEvent.change(within(renameDialog).getByRole("textbox", { name: "新名称" }), { target: { value: "改名" } });
  fireEvent.click(within(renameDialog).getByRole("button", { name: "重命名" }));
  expect(await screen.findByText("已重命名")).toBeInTheDocument();
  expect(document.querySelector(".mp-toast")).toBeNull();
  view.unmount();
  host.remove();
});

it("T0 re-announces an identical create message through a new keyed node", async () => {
  const createFolder = vi.fn(async ({ name }: { name: string }) =>
    ({ status: "created" as const, entry: { ...folder, id: name, name } }));
  const host = document.createElement("div");
  document.body.append(host);
  const view = render(<FilesPage sessionId="s" rootResetSignal={0} onSessionChanged={vi.fn()}
    toolbarActionsHost={host}
    drivePort={drivePort({ createFolder })} />);
  await screen.findByRole("option", { name: /旅行/ });
  const create = async (name: string) => {
    fireEvent.click(screen.getByRole("button", { name: "新建文件夹" }));
    const nameDialog = await screen.findByRole("dialog");
    fireEvent.change(within(nameDialog).getByRole("textbox", { name: "文件夹名称" }), { target: { value: name } });
    fireEvent.click(within(nameDialog).getByRole("button", { name: "创建" }));
  };
  await create("A");
  await screen.findByText("已新建文件夹");
  const first = announcementSpan("已新建文件夹");
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await create("B");
  await waitFor(() => expect(announcementSpan("已新建文件夹")).not.toBe(first));
  const second = announcementSpan("已新建文件夹");
  expect(second).not.toBe(first);
  expect(view.container.isConnected).toBe(true);
  view.unmount();
  host.remove();
});

it("§9 announces an accepted upload politely and shows no success capsule", async () => {
  const candidate: UploadCandidate = {
    sourceGrantId: "g1", kind: "file", displayName: "报告.pdf", relativeDir: "",
    fileCount: 1, totalBytes: 10, emptyDirectoryCount: 0,
  };
  const uploadPort: UploadPort = {
    pickUploadSources: vi.fn(async () => ({ cancelled: false, candidates: [candidate] })),
    enqueueUpload: vi.fn(async () => ({
      requestId: "r", acceptedCount: 1, rejectedCount: 0, expandedFileCount: 1, emptyDirectoryCount: 0,
      items: [{ candidate, uploadId: "u1", errorCode: null, emptyDirectory: false }],
    })),
  };
  renderApp({ uploadPort, transferPort: queuePort([]) });
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: /^上传$/ }));
  await user.click(screen.getByRole("menuitem", { name: /^上传文件$/ }));
  const confirm = await screen.findByRole("dialog", { name: "确认上传" });
  await user.click(within(confirm).getByRole("button", { name: /^开始上传 1 个文件$/ }));
  expect(await screen.findByRole("heading", { name: "传输" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "本地上传" })).toHaveAttribute("aria-pressed", "true");
  expect(announcementSpan("已加入上传队列 1 项")).toBeInTheDocument();
  expect(document.querySelector(".mp-toast")).toBeNull();
  expect(document.querySelector(".mp-batch-result")).toBeNull();
  expect(document.querySelector(".mp-upload-admission")).toBeNull();
});

it("§5 shows the login notice for exactly 4s without hover/focus pausing or focusability", async () => {
  vi.useFakeTimers();
  const control = sessionControl();
  render(<App windowLabel="workspace" sessionPort={sessionPort()} sessionControl={control}
    drivePort={drivePort({}, [])} />);
  control.post({ phase: "launching", session: null });
  control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } });
  const toast = screen.getByText("已登录").closest(".mp-login-toast") as HTMLElement;
  expect(toast).not.toBeNull();
  expect(toast).not.toHaveAttribute("tabindex");
  toast.focus();
  expect(document.activeElement).not.toBe(toast);
  fireEvent.mouseEnter(toast);
  fireEvent.focus(toast);
  await act(async () => { vi.advanceTimersByTime(3999); });
  expect(screen.getByText("已登录")).toBeInTheDocument();
  await act(async () => { vi.advanceTimersByTime(1); });
  expect(screen.queryByText("已登录")).toBeNull();
});
