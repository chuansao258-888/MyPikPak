import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { ArchivePreviewPage } from "../../src/features/archive";
import type { ArchiveEntry, ArchivePort } from "../../src/features/archive";

const sessionId = "session-1";
const entries: ArchiveEntry[] = [
  { path: "a.txt", isDirectory: false, sizeBytes: 10, modifiedAt: null },
  { path: "b.txt", isDirectory: false, sizeBytes: 20, modifiedAt: null },
];

const listFolders = vi.fn().mockResolvedValue({
  items: [{ id: "target-1", name: "解压输出", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
  nextCursor: null,
});

function basePort(overrides: Partial<ArchivePort>): ArchivePort {
  return {
    listEntries: vi.fn().mockResolvedValue({
      archiveName: "归档包.zip", encrypted: false, passwordRequired: false, usesDefaultDestination: false, entries, nextCursor: null,
    }),
    issueOperationId: vi.fn().mockResolvedValue("op-7"),
    startExtract: vi.fn(),
    getStatus: vi.fn(),
    ...overrides,
  };
}

async function startExtraction(port: ArchivePort) {
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-1" archiveName="配乐参考.zip"
      port={port} canExtract listFolders={listFolders} onBack={vi.fn()} onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()} />,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  const picker = await screen.findByRole("dialog", { name: "选择解压位置" });
  await user.click(await within(picker).findByRole("option", { name: "解压输出" }));
  await user.click(within(picker).getByRole("button", { name: "解压到此处" }));
  await user.click(await screen.findByRole("button", { name: "确认解压" }));
  return user;
}

it("confirms PikPak's default destination without opening the folder picker", async () => {
  const listDefault = vi.fn().mockResolvedValue({
    archiveName: "归档包.zip",
    encrypted: false,
    passwordRequired: false,
    usesDefaultDestination: true,
    entries,
    nextCursor: null,
  });
  const folders = vi.fn();
  const port = basePort({
    listEntries: listDefault,
    startExtract: vi.fn().mockResolvedValue({ operationId: "op-7", extractId: "job-7", state: "extracting" }),
    getStatus: vi.fn().mockResolvedValue({ state: "completed", completedCount: 2, totalCount: 2, extractId: "job-7" }),
  });
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-1" archiveName="归档包.zip"
      port={port} canExtract listFolders={folders} onBack={vi.fn()} onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()} />,
  );

  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  expect(screen.getByText("将解压到压缩包所在的文件夹。")).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "选择解压位置" })).toBeNull();
  expect(folders).not.toHaveBeenCalled();
  expect(port.startExtract).not.toHaveBeenCalled();

  await user.click(screen.getByRole("button", { name: "确认解压" }));
  expect(port.issueOperationId).toHaveBeenCalledWith(expect.objectContaining({ targetFolderId: null }));
  expect(port.startExtract).toHaveBeenCalledWith(expect.objectContaining({
    operationId: "op-7",
    targetFolderId: null,
  }));
  expect(await screen.findByText("解压完成", {}, { timeout: 3000 })).toBeVisible();
  expect(screen.getByText("已解压到「归档包」。")).toBeVisible();
  // Without the id of the new folder there is nothing to open, and the server chose the place: no 更改 either.
  expect(screen.queryByRole("button", { name: "更改" })).toBeNull();
  expect(screen.queryByRole("button", { name: "打开文件夹" })).toBeNull();
});

/** The route that names its own target (ARC-B); `folder` is what the opening list knows of the place. */
function openOwnTarget(folder?: { id: string; name: string }) {
  const port = basePort({
    startExtract: vi.fn().mockResolvedValue({ operationId: "op-7", extractId: "job-7", state: "extracting" }),
    getStatus: vi.fn().mockResolvedValue({ state: "completed", completedCount: 2, totalCount: 2, extractId: "job-7" }),
  });
  const onOpenFolder = vi.fn();
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-1" archiveName="归档包.zip" folder={folder}
      port={port} canExtract listFolders={listFolders} onBack={vi.fn()} onOpenFolder={onOpenFolder}
      onSessionChanged={vi.fn()} />,
  );
  return { port, onOpenFolder };
}

it("LC-58 the folder of the archive is the target at once, and both routes end with the same words", async () => {
  const { port, onOpenFolder } = openOwnTarget({ id: "folder-9", name: "旅行照片" });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  const panel = screen.getByRole("region", { name: "在线解压" });
  expect(within(panel).getByText("将解压到「旅行照片」。")).toBeVisible();
  expect(screen.queryByRole("dialog", { name: "选择解压位置" })).toBeNull();
  await user.click(within(panel).getByRole("button", { name: "确认解压" }));
  expect(port.issueOperationId).toHaveBeenCalledWith(expect.objectContaining({ targetFolderId: "folder-9" }));
  expect(port.startExtract).toHaveBeenCalledWith(expect.objectContaining({ targetFolderId: "folder-9" }));
  expect(await screen.findByText("已解压到「旅行照片」。", {}, { timeout: 3000 })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "打开文件夹" }));
  expect(onOpenFolder).toHaveBeenCalledExactlyOnceWith("folder-9");
});

