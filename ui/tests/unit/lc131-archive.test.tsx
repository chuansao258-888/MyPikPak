import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ArchivePreviewPage, type ArchiveEntry, type ArchivePort } from "../../src/features/archive";
import { zhCN } from "../../src/locales/zh-CN";

const sessionId = "session-lc131";
const entries: ArchiveEntry[] = [
  { path: "a.txt", isDirectory: false, sizeBytes: 10, modifiedAt: null },
  { path: "b.txt", isDirectory: false, sizeBytes: 20, modifiedAt: null },
];

function makePort(overrides: Partial<ArchivePort>): ArchivePort {
  return {
    listEntries: vi.fn().mockResolvedValue({
      archiveName: "fresh.zip",
      encrypted: false,
      passwordRequired: false,
      usesDefaultDestination: false,
      entries,
      nextCursor: null,
    }),
    issueOperationId: vi.fn().mockResolvedValue("op-lc131"),
    startExtract: vi.fn().mockResolvedValue({
      operationId: "op-lc131",
      extractId: "job-lc131",
      state: "extracting",
    }),
    getStatus: vi.fn().mockResolvedValue({
      state: "extracting",
      completedCount: 0,
      totalCount: 0,
      extractId: "job-lc131",
      progress: 33,
    }),
    ...overrides,
  };
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}

afterEach(() => {
  vi.useRealTimers();
});

it("LC-131 R1 maps archive_not_ready to the user message and keeps the retry button", async () => {
  expect(zhCN.cloud.errorText("archive_not_ready")).toBe("服务器还在准备这个压缩包，请稍后再试。");
  const listEntries = vi.fn().mockRejectedValueOnce({
    code: "archive_not_ready",
    messageKey: "archive.not_ready",
    retry: "manual",
  }).mockResolvedValueOnce({
    archiveName: "fresh.zip",
    encrypted: false,
    passwordRequired: false,
    usesDefaultDestination: false,
    entries,
    nextCursor: null,
  });
  const port = makePort({ listEntries });
  render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="arch-1"
      archiveName="fresh.zip"
      folder={{ id: "folder-1", name: "输出" }}
      port={port}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  expect(await screen.findByText("服务器还在准备这个压缩包，请稍后再试。")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByText("a.txt")).toBeVisible();
});

it("LC-131 R2 shows percentage when ARC-03 reports no member counts", async () => {
  vi.useFakeTimers();
  const port = makePort({
    getStatus: vi.fn().mockResolvedValue({
      state: "extracting",
      completedCount: 0,
      totalCount: 0,
      extractId: "job-lc131",
      progress: 33,
    }),
  });
  render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="arch-1"
      archiveName="fresh.zip"
      folder={{ id: "folder-1", name: "输出" }}
      port={port}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  await flush();
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  fireEvent.click(screen.getByRole("button", { name: "确认解压" }));
  await flush();

  await act(async () => {
    vi.advanceTimersByTime(600);
  });
  await flush();

  expect(screen.getByText("已完成 33%")).toBeVisible();
});

