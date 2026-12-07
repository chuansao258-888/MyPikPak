import { act, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { TrashPage, type TrashEntry, type TrashPort } from "../../src/features/trash";
import { SharesPage } from "../../src/features/shares";
import type { SharePage, ShareRecord } from "../../src/features/shares/state/types";
import { CloudTasksPage, type CloudPage, type CloudPort } from "../../src/features/cloud-downloads";
import { sharePort } from "./share-fixture";

const trashEntry = (id: string, name: string): TrashEntry => ({
  id, name, kind: "file", category: "doc", sizeBytes: null, deletedAt: null,
  originalParentId: null, originalPathLabel: "根目录", retentionLabel: null,
});

const trashPage = (id: string, name: string) => ({
  items: [trashEntry(id, name)], nextCursor: null, discoveredTotalCount: 1, scopeEpoch: 1,
});

const shareRecord = (id: string, name: string): ShareRecord => ({
  id, name, status: "active", expirationDisplayLabel: null, createdAt: null,
  modifiedAt: null, sizeBytes: null, viewCount: null, saveCount: null,
  followerCount: null, fileCount: null, entryKind: null,
});

const sharePage = (id: string, name: string): SharePage => ({
  items: [shareRecord(id, name)], nextCursor: null,
  counts: { all: 1, active: 1, expired: 0 },
});

const cloudTask = (id: string, name: string) => ({
  taskId: id, kind: "url" as const, state: "running" as const, fileName: name,
  sizeBytes: 1024, progressPermille: 400, errorCode: null,
});

const cloudPage = (id: string, name: string): CloudPage => ({
  tasks: [cloudTask(id, name)], nextCursor: null, pending: [],
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
}

it("STU-B04 trash paints the persisted page before the silent refresh", async () => {
  const refresh = deferred<ReturnType<typeof trashPage>>();
  const list = vi.fn<TrashPort["list"]>().mockReturnValue(refresh.promise);
  render(
    <TrashPage
      sessionId="s"
      trashPort={{ list, loadSnapshot: async () => trashPage("snap", "快照文件.pdf") }}
      onSessionChanged={vi.fn()}
    />,
  );

  expect(await screen.findByRole("option", { name: /快照文件.pdf/ })).toBeVisible();
  expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();

  await act(async () => { refresh.resolve(trashPage("live", "刷新文件.pdf")); });
  expect(await screen.findByRole("option", { name: /刷新文件.pdf/ })).toBeVisible();
  expect(screen.queryByRole("option", { name: /快照文件.pdf/ })).not.toBeInTheDocument();
});

it("STU-B04 trash keeps the snapshot silently when the refresh fails", async () => {
  const list = vi.fn<TrashPort["list"]>().mockRejectedValue({
    code: "network", messageKey: "drive.network_error", retry: "manual",
  });
  render(
    <TrashPage
      sessionId="s"
      trashPort={{ list, loadSnapshot: async () => trashPage("snap", "快照文件.pdf") }}
      onSessionChanged={vi.fn()}
    />,
  );

  expect(await screen.findByRole("option", { name: /快照文件.pdf/ })).toBeVisible();
  await waitFor(() => expect(list).toHaveBeenCalled());
  expect(screen.getByRole("option", { name: /快照文件.pdf/ })).toBeVisible();
  expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
  expect(screen.queryByText("暂时无法读取回收站")).not.toBeInTheDocument();
});

it("STU-B04 shares paint the persisted page before the silent refresh", async () => {
  const refresh = deferred<SharePage>();
  const list = vi.fn().mockReturnValue(refresh.promise);
  render(
    <SharesPage
      sessionId="session"
      port={sharePort({ list, loadSnapshot: async () => sharePage("snap", "快照分享.mp4") })}
      contentRevision={0}
      onSessionChanged={vi.fn()}
    />,
  );

  expect(await screen.findByText("快照分享.mp4")).toBeVisible();
  expect(screen.queryByText("正在读取分享…")).not.toBeInTheDocument();

  await act(async () => { refresh.resolve(sharePage("live", "刷新分享.mp4")); });
  expect(await screen.findByText("刷新分享.mp4")).toBeVisible();
  expect(screen.queryByText("快照分享.mp4")).not.toBeInTheDocument();
});

it("STU-B04 shares keep the snapshot silently when the refresh fails", async () => {
  const list = vi.fn().mockRejectedValue({
    code: "network_failed", messageKey: "errors.network_failed", retry: "manual",
  });
  render(
    <SharesPage
      sessionId="session"
      port={sharePort({ list, loadSnapshot: async () => sharePage("snap", "快照分享.mp4") })}
      contentRevision={0}
      onSessionChanged={vi.fn()}
    />,
  );

  expect(await screen.findByText("快照分享.mp4")).toBeVisible();
  await waitFor(() => expect(list).toHaveBeenCalled());
  expect(screen.getByText("快照分享.mp4")).toBeVisible();
  expect(screen.queryByText("正在读取分享…")).not.toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "重新读取" })).not.toBeInTheDocument();
});

function cloudPort(overrides: Partial<CloudPort>): CloudPort {
  return {
    pickTorrent: vi.fn(),
    precheck: vi.fn(),
    createTasks: vi.fn(),
    reconcileSubmission: vi.fn(),
    listTasks: vi.fn(),
    subscribe: vi.fn(() => () => undefined),
    setPolling: vi.fn().mockResolvedValue({ enabled: true }),
    removeTask: vi.fn().mockResolvedValue(true),
    readClipboardMagnet: vi.fn(),
    ...overrides,
  };
}

function renderCloud(port: CloudPort) {
  return render(
    <CloudTasksPage
      sessionId="session"
      port={port}
      snapshot={null}
      snapshotError={null}
      canCreate={false}
      canRemove={false}
      canReconcile={false}
      refreshToken={0}
      onNewTask={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
}

it("STU-B04 cloud tasks paint the persisted page before the silent refresh", async () => {
  const refresh = deferred<CloudPage>();
  const listTasks = vi.fn().mockReturnValue(refresh.promise);
  renderCloud(cloudPort({ listTasks, loadSnapshot: async () => cloudPage("snap", "快照任务.mkv") }));

  expect(await screen.findByText("快照任务.mkv")).toBeVisible();
  expect(screen.queryByText("正在读取云任务")).not.toBeInTheDocument();

  await act(async () => { refresh.resolve(cloudPage("live", "刷新任务.mkv")); });
  expect(await screen.findByText("刷新任务.mkv")).toBeVisible();
  expect(screen.queryByText("快照任务.mkv")).not.toBeInTheDocument();
});

it("STU-B04 cloud tasks keep the snapshot silently when the refresh fails", async () => {
  const listTasks = vi.fn().mockRejectedValue({
    code: "network_failed", messageKey: "cloud.network_failed", retry: "manual",
  });
  renderCloud(cloudPort({ listTasks, loadSnapshot: async () => cloudPage("snap", "快照任务.mkv") }));

  expect(await screen.findByText("快照任务.mkv")).toBeVisible();
  await waitFor(() => expect(listTasks).toHaveBeenCalled());
  expect(screen.getByText("快照任务.mkv")).toBeVisible();
  expect(screen.queryByText("正在读取云任务")).not.toBeInTheDocument();
  expect(screen.queryByText("暂时无法读取云任务")).not.toBeInTheDocument();
});