it("A7 LC-58 更改 opens the picker and its choice replaces the target", async () => {
  const { port } = openOwnTarget({ id: "folder-9", name: "旅行照片" });
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  await user.click(screen.getByRole("button", { name: "更改" }));
  const picker = await screen.findByRole("dialog", { name: "选择解压位置" });
  await user.click(await within(picker).findByRole("option", { name: "解压输出" }));
  await user.click(within(picker).getByRole("button", { name: "解压到此处" }));
  expect(await screen.findByText("将解压到「解压输出」。")).toBeVisible();
  await user.click(screen.getByRole("checkbox", { name: "取消选择 b.txt" }));
  await user.click(screen.getByRole("button", { name: /^解压$/ }));
  expect(screen.getByText("将解压到「解压输出」。")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "确认解压" }));
  expect(port.startExtract).toHaveBeenCalledWith(expect.objectContaining({ targetFolderId: "target-1" }));
});

it("LC-58 only an archive in the root or from an unknown place asks for the target first", async () => {
  openOwnTarget();
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  expect(await screen.findByRole("dialog", { name: "选择解压位置" })).toBeVisible();
  expect(screen.queryByRole("region", { name: "在线解压" })).toBeNull();
});

it("LC-30(b) completed default extraction offers 打开文件夹 when resultFolderId is present", async () => {
  const onOpenFolder = vi.fn();
  const listDefault = vi.fn().mockResolvedValue({
    archiveName: "剧场版.tar.gz",
    encrypted: false,
    passwordRequired: false,
    usesDefaultDestination: true,
    entries,
    nextCursor: null,
  });
  const port = basePort({
    listEntries: listDefault,
    startExtract: vi.fn().mockResolvedValue({ operationId: "op-9", extractId: "job-9", state: "extracting" }),
    getStatus: vi.fn().mockResolvedValue({
      state: "completed", completedCount: 2, totalCount: 2, extractId: "job-9", resultFolderId: "extract-folder-op-9",
    }),
  });
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-9" archiveName="剧场版.tar.gz"
      port={port} canExtract listFolders={vi.fn()} onBack={vi.fn()} onOpenFolder={onOpenFolder}
      onSessionChanged={vi.fn()} />,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  expect(screen.getByText("将解压到压缩包所在的文件夹。")).toBeVisible();
  await user.click(screen.getByRole("button", { name: "确认解压" }));
  expect(await screen.findByText("已解压到「剧场版」。", {}, { timeout: 3000 })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "打开文件夹" }));
  expect(onOpenFolder).toHaveBeenCalledExactlyOnceWith("extract-folder-op-9");
});

it("LC-28(e) shows generic unreadable archive message on archive list failures", async () => {
  const port = basePort({
    listEntries: vi.fn().mockRejectedValue({
      code: "invalid_response", messageKey: "archive.invalid_response", retry: "manual",
    }),
  });
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-1" archiveName="损坏.zip"
      port={port} canExtract={false} listFolders={vi.fn()} onBack={vi.fn()} onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()} />,
  );
  expect(await screen.findByText("暂时无法读取这个压缩包，请稍后重试。")).toBeVisible();
});

it("never resubmits a lost extract receipt and reconciles only by the original operationId", async () => {
  const startExtract = vi.fn().mockRejectedValue({
    code: "outcome_unknown", messageKey: "archive.outcome_unknown", retry: "reconcile",
  });
  const getStatus = vi.fn()
    .mockResolvedValueOnce({ state: "extracting", completedCount: 1, totalCount: 2, extractId: null })
    .mockResolvedValue({ state: "completed", completedCount: 2, totalCount: 2, extractId: "job-7" });
  const port = basePort({ startExtract, getStatus });
  const user = await startExtraction(port);
  expect(await screen.findByText("解压结果待核对")).toBeVisible();
  expect(startExtract).toHaveBeenCalledTimes(1);
  expect(port.issueOperationId).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("button", { name: /重新提交|重试/ })).toBeNull();
  const panel = screen.getByRole("region", { name: "解压进度" });
  await user.click(within(panel).getByRole("button", { name: "核对状态" }));
  expect(getStatus).toHaveBeenLastCalledWith({ expectedSessionId: sessionId, operationId: "op-7" });
  expect(await screen.findByText("解压任务 · 处理中")).toBeVisible();
  expect(await screen.findByText("解压完成", {}, { timeout: 3000 })).toBeVisible();
  expect(startExtract).toHaveBeenCalledTimes(1);
  expect(port.issueOperationId).toHaveBeenCalledTimes(1);
  expect(getStatus.mock.calls.every(([input]) => input.operationId === "op-7")).toBe(true);
});