it("LC-131 R3 warns after 60 s without progress, polls every 5 s, and recovers on advance", async () => {
  vi.useFakeTimers();
  const getStatus = vi.fn()
    .mockResolvedValue({
      state: "extracting",
      completedCount: 0,
      totalCount: 0,
      extractId: "job-lc131",
      progress: 33,
    });
  const port = makePort({ getStatus });
  render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="arch-1"
      archiveName="fresh.zip"
      folder={{ id: "folder-1", name: "输出" }}
      port={port}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  await flush();
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  fireEvent.click(screen.getByRole("button", { name: "确认解压" }));
  await flush();

  // First poll establishes progress 33%.
  await act(async () => { vi.advanceTimersByTime(600); });
  await flush();
  expect(screen.getByText("已完成 33%")).toBeVisible();

  // Advance exactly 60 s in 600 ms steps (100 polls after the first).
  for (let i = 0; i < 100; i += 1) {
    await act(async () => { vi.advanceTimersByTime(600); });
    await flush();
  }
  expect(screen.getByText("服务器暂时没有进展，可以稍后回来再看。")).toBeVisible();

  const callsAfterStall = getStatus.mock.calls.length;
  await act(async () => { vi.advanceTimersByTime(4_999); });
  await flush();
  expect(getStatus).toHaveBeenCalledTimes(callsAfterStall);

  // Next answer moves forward: exit stall state.
  getStatus.mockResolvedValueOnce({
    state: "extracting",
    completedCount: 0,
    totalCount: 0,
    extractId: "job-lc131",
    progress: 50,
  });
  await act(async () => { vi.advanceTimersByTime(1); });
  await flush();
  expect(getStatus).toHaveBeenCalledTimes(callsAfterStall + 1);
  expect(screen.getByText("已完成 50%")).toBeVisible();
  expect(screen.queryByText("服务器暂时没有进展，可以稍后回来再看。")).toBeNull();
  expect(port.startExtract).toHaveBeenCalledTimes(1);
});

it("LC-131 R4 shows retry wording and 重新解压 reopens confirm panel with same selection and folder", async () => {
  vi.useFakeTimers();
  const port = makePort({
    getStatus: vi.fn().mockResolvedValue({
      state: "failed",
      completedCount: 0,
      totalCount: 0,
      extractId: "job-lc131",
      progress: 0,
    }),
  });
  render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="arch-1"
      archiveName="fresh.zip"
      folder={{ id: "folder-1", name: "输出" }}
      port={port}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  await flush();

  // Select only the first file.
  fireEvent.click(screen.getByRole("checkbox", { name: "取消选择 b.txt" }));
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  fireEvent.click(screen.getByRole("button", { name: "确认解压" }));
  await flush();

  await act(async () => { vi.advanceTimersByTime(600); });
  await flush();

  expect(screen.getByText("解压没有成功。刚上传的压缩包请等一两分钟再试。")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "重新解压" }));

  const panel = screen.getByRole("region", { name: "在线解压" });
  expect(panel).toBeVisible();
  expect(panel).toHaveTextContent("已选 1 项");
  expect(panel).toHaveTextContent("将解压到「输出」。");
});

async function runTo(status: Awaited<ReturnType<ArchivePort["getStatus"]>>, polls: number) {
  vi.useFakeTimers();
  render(
    <ArchivePreviewPage
      sessionId={sessionId}
      archiveFileId="arch-1"
      archiveName="fresh.zip"
      folder={{ id: "folder-1", name: "输出" }}
      port={makePort({ getStatus: vi.fn().mockResolvedValue(status) })}
      canExtract
      onBack={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  await flush();
  fireEvent.click(screen.getByRole("button", { name: "解压" }));
  fireEvent.click(screen.getByRole("button", { name: "确认解压" }));
  await flush();
  for (let i = 0; i < polls; i += 1) {
    await act(async () => { vi.advanceTimersByTime(600); });
    await flush();
  }
}

it("LC-131 R3 never says the server stands still when it reports no progress at all", async () => {
  await runTo({ state: "extracting", completedCount: 0, totalCount: 2, extractId: "job-lc131", progress: null }, 102);
  expect(screen.getByText("还在解压，可以稍后回来再看。")).toBeVisible();
  expect(screen.queryByText("服务器暂时没有进展，可以稍后回来再看。")).toBeNull();
});

it("LC-131 R4 does not advise waiting when the drive is full", async () => {
  await runTo({ state: "failed", completedCount: 0, totalCount: 0, extractId: "job-lc131", errorCode: "drive_space_full" }, 1);
  expect(screen.getByText("解压没有完成。")).toBeVisible();
  expect(screen.queryByText(/请等一两分钟再试/)).toBeNull();
});
