import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LISTING_STALL_TIMEOUT_MS } from "../../src/features/files/hooks/useDirectoryListing";
import type { DriveEntry, DrivePort } from "../../src/features/files";
import { FilesPage } from "../../src/features/files";

const entry: DriveEntry = {
  id: "e1", name: "目录文件", kind: "file", category: "doc",
  sizeBytes: 1, modifiedAt: null, starred: false,
};

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

async function advance(ms: number) {
  await act(async () => { await vi.advanceTimersByTimeAsync(ms); });
}

it("watchdog: a never-settling list request falls into the retryable error state", async () => {
  const listDirectory = vi.fn(() => new Promise<never>(() => {}));
  const drivePort: DrivePort = { listDirectory } as unknown as DrivePort;
  render(<FilesPage sessionId="session" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  await advance(LISTING_STALL_TIMEOUT_MS - 1_000);
  expect(screen.queryByText("重试加载")).toBeNull();
  await advance(2_000);
  expect(screen.getByText("重试加载")).toBeInTheDocument();

  // 重试走 beginRetryInitial（epoch+1），必须顶掉饿死的槽位重新发起请求。
  const before = listDirectory.mock.calls.length;
  fireEvent.click(screen.getByText("重试加载"));
  await advance(10);
  expect(listDirectory).toHaveBeenCalledTimes(before + 1);
});

it("watchdog: a normal response before the deadline never trips the error state", async () => {
  const listDirectory = vi.fn(async () => ({ items: [entry], nextCursor: null }));
  const drivePort: DrivePort = { listDirectory } as unknown as DrivePort;
  render(<FilesPage sessionId="session" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  await advance(LISTING_STALL_TIMEOUT_MS + 5_000);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  expect(screen.queryByText("重试加载")).toBeNull();
});
