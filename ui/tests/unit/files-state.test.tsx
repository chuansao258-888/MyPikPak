import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import {
  beginDirectoryNavigation,
  beginLoadMore,
  createInitialFilesState,
  FilesPage,
  selectFilesEntry,
  setFilesViewMode,
  settleFilesRequest,
  toggleSelectAllLoaded,
  type DriveEntry,
  type DriveListOutput,
  type DrivePort,
} from "../../src/features/files";

function makeDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const sampleRootPage1: DriveEntry[] = [
  {
    id: "dir-a",
    name: "目录A",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: "2026-11-22T10:00:00Z",
  },
  {
    id: "dir-b",
    name: "目录B",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    modifiedAt: null,
  },
  {
    id: "file-null-meta",
    name: "未知属性.bin",
    kind: "file",
    category: "other",
    sizeBytes: null,
    modifiedAt: null,
  },
];

describe("files state, pagination fence, and selection ownership (FE-AC-03 / FE-AC-09 / FE-01-PR-04)", () => {
  it("renders a static root summary and clickable ancestors only inside directories", async () => {
    const originalWidth = window.innerWidth;
    window.innerWidth = 1440;
    onTestFinished(() => { window.innerWidth = originalWidth; });
    const user = userEvent.setup();
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async ({ parentId }) => ({
        items: !parentId ? [sampleRootPage1[0]!] : parentId === "dir-a" ? [sampleRootPage1[1]!] : [],
        nextCursor: null,
      })),
    };
    render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />,
    );

    expect(screen.getByRole("heading", { name: "全部文件" })).toBeInTheDocument();
    expect(await screen.findByText("云盘 / 根目录 · 1 个项目")).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "目录路径" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "展开上级目录" })).not.toBeInTheDocument();

    await user.dblClick(screen.getByRole("option", { name: /目录A/ }));
    await user.dblClick(await screen.findByRole("option", { name: /目录B/ }));
    const path = within(screen.getByRole("navigation", { name: "目录路径" }));
    expect(screen.getByRole("heading", { name: "目录B" })).toBeInTheDocument();
    expect(path.getByRole("button", { name: "全部文件" })).toBeEnabled();
    expect(path.getByRole("button", { name: "目录A" })).toBeEnabled();
    expect(path.getByText("目录B")).toHaveAttribute("aria-current", "location");
    expect(path.queryByRole("button", { name: "目录B" })).not.toBeInTheDocument();
    expect(path.queryByText(/根目录|个项目/)).not.toBeInTheDocument();
    await user.click(path.getByRole("button", { name: "目录A" }));
    expect(await screen.findByRole("heading", { name: "目录A" })).toBeInTheDocument();
    await user.click(path.getByRole("button", { name: "全部文件" }));
    expect(await screen.findByText("云盘 / 根目录 · 1 个项目")).toBeInTheDocument();
  });

  it("fences BOTH stale success AND stale session_changed errors without clearing B or notifying app/", () => {
    // Session A starts initial request
    const stateA = createInitialFilesState("session-a");
    const scopeA = stateA.inFlight!;

    // User switches to Session B (new state & new active scope)
    let stateB = createInitialFilesState("session-b");
    const scopeB = stateB.inFlight!;
    stateB = settleFilesRequest(stateB, scopeB, {
      ok: true,
      data: {
        items: [
          {
            id: "b-item-1",
            name: "B目录文件.mp4",
            kind: "file",
            category: "video",
            sizeBytes: 4096,
            modifiedAt: "2026-11-22T12:00:00Z",
          },
        ],
        nextCursor: null,
      },
    }).state;
    stateB = selectFilesEntry(stateB, "b-item-1", false);

    // Late A error arrives with code: "session_changed" — must NOT clear B and must NOT notify app/!
    const staleErrorResult = settleFilesRequest(stateB, scopeA, {
      ok: false,
      error: { code: "session_changed", messageKey: "session.changed", retry: "none" },
    });
    expect(staleErrorResult.notifySessionChanged).toBe(false);
    expect(staleErrorResult.state).toBe(stateB);
    expect(staleErrorResult.state.items.map((i) => i.id)).toEqual(["b-item-1"]);
    expect(staleErrorResult.state.selectedIds).toEqual(["b-item-1"]);

    // Active scope in B returning session_changed DOES notify app/!
    const stateBLoadingMore = beginDirectoryNavigation(stateB, {
      parentId: "b-sub",
      breadcrumbs: [
        { id: null, name: "全部文件" },
        { id: "b-sub", name: "子目录" },
      ],
    });
    const activeScope = stateBLoadingMore.inFlight!;
    const activeSessionChanged = settleFilesRequest(stateBLoadingMore, activeScope, {
      ok: false,
      error: { code: "session_changed", messageKey: "session.changed", retry: "none" },
    });
    expect(activeSessionChanged.notifySessionChanged).toBe(true);
  });

  it("stops paging with stopped_duplicate_cursor on repeated cursor while preserving loaded entries", () => {
    let s = createInitialFilesState("s1");
    s = settleFilesRequest(s, s.inFlight!, {
      ok: true,
      data: { items: [sampleRootPage1[0]!], nextCursor: "c1" },
    }).state;
    expect(s.paginationStatus).toBe("has_more");

    s = beginLoadMore(s);
    s = settleFilesRequest(s, s.inFlight!, {
      ok: true,
      data: { items: [sampleRootPage1[1]!], nextCursor: "c1" },
    }).state;

    expect(s.paginationStatus).toBe("stopped_duplicate_cursor");
    expect(s.nextCursor).toBeNull();
    expect(s.items.map((i) => i.id)).toEqual(["dir-a", "dir-b"]);
    // Further beginLoadMore calls are no-ops
    expect(beginLoadMore(s)).toBe(s);
  });

  it("preserves selection across grid/list toggle and clears selection on directory navigation", () => {
    let s = createInitialFilesState("s1");
    s = settleFilesRequest(s, s.inFlight!, {
      ok: true,
      data: { items: sampleRootPage1, nextCursor: null },
    }).state;

    s = selectFilesEntry(s, "dir-a", false);
    expect(s.selectedIds).toEqual(["dir-a"]);

    s = setFilesViewMode(s, "list");
    expect(s.selectedIds).toEqual(["dir-a"]);
    expect(s.items.map((i) => i.id)).toEqual(["dir-a", "dir-b", "file-null-meta"]);

    s = toggleSelectAllLoaded(s);
    expect(s.selectedIds).toEqual(["dir-a", "dir-b", "file-null-meta"]);

    s = beginDirectoryNavigation(s, {
      parentId: "dir-a",
      breadcrumbs: [
        { id: null, name: "全部文件" },
        { id: "dir-a", name: "目录A" },
      ],
    });
    expect(s.selectedIds).toEqual([]);
  });

  it("renders null metadata as 未知, supports append failure retry preserving rows, empty dir, and ignores late A response after rapid dir switch", async () => {
    const user = userEvent.setup();
    const deferredDirA = makeDeferred<DriveListOutput>();
    const onSessionChanged = vi.fn();

    const listSpy = vi.fn(async (input: { parentId: string | null; cursor?: string }) => {
      if (input.parentId === null && !input.cursor) {
        return { items: sampleRootPage1, nextCursor: "page-2" };
      }
      if (input.parentId === null && input.cursor === "page-2") {
        // First append attempt rejects; retry succeeds
        if (listSpy.mock.calls.filter((c) => c[0].cursor === "page-2").length === 1) {
          throw { code: "network_failed", messageKey: "drive.append_failed", retry: "manual" };
        }
        return {
          items: [
            {
              id: "root-p2-file",
              name: "第二页视频.mp4",
              kind: "file" as const,
              category: "video" as const,
              sizeBytes: 1_048_576,
              modifiedAt: "2026-11-22T09:00:00Z",
            },
          ],
          nextCursor: null,
        };
      }
      if (input.parentId === "dir-a") {
        return deferredDirA.promise;
      }
      if (input.parentId === "dir-b") {
        return { items: [], nextCursor: null };
      }
      return { items: [], nextCursor: null };
    });

    const drivePort: DrivePort = { listDirectory: listSpy };

    render(
      <FilesPage
        sessionId="sess-1"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={onSessionChanged}
      />,
    );

    expect(await screen.findByText("未知属性.bin")).toBeInTheDocument();
    expect(screen.getByText(/未知\s*·\s*未知/)).toBeInTheDocument();

    // Append fails -> keeps existing rows -> retry succeeds -> exhausted
    await user.click(screen.getByRole("button", { name: "加载更多" }));
    expect(await screen.findByText(/加载下一页失败/)).toBeInTheDocument();
    expect(screen.getByText("未知属性.bin")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "重试下一页" }));
    expect(await screen.findByText("第二页视频.mp4")).toBeInTheDocument();
    expect(screen.getByText("已显示全部条目")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "加载更多" })).not.toBeInTheDocument();

    // Switch to list mode retaining selection
    await user.click(screen.getByRole("option", { name: /第二页视频.mp4/ }));
    await user.click(screen.getByRole("button", { name: "列表视图" }));
    const row = screen.getByRole("option", { name: /第二页视频.mp4/ });
    expect(row).toHaveAttribute("aria-selected", "true");
    expect(within(row).getByText("1.0 MB")).toBeInTheDocument();

    // Rapid switch: open dir-a (hangs), immediately open dir-b via breadcrumb/entry, then resolve dir-a late
    await user.dblClick(screen.getByRole("option", { name: /目录A/ }));
    expect(screen.getByText("正在读取目录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "全部文件" }));
    expect(await screen.findByText("目录B")).toBeInTheDocument();

    await user.dblClick(screen.getByRole("option", { name: /目录B/ }));
    expect(await screen.findByText("此文件夹为空")).toBeInTheDocument();

    // Late resolution/error from dir-a must NOT pollute empty dir-b or call onSessionChanged
    await act(async () => {
      deferredDirA.reject({ code: "session_changed", messageKey: "session.changed", retry: "none" });
    });
    expect(screen.getByText("此文件夹为空")).toBeInTheDocument();
    expect(onSessionChanged).not.toHaveBeenCalled();
  });

  it("supports keyboard breadcrumb overflow navigation and focus return on Esc", async () => {
    const user = userEvent.setup();
    const drivePort: DrivePort = {
      async listDirectory(input) {
        const map: Record<string, DriveEntry[]> = {
          __root__: [{ id: "d1", name: "L1", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
          d1: [{ id: "d2", name: "L2", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
          d2: [{ id: "d3", name: "L3", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
          d3: [{ id: "d4", name: "L4", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null }],
          d4: [{ id: "leaf", name: "深层文件.txt", kind: "file", category: "doc", sizeBytes: 120, modifiedAt: null }],
        };
        return { items: map[input.parentId ?? "__root__"] ?? [], nextCursor: null };
      },
    };

    render(
      <FilesPage
        sessionId="s-deep"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
      />,
    );

    for (const folder of ["L1", "L2", "L3", "L4"]) {
      const opt = await screen.findByRole("option", { name: new RegExp(folder) });
      opt.focus();
      await user.keyboard("{Enter}");
    }

    expect(await screen.findByText("深层文件.txt")).toBeInTheDocument();
    const overflowBtn = screen.getByRole("button", { name: "展开上级目录" });
    overflowBtn.focus();
    await user.keyboard("{Enter}");

    const menu = screen.getByRole("menu", { name: "上级目录列表" });
    expect(within(menu).getByRole("menuitem", { name: "全部文件" })).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(within(menu).getByRole("menuitem", { name: "L1" })).toHaveFocus();

    await user.keyboard("{Escape}");
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
    expect(overflowBtn).toHaveFocus();
  });

  it("never reverts to loading when a newer response and a stale response resolve in the same act tick", async () => {
    const user = userEvent.setup();
    const deferredDirA = makeDeferred<DriveListOutput>();
    const deferredRootReturn = makeDeferred<DriveListOutput>();
    let rootCallCount = 0;

    const drivePort: DrivePort = {
      async listDirectory(input) {
        if (input.parentId === null) {
          rootCallCount += 1;
          if (rootCallCount === 1) {
            return { items: sampleRootPage1, nextCursor: null };
          }
          return deferredRootReturn.promise;
        }
        if (input.parentId === "dir-a") {
          return deferredDirA.promise;
        }
        return { items: [], nextCursor: null };
      },
    };

    render(
      <FilesPage
        sessionId="sess-same-tick"
        drivePort={drivePort}
        rootResetSignal={0}
        onSessionChanged={vi.fn()}
      />,
    );

    expect(await screen.findByRole("option", { name: /目录A/ })).toBeInTheDocument();

    // Open 目录A (P1 hangs), immediately return to root 全部文件 via breadcrumb (P2 hangs)
    await user.dblClick(screen.getByRole("option", { name: /目录A/ }));
    expect(screen.getByText("正在读取目录")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "全部文件" }));
    expect(screen.getByText("正在读取目录")).toBeInTheDocument();

    // Resolve newer root return P2 first, then stale dir-a P1 inside the same act tick before React flushes
    await act(async () => {
      deferredRootReturn.resolve({ items: sampleRootPage1, nextCursor: null });
      deferredDirA.resolve({
        items: [
          {
            id: "late-dir-a-item",
            name: "迟到目录A样本.mp4",
            kind: "file",
            category: "video",
            sizeBytes: 2048,
            modifiedAt: null,
          },
        ],
        nextCursor: null,
      });
    });

    expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: /目录A/ })).toBeInTheDocument();
    expect(screen.queryByText("迟到目录A样本.mp4")).not.toBeInTheDocument();
  });
});
