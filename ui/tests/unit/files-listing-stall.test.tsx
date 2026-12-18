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
  expect(screen.queryByText("重试")).toBeNull();
  await advance(2_000);
  expect(screen.getByText("重试")).toBeInTheDocument();

  // 重试走 beginRetryInitial（epoch+1），必须顶掉饿死的槽位重新发起请求。
  const before = listDirectory.mock.calls.length;
  fireEvent.click(screen.getByText("重试"));
  await advance(10);
  expect(listDirectory).toHaveBeenCalledTimes(before + 1);
});

it("sort change paints local rows and a stalled silent revalidation never blanks them", async () => {
  const listDirectory = vi.fn((input: { localOnly?: boolean }) => (
    input.localOnly === false
      ? new Promise<never>(() => {})
      : Promise.resolve({ items: [entry], nextCursor: null })
  ));
  const drivePort: DrivePort = { listDirectory } as unknown as DrivePort;
  render(<FilesPage sessionId="session" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  await advance(10);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "排序" }));
  fireEvent.click(screen.getByRole("menuitemradio", { name: "大小（从大到小）" }));
  await advance(10);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  await advance(LISTING_STALL_TIMEOUT_MS + 5_000);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  expect(screen.queryByText("重试")).toBeNull();
  expect(listDirectory.mock.calls.some(([input]) => input.localOnly === false)).toBe(true);
});

it("watchdog: a normal response before the deadline never trips the error state", async () => {
  const listDirectory = vi.fn(async () => ({ items: [entry], nextCursor: null }));
  const drivePort: DrivePort = { listDirectory } as unknown as DrivePort;
  render(<FilesPage sessionId="session" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  await advance(LISTING_STALL_TIMEOUT_MS + 5_000);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  expect(screen.queryByText("重试")).toBeNull();
});

it("BRW-B23 / UX-01: filter change during in-flight facet pagination drops stale unfiltered tail and loads page 2 folders", async () => {
  const folders: DriveEntry[] = Array.from({ length: 3 }, (_, i) => ({
    id: `folder-${i}`,
    name: i === 2 ? "夏日精选" : `文件夹-${String(i + 1).padStart(2, "0")}`,
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: `2026-11-${String(28 - i * 5).padStart(2, "0")}T10:00:00Z`,
    starred: false,
  }));
  const files: DriveEntry[] = Array.from({ length: 6 }, (_, i) => ({
    id: `file-${i}`,
    name: `未筛选图片-${String(i + 1).padStart(2, "0")}.jpg`,
    kind: "file",
    category: "image",
    sizeBytes: 1024,
    modifiedAt: `2026-11-${String(27 - i).padStart(2, "0")}T09:00:00Z`,
    starred: false,
  }));
  const allEntries = [folders[0]!, ...files, folders[1]!, folders[2]!];
  const pageWidth = 2;

  let releaseStaleAppend!: () => void;
  const staleAppendGate = new Promise<void>((resolve) => {
    releaseStaleAppend = resolve;
  });

  const listFacet = vi.fn(async (input: { filterCategory?: string; cursor?: string }) => {
    if ((input.filterCategory ?? "all") === "all" && input.cursor === "4") {
      await staleAppendGate;
    }
    const filtered = (input.filterCategory ?? "all") === "folder"
      ? allEntries.filter((item) => item.kind === "folder")
      : allEntries;
    const start = input.cursor ? Number(input.cursor) : 0;
    const end = start + pageWidth;
    return {
      items: filtered.slice(start, end),
      nextCursor: end < filtered.length ? String(end) : null,
    };
  });
  const drivePort: DrivePort = {
    listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
    listFacet,
  } as unknown as DrivePort;

  render(
    <FilesPage sessionId="session-facet" facet="recent" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />,
  );
  await advance(10);
  // Page 3 (cursor "4") of unfiltered "all" is now in flight (4 > 3 folders).
  expect(listFacet).toHaveBeenCalledWith(expect.objectContaining({ cursor: "4", filterCategory: "all" }));

  fireEvent.click(screen.getByRole("button", { name: "文件夹" }));
  expect(screen.getByRole("button", { name: "文件夹" })).toHaveAttribute("aria-pressed", "true");

  releaseStaleAppend();
  await advance(20);

  expect(screen.getByText("夏日精选")).toBeInTheDocument();
  expect(screen.queryByText(/未筛选图片-/)).toBeNull();
  expect(screen.getAllByRole("option").map((el) => el.getAttribute("data-entry-id"))).toEqual([
    "folder-0",
    "folder-1",
    "folder-2",
  ]);
});

it("BRW-B23: multi-page lf1: local refresh drains before stalled network revalidation and next filter supersedes stall", async () => {
  const folder1: DriveEntry = {
    id: "f1", name: "第一页本地目录", kind: "folder", category: "folder",
    sizeBytes: null, modifiedAt: null, starred: false,
  };
  const folder2: DriveEntry = {
    id: "f2", name: "第二页本地目录", kind: "folder", category: "folder",
    sizeBytes: null, modifiedAt: null, starred: false,
  };
  const listDirectory = vi.fn((input: { filterCategory?: string; localOnly?: boolean; cursor?: string }) => {
    if (input.localOnly === false) {
      return new Promise<never>(() => {});
    }
    if (input.filterCategory === "folder") {
      return input.cursor === "lf1:2"
        ? Promise.resolve({ items: [folder2], nextCursor: null })
        : Promise.resolve({ items: [folder1], nextCursor: "lf1:2" });
    }
    return Promise.resolve({ items: [entry], nextCursor: null });
  });
  const drivePort: DrivePort = { listDirectory } as unknown as DrivePort;

  render(<FilesPage sessionId="session-lf1" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  await advance(10);
  expect(screen.getByText("目录文件")).toBeInTheDocument();

  fireEvent.click(screen.getByRole("button", { name: "文件夹" }));
  await advance(10);
  expect(screen.getByText("第一页本地目录")).toBeInTheDocument();
  expect(screen.getByText("第二页本地目录")).toBeInTheDocument();
  expect(screen.queryByText("目录文件")).toBeNull();

  // While localOnly:false for "folder" is still stalled in flight, switching back to "全部" paints local rows immediately.
  fireEvent.click(screen.getByRole("button", { name: "全部" }));
  await advance(10);
  expect(screen.getByText("目录文件")).toBeInTheDocument();
  expect(screen.queryByText("第一页本地目录")).toBeNull();
});