it("shows remote wrong-password failures without re-submitting or reconcile button (LC-30c)", async () => {
  const startExtract = vi.fn().mockResolvedValue({ operationId: "op-7", extractId: "job-7", state: "extracting" });
  const getStatus = vi.fn().mockResolvedValue({
    state: "failed_wrong_password", completedCount: 0, totalCount: 2, extractId: "job-7",
  });
  const port = basePort({ startExtract, getStatus });
  await startExtraction(port);
  expect(await screen.findByText("密码错误", {}, { timeout: 3000 })).toBeVisible();
  expect(screen.getByText("本次解压未完成，可返回后使用正确密码重试。")).toBeVisible();
  expect(startExtract).toHaveBeenCalledTimes(1);
  expect(port.issueOperationId).toHaveBeenCalledTimes(1);
  const panel = screen.getByRole("region", { name: "解压进度" });
  expect(within(panel).queryByRole("button", { name: "核对状态" })).toBeNull();
  expect(screen.queryByRole("button", { name: "确认解压" })).toBeNull();
  expect(screen.queryByRole("button", { name: /重新提交|重试/ })).toBeNull();
  expect(await within(panel).findByRole("button", { name: "返回文件" })).toBeVisible();
  await waitFor(() => expect(getStatus).toHaveBeenCalledWith({ expectedSessionId: sessionId, operationId: "op-7" }));
  expect(startExtract).toHaveBeenCalledTimes(1);
});

it("LC-30(c) hides reconcile button on completed and corrupted terminal extraction states", async () => {
  for (const state of ["completed", "failed_corrupted"] as const) {
    const startExtract = vi.fn().mockResolvedValue({ operationId: "op-8", extractId: "job-8", state: "extracting" });
    const getStatus = vi.fn().mockResolvedValue({ state, completedCount: 2, totalCount: 2, extractId: "job-8" });
    await startExtraction(basePort({ startExtract, getStatus }));
    await waitFor(() => expect(getStatus).toHaveBeenCalled());
    const panel = screen.getByRole("region", { name: "解压进度" });
    await waitFor(() => expect(within(panel).queryByRole("button", { name: "停止观察" })).toBeNull());
    expect(within(panel).queryByRole("button", { name: "核对状态" })).toBeNull();
    cleanup();
  }
});

it("publishes archive success feedback to the App coordinator when observation stops", async () => {
  const startExtract = vi.fn().mockResolvedValue({ operationId: "op-7", extractId: "job-7", state: "extracting" });
  const publishFeedback = vi.fn();
  const port = basePort({ startExtract, getStatus: vi.fn() });
  render(
    <ArchivePreviewPage sessionId={sessionId} archiveFileId="fixture-archive-1" archiveName="配乐参考.zip"
      port={port} canExtract listFolders={listFolders} onBack={vi.fn()} onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()} onPublishFeedback={publishFeedback} />,
  );
  const user = userEvent.setup();
  await user.click(await screen.findByRole("button", { name: "解压" }));
  const picker = await screen.findByRole("dialog", { name: "选择解压位置" });
  await user.click(await within(picker).findByRole("option", { name: "解压输出" }));
  await user.click(within(picker).getByRole("button", { name: "解压到此处" }));
  await user.click(await screen.findByRole("button", { name: "确认解压" }));
  const progress = await screen.findByRole("region", { name: "解压进度" });
  await user.click(within(progress).getByRole("button", { name: "停止观察" }));
  expect(publishFeedback).toHaveBeenCalledExactlyOnceWith("已停止观察，解压仍在云端继续。", "pause");
  expect(screen.queryByText("已停止观察，解压仍在云端继续。")).toBeNull();
});

it("stops polling, disables reconciliation, and renders 解压失败 on failed extract state", async () => {
  const startExtract = vi.fn().mockResolvedValue({ operationId: "op-7", extractId: "job-7", state: "extracting" });
  const getStatus = vi.fn().mockResolvedValue({
    state: "failed", completedCount: 0, totalCount: 2, extractId: "job-7",
  });
  const port = basePort({ startExtract, getStatus });
  await startExtraction(port);

  expect(await screen.findByText("解压失败", {}, { timeout: 3000 })).toBeVisible();
  expect(screen.getByText("解压没有成功。刚上传的压缩包请等一两分钟再试。")).toBeVisible();

  const panel = screen.getByRole("region", { name: "解压进度" });
  expect(panel.querySelector(".mp-archive-extract-icon--failed")).not.toBeNull();
  expect(within(panel).queryByRole("button", { name: "核对状态" })).toBeNull();
  expect(within(panel).getByRole("button", { name: "返回文件" })).toBeVisible();

  // Confirm polling does not continue after reaching terminal "failed" state.
  await new Promise((resolve) => setTimeout(resolve, 750));
  expect(getStatus).toHaveBeenCalledTimes(1);
  expect(startExtract).toHaveBeenCalledTimes(1);
});
