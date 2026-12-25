import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "../../src/app";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import type { TrashEntry, TrashPort, TrashRestoreInput, TrashRestoreResult } from "../../src/features/trash";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import {
  announcementSpan, drivePort, queuePort, renderApp, selectEntries, sessionControl,
  sessionPort, succeeded, tasksFor, trashEntries, waitForFiles, folder, doc,
} from "./stage-i-behavior-helpers";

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
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).not.toBeNull());
    const notice = document.querySelector<HTMLElement>(".mp-batch-result")!;
    expect(notice).toHaveAttribute("role", "status");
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
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).not.toBeNull());
    const notice = document.querySelector<HTMLElement>(".mp-batch-result")!;
    expect(notice).toHaveAttribute("role", "status");
    expect(screen.queryByRole("button", { name: "撤销已移入项" })).toBeNull();
    expect(within(notice).queryByRole("button", { name: "撤销" })).toBeNull();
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
      purgeAt: "2026-11-20T00:00:00Z", originalParentId: null, originalPathLabel: "我的云盘", retentionLabel: null,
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
    // TOP-R2: the trash title-row selection action (also present in the capsule).
    const trashRow = Array.from(document.querySelectorAll<HTMLElement>(".mp-content-title-row, .mp-content-title-row--pinned"))
      .find((row) => row.querySelector(".mp-selection-header"));
    fireEvent.click(within(trashRow!).getByRole("button", { name: "恢复" }));
    expect(await screen.findByText("已恢复 1 项")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "撤销" })).toBeNull();
    expect(restore).toHaveBeenCalledTimes(1);
  });

  it("removes a stale partial undo action after a cross-page T2 consumes the App target", async () => {
    const entry: TrashEntry = {
      id: "trashed", name: "旧文件", kind: "file", category: "doc", sizeBytes: 1,
      purgeAt: "2026-11-20T00:00:00Z", originalParentId: null, originalPathLabel: "我的云盘", retentionLabel: null,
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
    await waitFor(() => expect(document.querySelector(".mp-batch-result")).not.toBeNull());
    expect(document.querySelector<HTMLElement>(".mp-batch-result")!.getAttribute("role")).toBe("status");
    expect(screen.getByRole("button", { name: "撤销已移入项" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "回收站" }));
    fireEvent.click(await screen.findByRole("option", { name: /旧文件/ }));
    // TOP-R2: the trash title-row selection action (also present in the capsule).
    const trashRow = Array.from(document.querySelectorAll<HTMLElement>(".mp-content-title-row, .mp-content-title-row--pinned"))
      .find((row) => row.querySelector(".mp-selection-header"));
    fireEvent.click(within(trashRow!).getByRole("button", { name: "恢复" }));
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

it("UX-1 announces an accepted upload politely, shows an in-place toast, and stays on the current page", async () => {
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
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "确认上传" })).not.toBeInTheDocument());
  expect(screen.queryByRole("heading", { name: "传输" })).not.toBeInTheDocument();
  expect(announcementSpan("已加入上传队列 1 项")).toBeInTheDocument();
  expect(document.querySelector(".mp-toast")).not.toBeNull();
  expect(document.querySelector(".mp-batch-result")).toBeNull();
  expect(document.querySelector(".mp-upload-admission")).toBeNull();
  const toast = document.querySelector<HTMLElement>(".mp-toast")!;
  await user.click(within(toast).getByRole("button", { name: "查看" }));
  expect(await screen.findByRole("heading", { name: "传输" })).toBeVisible();
  expect(await screen.findByRole("button", { name: "本地上传" })).toHaveAttribute("aria-pressed", "true");
});

it.each([["完整传输", false], [/去查看/, true]] as const)(
  "A10 %s focuses the destination heading", async (name, failed) => {
    renderApp({ transferPort: queuePort(tasksFor("failed")) });
    await waitForFiles();
    const user = userEvent.setup();
    const nav = screen.getByRole("navigation", { name: "主导航" });
    await user.click(within(nav).getByRole("button", { name: "传输" }));
    const previousHeading = await screen.findByRole("heading", { name: "传输" });
    await user.hover(screen.getByRole("button", { name: /^云下载，/ }));
    const panel = await screen.findByRole("region", { name: "传输摘要" });
    if (failed) await user.click(within(panel).getByRole("tab", { name: "完成" }));
    within(panel).getByRole("button", { name }).focus();
    await user.keyboard("{Enter}");
    await waitFor(() => {
      const heading = screen.getByRole("heading", { name: "传输" });
      expect(heading).not.toBe(previousHeading);
      expect(heading).toHaveFocus();
    });
  },
);

it("A10 完整传输 focuses the cloud heading when reopening the same page", async () => {
  renderApp({ cloudPort: {
    subscribe: vi.fn(() => () => undefined),
    listTasks: vi.fn().mockResolvedValue({ tasks: [], nextCursor: null, pending: [] }),
    pickTorrent: vi.fn(), precheck: vi.fn(), createTasks: vi.fn(), reconcileSubmission: vi.fn(),
    setPolling: vi.fn(), removeTask: vi.fn(), readClipboardMagnet: vi.fn(),
  } });
  await waitForFiles();
  const user = userEvent.setup();
  const openFromBubble = async () => {
    await user.hover(screen.getByRole("button", { name: /^云下载，/ }));
    const panel = await screen.findByRole("region", { name: "传输摘要" });
    await user.click(within(panel).getByRole("tab", { name: "云端" }));
    within(panel).getByRole("button", { name: "完整传输" }).focus();
    await user.keyboard("{Enter}");
  };
  await openFromBubble();
  const previousHeading = await screen.findByRole("heading", { name: /^云任务$/ });
  await user.unhover(screen.getByRole("button", { name: /^云下载，/ }));
  await openFromBubble();
  await waitFor(() => {
    const heading = screen.getByRole("heading", { name: /^云任务$/ });
    expect(heading).not.toBe(previousHeading);
    expect(heading).toHaveFocus();
  });
});

it("§5 announces the login quietly without a visible toast", async () => {
  const control = sessionControl();
  render(<App windowLabel="workspace" sessionPort={sessionPort()} sessionControl={control}
    drivePort={drivePort({}, [])} />);
  control.post({ phase: "launching", session: null });
  control.post({ phase: "authenticated", session: { sessionId: "session-1", accountLabel: "账号 A" } });
  expect(document.querySelector(".mp-login-toast")).toBeNull();
  expect(announcementSpan("已登录")).toBeInTheDocument();
});
