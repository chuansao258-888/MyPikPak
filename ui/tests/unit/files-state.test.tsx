import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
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
  type DriveEntryDetail,
  type DriveListOutput,
  type DrivePort,
} from "../../src/features/files";
import { breadcrumbWidths } from "./breadcrumb-helpers";

function makeDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const sleep = (ms: number) => new Promise<void>((res) => { window.setTimeout(res, ms); });

const sampleRootPage1: DriveEntry[] = [
  {
    id: "dir-a",
    name: "目录A",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    starred: false, modifiedAt: "2026-11-22T10:00:00Z",
  },
  {
    id: "dir-b",
    name: "目录B",
    kind: "folder",
    category: "folder",
    sizeBytes: null,
    starred: false, modifiedAt: null,
  },
  {
    id: "file-null-meta",
    name: "未知属性.bin",
    kind: "file",
    category: "other",
    sizeBytes: null,
    starred: false, modifiedAt: null,
  },
];

describe("files state, pagination fence, and selection ownership (FE-AC-03 / FE-AC-09 / FE-01-PR-04)", () => {
  it("fb_1a_no_item_count_under_titles and clickable ancestors only inside directories", async () => {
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
    expect(screen.queryByText("云盘 / 根目录")).not.toBeInTheDocument();
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    expect(screen.queryByRole("navigation", { name: "目录路径" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "展开上级目录" })).not.toBeInTheDocument();

    await user.dblClick(await screen.findByRole("option", { name: /目录A/ }));
    await user.dblClick(await screen.findByRole("option", { name: /目录B/ }));
    const path = within(screen.getByRole("navigation", { name: "目录路径" }));
    expect(await screen.findByRole("heading", { name: "目录B" })).toBeInTheDocument();
    expect(path.getByRole("button", { name: "全部文件" })).toBeEnabled();
    expect(path.getByRole("button", { name: "目录A" })).toBeEnabled();
    expect(path.getByText("目录B")).toHaveAttribute("aria-current", "location");
    expect(path.queryByRole("button", { name: "目录B" })).not.toBeInTheDocument();
    expect(path.queryByText(/根目录|个项目/)).not.toBeInTheDocument();
    await user.click(path.getByRole("button", { name: "目录A" }));
    expect(await screen.findByRole("heading", { name: "目录A" })).toBeInTheDocument();
    await user.click(path.getByRole("button", { name: "全部文件" }));
    expect(await screen.findByRole("option", { name: /目录A/ })).toBeInTheDocument();
    expect(screen.queryByText("云盘 / 根目录")).not.toBeInTheDocument();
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
            starred: false, modifiedAt: "2026-11-22T12:00:00Z",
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
      data: { items: [sampleRootPage1[0]!, sampleRootPage1[1]!], nextCursor: "c1" },
    }).state;

    expect(s.paginationStatus).toBe("stopped_duplicate_cursor");
    expect(s.nextCursor).toBeNull();
    expect(s.items.map((i) => i.id)).toEqual(["dir-a", "dir-b"]);
    // Further beginLoadMore calls are no-ops
    expect(beginLoadMore(s)).toBe(s);
  });

  it("keeps loaded items and a retryable inline row when a continuation fails with drive_invalid_response or session_changed (R59-C)", () => {
    let s = createInitialFilesState("s1");
    s = settleFilesRequest(s, s.inFlight!, {
      ok: true,
      data: { items: sampleRootPage1, nextCursor: "page-2" },
    }).state;
    const more = beginLoadMore(s);
    expect(more.inFlight?.kind).toBe("append");

    const malformed = settleFilesRequest(more, more.inFlight!, {
      ok: true,
      data: { items: "not-an-array", nextCursor: null },
    });
    expect(malformed.notifySessionChanged).toBe(false);
    expect(malformed.state.items.map((i) => i.id)).toEqual(["dir-a", "dir-b", "file-null-meta"]);
    expect(malformed.state.paginationStatus).toBe("append_error");
    expect(malformed.state.error?.code).toBe("drive_invalid_response");
    expect(malformed.state.error?.retry).toBe("manual");
    expect(malformed.state.nextCursor).toBe("page-2");
    expect(beginLoadMore(malformed.state, true).inFlight?.cursor).toBe("page-2");

    const sessionGone = settleFilesRequest(more, more.inFlight!, {
      ok: false,
      error: { code: "session_changed", messageKey: "session.changed", retry: "none" },
    });
    expect(sessionGone.notifySessionChanged).toBe(false);
    expect(sessionGone.state.items.map((i) => i.id)).toEqual(["dir-a", "dir-b", "file-null-meta"]);
    expect(sessionGone.state.loadStatus).toBe("ready");
    expect(sessionGone.state.paginationStatus).toBe("append_error");
    expect(sessionGone.state.error?.retry).toBe("manual");
    expect(sessionGone.state.nextCursor).toBe("page-2");
    expect(beginLoadMore(sessionGone.state, true).inFlight?.cursor).toBe("page-2");
  });

  it("applies a local-first reconcile as an identity-preserving diff", () => {
    let state = createInitialFilesState("session");
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: { items: [sampleRootPage1[0]!, sampleRootPage1[1]!], nextCursor: "lr1:7" },
    }).state;
    const stable = state.items[0];
    state = selectFilesEntry(state, "dir-a", false);
    state = beginLoadMore(state);
    const inserted = { ...sampleRootPage1[2]!, id: "new-file", name: "新增文件.bin" };
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: { items: [sampleRootPage1[0]!, inserted], nextCursor: null },
    }).state;
    expect(state.items.map((item) => item.id)).toEqual(["dir-a", "new-file"]);
    expect(state.items[0]).toBe(stable);
    expect(state.selectedIds).toEqual(["dir-a"]);
  });

  it("BRW-B03: local-first reconcile patches changed/added/removed rows in place and keeps surviving selection", () => {
    let state = createInitialFilesState("session");
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: { items: [...sampleRootPage1], nextCursor: "lr1:9" },
    }).state;
    const stableDir = state.items[0];
    state = selectFilesEntry(state, "dir-a", false);
    state = selectFilesEntry(state, "file-null-meta", true);
    state = beginLoadMore(state);
    const updatedFile = { ...sampleRootPage1[2]!, name: "已改名文档.pdf", sizeBytes: 4096 };
    const addedFile = { ...sampleRootPage1[2]!, id: "file-new", name: "新增.txt" };
    // dir-a unchanged, dir-b removed, file-null-meta changed, file-new added
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: { items: [sampleRootPage1[0]!, updatedFile, addedFile], nextCursor: null },
    }).state;
    expect(state.items.map((item) => item.id)).toEqual(["dir-a", "file-null-meta", "file-new"]);
    expect(state.items[0]).toBe(stableDir);
    expect(state.items[1]).toMatchObject({ id: "file-null-meta", name: "已改名文档.pdf", sizeBytes: 4096 });
    expect(state.selectedIds).toEqual(["dir-a", "file-null-meta"]);
  });

  it("merges uncovered continuation pages in sort order", () => {
    let state = createInitialFilesState("session");
    state = { ...state, query: { ...state.query, sortField: "name", sortDirection: "asc", foldersFirst: true } };
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: {
        items: [
          { ...sampleRootPage1[2]!, id: "file-z", name: "file10.txt" },
          { ...sampleRootPage1[1]!, id: "dir-b", name: "Zoo" },
        ],
        nextCursor: "p2",
      },
    }).state;
    state = beginLoadMore(state);
    state = settleFilesRequest(state, state.inFlight!, {
      ok: true,
      data: {
        items: [
          { ...sampleRootPage1[0]!, id: "dir-a", name: "alpha" },
          { ...sampleRootPage1[2]!, id: "file-2", name: "file2.txt" },
        ],
        nextCursor: null,
      },
    }).state;
    expect(state.items.map((item) => item.id)).toEqual(["dir-a", "dir-b", "file-2", "file-z"]);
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

    const listSpy = vi.fn(async (input: { parentId: string | null; cursor?: string | null }) => {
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
              starred: false, modifiedAt: "2026-11-22T09:00:00Z",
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
    expect(screen.getByText(/未知\s*·\s*—/)).toBeInTheDocument();

    // Append fails -> keeps existing rows -> retry succeeds -> exhausted
    act(() => screen.getByRole("option", { name: /未知属性.bin/ }).focus());
    expect(await screen.findByText(/加载下一页失败/)).toBeInTheDocument();
    expect(screen.getByText("未知属性.bin")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "重试下一页" }));
    expect(await screen.findByText("第二页视频.mp4")).toBeInTheDocument();
    expect(screen.getByText("已加载 4 项")).toHaveAttribute("aria-live", "polite");
    expect(screen.queryByText("已显示全部条目")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "加载更多" })).not.toBeInTheDocument();

    // Switch to list mode retaining selection
    await user.click(screen.getByRole("option", { name: /第二页视频.mp4/ }));
    await user.click(screen.getByRole("button", { name: "列表视图" }));
    const row = screen.getByRole("option", { name: /第二页视频.mp4/ });
    expect(row).toHaveAttribute("aria-selected", "true");
    expect(within(row).getByText("1.0 MB")).toBeInTheDocument();

    // Rapid switch: open dir-a (hangs), immediately open dir-b via breadcrumb/entry, then resolve dir-a late
    await user.dblClick(screen.getByRole("option", { name: /目录A/ }));
    // R59-F C6: the placeholder only mounts after 200 ms without data.
    expect(screen.queryByRole("status", { name: "正在加载…" })).not.toBeInTheDocument();
    await sleep(260);
    expect(screen.getByRole("status", { name: "正在加载…" })).toBeInTheDocument();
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
    const widths = breadcrumbWidths({ row: 300, path: 400 });
    onTestFinished(widths.restore);
    const user = userEvent.setup();
    const drivePort: DrivePort = {
      async listDirectory(input) {
        const map: Record<string, DriveEntry[]> = {
          __root__: [{ id: "d1", name: "L1", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: null }],
          d1: [{ id: "d2", name: "L2", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: null }],
          d2: [{ id: "d3", name: "L3", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: null }],
          d3: [{ id: "d4", name: "L4", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: null }],
          d4: [{ id: "leaf", name: "深层文件.txt", kind: "file", category: "doc", sizeBytes: 120, starred: false, modifiedAt: null }],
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
    await sleep(260); // R59-F C6: placeholder mounts only after the 200 ms gate
    expect(screen.getByRole("status", { name: "正在加载…" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "全部文件" }));
    expect(screen.getByRole("status", { name: "正在加载…" })).toBeInTheDocument();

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
            starred: false, modifiedAt: null,
          },
        ],
        nextCursor: null,
      });
    });

    expect(screen.queryByRole("status", { name: "正在加载…" })).not.toBeInTheDocument();
    expect(screen.getByRole("option", { name: /目录A/ })).toBeInTheDocument();
    expect(screen.queryByText("迟到目录A样本.mp4")).not.toBeInTheDocument();
  });

  it("R59-F C6: a fast initial page paints without the loading placeholder and without arrival fades", async () => {
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async ({ parentId }) => ({
        items: parentId ? [] : sampleRootPage1,
        nextCursor: null,
      })),
    };
    // jsdom has no Element.animate; define it so the fade-skip is observable.
    const animateSpy = vi.fn(function (this: Element) {});
    (Element.prototype as unknown as { animate: unknown }).animate = animateSpy;
    onTestFinished(() => { delete (Element.prototype as unknown as { animate?: unknown }).animate; });

    render(<FilesPage sessionId="sess-c6-fast" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
    const options = await screen.findAllByRole("option", { name: /目录A/ });
    expect(options.length).toBeGreaterThan(0);
    // Same act tick as the first paint: within the 200 ms gate, so the notice never mounts...
    expect(screen.queryByRole("status", { name: "正在加载…" })).not.toBeInTheDocument();
    await sleep(260);
    // ...and it stays away; nothing inside the content container faded in either.
    expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
    expect(animateSpy.mock.instances.filter((el) => el.closest(".mp-file-content-motion") !== null)).toHaveLength(0);
  });

  it("R59-F C6: a slow initial page shows the placeholder only after 200 ms without data", async () => {
    const pending = makeDeferred<DriveListOutput>();
    const drivePort: DrivePort = { listDirectory: vi.fn(() => pending.promise) };

    render(<FilesPage sessionId="sess-c6-slow" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
    expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
    await sleep(260);
    expect(await screen.findByRole("status", { name: "正在加载…" })).toBeInTheDocument();

    await act(async () => { pending.resolve({ items: sampleRootPage1, nextCursor: null }); });
    expect(await screen.findByRole("option", { name: /目录A/ })).toBeInTheDocument();
    expect(screen.queryByRole("status", { name: "正在加载…" })).not.toBeInTheDocument();
  });

  it("rejects malformed or unsafe responses and keeps empty nonterminal pages pageable", () => {
    const s = createInitialFilesState("s");
    for (const data of [{ items: [] }, { items: [{ ...sampleRootPage1[0], sizeBytes: Number.MAX_SAFE_INTEGER + 1 }], nextCursor: null }]) {
      const result = settleFilesRequest(s, s.inFlight!, { ok: true, data }).state;
      expect(result.loadStatus).toBe("error");
      expect(result.error?.code).toBe("drive_invalid_response");
    }
    const first = settleFilesRequest(s, s.inFlight!, { ok: true, data: { items: [], nextCursor: "k" } }).state;
    expect(first.loadStatus).toBe("ready");
    const more = beginLoadMore(first);
    const result = settleFilesRequest(more, more.inFlight!, { ok: true, data: { items: [], nextCursor: null } }).state;
    expect(result.loadStatus).toBe("empty");
    expect(result.paginationStatus).toBe("exhausted");
  });

  it("coordinates same-tick focus and End and reloads the current first page after eviction", async () => {
    const user = userEvent.setup();
    const pending = makeDeferred<DriveListOutput>();
    const entries = sampleRootPage1;
    const listDirectory = vi.fn<DrivePort["listDirectory"]>()
      .mockResolvedValueOnce({ items: entries, nextCursor: "old" })
      .mockReturnValueOnce(pending.promise)
      .mockResolvedValueOnce({ items: [entries[1]!], nextCursor: null });
    render(<FilesPage sessionId="session" drivePort={{ listDirectory }} rootResetSignal={0} onSessionChanged={vi.fn()} />);
    const opts = await screen.findAllByRole("option");
    act(() => {
      opts[0]!.focus();
      fireEvent.keyDown(opts[0]!, { key: "End" });
      fireEvent.keyDown(opts[0]!, { key: "End" });
    });
    expect(listDirectory).toHaveBeenCalledTimes(2);
    expect(opts.at(-1)).toHaveFocus();
    await act(async () => pending.reject({ code: "invalid_input", messageKey: "ipc.invalid_input", retry: "none" }));
    expect(screen.getAllByRole("option")).toHaveLength(3);
    expect(opts.at(-1)).toHaveFocus();
    expect(screen.queryByRole("button", { name: "重试下一页" })).not.toBeInTheDocument();
    await user.keyboard("{End}");
    expect(listDirectory).toHaveBeenCalledTimes(2);
    await user.click(screen.getByRole("button", { name: "重新载入首屏" }));
    expect(await screen.findByText("已加载 1 项")).toBeInTheDocument();
    expect(listDirectory.mock.calls[2]?.[0]).toMatchObject({
      parentId: null, cursor: undefined, filterCategory: "all", sortField: "modifiedAt", expectedSessionId: "session",
    });
  });

  it("snapshots query changes, preserves sort on navigation, and ignores the old query response", async () => {
    const user = userEvent.setup();
    const old = makeDeferred<DriveListOutput>();
    const listDirectory = vi.fn<DrivePort["listDirectory"]>()
      .mockResolvedValueOnce({ items: sampleRootPage1, nextCursor: null })
      .mockReturnValueOnce(old.promise)
      .mockResolvedValueOnce({ items: [sampleRootPage1[0]!], nextCursor: null })
      .mockResolvedValueOnce({ items: [sampleRootPage1[0]!], nextCursor: null })
      .mockResolvedValueOnce({ items: [], nextCursor: null });
    render(<FilesPage sessionId="session" drivePort={{ listDirectory }} rootResetSignal={0} onSessionChanged={vi.fn()} />);
    await user.click(await screen.findByRole("option", { name: /目录A/ }));
    await user.click(screen.getByRole("button", { name: "文件夹" }));
    expect(screen.queryByLabelText("已选 1 项")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "排序" }));
    await user.click(screen.getByRole("menuitemradio", { name: "名称（升序）" }));
    await act(async () => old.resolve({ items: [sampleRootPage1[2]!], nextCursor: null }));
    expect(screen.queryByText("未知属性.bin")).not.toBeInTheDocument();
    expect(listDirectory.mock.calls[2]?.[0]).toMatchObject({ filterCategory: "folder", sortField: "name", sortDirection: "asc", localOnly: true });
    await waitFor(() => expect(listDirectory.mock.calls[3]?.[0]).toMatchObject({ filterCategory: "folder", sortField: "name", sortDirection: "asc", localOnly: false }));
    await user.dblClick(screen.getByRole("option", { name: /目录A/ }));
    await waitFor(() => expect(listDirectory.mock.calls[4]?.[0]).toMatchObject({ parentId: "dir-a", filterCategory: "all", sortField: "name" }));
    const count = listDirectory.mock.calls.length;
    await user.click(screen.getByRole("button", { name: /^全部$/ }));
    expect(listDirectory).toHaveBeenCalledTimes(count);
  });

  it("restores focus after closing details and fences the pending reply", async () => {
    const user = userEvent.setup();
    const detail = makeDeferred<DriveEntryDetail>();
    const onSessionChanged = vi.fn();
    const getEntry = vi.fn<NonNullable<DrivePort["getEntry"]>>().mockReturnValueOnce(detail.promise);
    render(<FilesPage sessionId="session" rootResetSignal={0} onSessionChanged={onSessionChanged} drivePort={{
      getEntry, listDirectory: async () => ({ items: sampleRootPage1, nextCursor: null }),
    }} />);
    const option = await screen.findByRole("option", { name: /未知属性.bin/ });
    option.focus();
    await user.keyboard("{Shift>}{F10}{/Shift}");
    await user.click(screen.getByRole("menuitem", { name: "详细信息" }));
    expect(getEntry).toHaveBeenCalledExactlyOnceWith({ entryId: "file-null-meta", expectedSessionId: "session" });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(option).toHaveFocus();
    await act(async () => detail.reject({ code: "session_changed", messageKey: "session.changed", retry: "none" }));
    expect(onSessionChanged).not.toHaveBeenCalled();
  });
});
