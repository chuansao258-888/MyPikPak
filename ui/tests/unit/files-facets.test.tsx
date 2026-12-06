import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  FilesPage,
  createInitialFilesState,
  beginRetryInitial,
  type DriveEntry,
  type DrivePort,
} from "../../src/features/files";
import { App } from "../../src/app";
import { clearFacetSnapshots, peekFacetSnapshot } from "../../src/features/files/state/facetSnapshots";

const recentEntry = (id: string, name: string, starred = false, modifiedAt = "2026-11-22T10:00:00Z"): DriveEntry => ({
  id, name, kind: "file", category: "video", sizeBytes: 1024, modifiedAt, starred,
});

const folderEntry: DriveEntry = {
  id: "folder-a", name: "旅行照片", kind: "folder", category: "folder",
  sizeBytes: null, modifiedAt: "2026-11-21T09:00:00Z", starred: false,
};

const sessionPort = {
  async getSession() { return null; },
  async startLogin() { return { attemptId: "a1" }; },
  async submitLoginCode() {},
  async cancelLogin() {},
  async logout() {},
};

describe("files facets (M7-D02, M7-AC-06)", () => {
  it("facet state binds the request scope and the facet title breadcrumb", () => {
    const state = createInitialFilesState("s1", "recent");
    expect(state.facet).toBe("recent");
    expect(state.breadcrumbs).toEqual([{ id: null, name: "最近添加" }]);
    expect(state.inFlight?.facet).toBe("recent");
    const next = beginRetryInitial(state);
    expect(next.inFlight?.facet).toBe("recent");
    expect(createInitialFilesState("s1").facet).toBeNull();
  });

  it("loads recent through listFacet instead of listDirectory", async () => {
    const listFacet = vi.fn(async () => ({
      items: [recentEntry("v1", "海边日记.mp4", true), folderEntry],
      nextCursor: null,
    }));
    const listDirectory = vi.fn();
    const drivePort: DrivePort = { listDirectory, listFacet };
    render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet="recent"
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("海边日记.mp4");
    expect(listFacet).toHaveBeenCalledWith(expect.objectContaining({ facet: "recent", expectedSessionId: "s1" }));
    // drive_list_facet denies unknown fields: foldersFirst must never be sent.
    expect(listFacet.mock.calls.every((call) => !("foldersFirst" in ((call as unknown[])[0] as object)))).toBe(true);
    expect(listDirectory).not.toHaveBeenCalled();
    expect(screen.getByRole("heading", { name: "最近添加" })).toBeInTheDocument();
  });

  it("un-starring inside the starred facet removes the row at once and keeps it in recent", async () => {
    const starred: DriveEntry = { ...recentEntry("s1-a", "拍摄清单.pdf", true), category: "doc" };
    const listFacet = vi.fn(async () => ({ items: [starred], nextCursor: null }));
    const setStarred = vi.fn(async () => [{
      entryId: "s1-a", name: starred.name, outcome: "succeeded" as const,
    }]);
    const drivePort: DrivePort = { listDirectory: vi.fn(), listFacet, setStarred, getEntry: vi.fn() };
    const { rerender } = render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet="starred"
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("拍摄清单.pdf");
    fireEvent.click(screen.getByText("拍摄清单.pdf"));
    fireEvent.click(screen.getByRole("button", { name: "取消星标" }));
    await waitFor(() => expect(setStarred).toHaveBeenCalledWith(expect.objectContaining({ starred: false })));
    await waitFor(() => expect(screen.queryByText("拍摄清单.pdf")).not.toBeInTheDocument());

    // The same mutation in the recent facet patches in place (star off, row stays).
    const listDirectory = vi.fn(async () => ({ items: [starred], nextCursor: null }));
    rerender(
      <FilesPage key="recent" sessionId="s1"
        drivePort={{ listDirectory, setStarred, getEntry: vi.fn(), listFacet: vi.fn() }}
        rootResetSignal={0} facet={null} onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("拍摄清单.pdf");
    fireEvent.click(screen.getByText("拍摄清单.pdf"));
    fireEvent.click(screen.getByRole("button", { name: "取消星标" }));
    await waitFor(() => expect(screen.getByText("拍摄清单.pdf")).toBeInTheDocument());
    expect(document.querySelectorAll(".mp-star-mark")).toHaveLength(0);
  });

  it("switching facets reloads the first page and clears selection (sidebar drives the switch)", async () => {
    const entries = [recentEntry("v1", "海边日记.mp4"), recentEntry("v2", "海浪环境声.mp3")];
    const listFacet = vi.fn(async ({ facet }: { facet: string }) => ({
      items: entries.map((entry) => ({ ...entry, name: `${facet}-${entry.name}` })),
      nextCursor: null,
    }));
    const drivePort: DrivePort = { listDirectory: vi.fn(), listFacet };
    const { rerender } = render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet="recent"
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("recent-海边日记.mp4");
    fireEvent.click(screen.getByText("recent-海边日记.mp4"));
    rerender(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet="starred"
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByText("starred-海边日记.mp4");
    expect(listFacet).toHaveBeenCalledTimes(2);
    expect(listFacet.mock.calls[1]?.[0]).toMatchObject({ facet: "starred", cursor: undefined });
  });

  it("a starred continuation failure keeps loaded rows, retries via 重试下一页, and never notifies the session channel (R59-C)", async () => {
    const listFacet = vi.fn<NonNullable<DrivePort["listFacet"]>>()
      .mockResolvedValueOnce({ items: [recentEntry("v1", "海边日记.mp4")], nextCursor: "p2" })
      .mockRejectedValueOnce({ code: "session_changed", messageKey: "session.changed", retry: "none" })
      .mockResolvedValue({ items: [recentEntry("v1", "海边日记.mp4")], nextCursor: null });
    const onSessionChanged = vi.fn();
    render(
      <FilesPage sessionId="s1" drivePort={{ listDirectory: vi.fn(), listFacet }} rootResetSignal={0}
        facet="starred" onSessionChanged={onSessionChanged} />,
    );
    await screen.findByText("海边日记.mp4");
    const retry = await screen.findByRole("button", { name: "重试下一页" });
    expect(screen.getByText("海边日记.mp4")).toBeInTheDocument();
    expect(onSessionChanged).not.toHaveBeenCalled();

    fireEvent.click(retry);
    await waitFor(() => expect(listFacet).toHaveBeenCalledWith(
      expect.objectContaining({ facet: "starred", cursor: "p2" }),
    ));
    expect(screen.getByText("海边日记.mp4")).toBeInTheDocument();
  });

  it("sidebar exposes 最近添加/已加星标 through the shared indicator and routes facets", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    const entries = [recentEntry("v1", "海边日记.mp4")];
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: entries, nextCursor: null })),
      listFacet: vi.fn(async ({ facet }) => ({
        items: facet === "starred" ? [] : entries, nextCursor: null,
      })),
    };
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={drivePort} windowLabel="workspace"
        sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-facet", accountLabel: "演示账号" } }));
    const nav = await screen.findByRole("navigation", { name: "主导航" });
    expect(within(nav).getByRole("button", { name: /最近添加/ })).toBeInTheDocument();
    expect(within(nav).getByRole("button", { name: /已加星标/ })).toBeInTheDocument();
    const indicator = nav.querySelector(".mp-nav-indicator");
    expect(indicator).not.toBeNull();
    fireEvent.click(within(nav).getByRole("button", { name: /已加星标/ }));
    await screen.findByRole("heading", { name: "已加星标" });
    // The same shared M-04 plate serves the facet pages (never re-implemented).
    expect(nav.querySelector(".mp-nav-indicator")).toBe(indicator);
  });

  it("re-clicking the active facet in the sidebar re-issues its first request (R59-C)", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    const entries = [recentEntry("v1", "海边日记.mp4")];
    const listFacet = vi.fn(async ({ facet }: { facet: string }) => ({
      items: entries.map((entry) => ({ ...entry, name: `${facet}-${entry.name}` })),
      nextCursor: null,
    }));
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
      listFacet: listFacet as never,
    };
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={drivePort} windowLabel="workspace"
        sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-facet", accountLabel: "演示账号" } }));
    const nav = await screen.findByRole("navigation", { name: "主导航" });
    const starred = within(nav).getByRole("button", { name: /已加星标/ });
    fireEvent.click(starred);
    await screen.findByText("starred-海边日记.mp4");
    expect(listFacet).toHaveBeenCalledTimes(1);

    // Same-page re-click must not stay on the stale view (live: 已加星标 sent no request).
    fireEvent.click(starred);
    await waitFor(() => expect(listFacet).toHaveBeenCalledTimes(2));
    expect(listFacet.mock.calls[1]?.[0]).toMatchObject({ facet: "starred", cursor: undefined });
  });

  it("BRW-B10: re-clicking 全部文件, 最近添加, or 已加星标 re-requests page 1, including after a page-1 error", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    const entries = [recentEntry("v1", "海边日记.mp4")];
    let dirCalls = 0;
    const listDirectory = vi.fn(async () => {
      dirCalls += 1;
      if (dirCalls === 1) {
        throw { code: "network_failed", messageKey: "drive.network_failed", retry: "manual" };
      }
      return { items: entries, nextCursor: null };
    });
    const facetAttempt = new Map<string, number>();
    const listFacet = vi.fn(async ({ facet }: { facet: string }) => {
      const next = (facetAttempt.get(facet) ?? 0) + 1;
      facetAttempt.set(facet, next);
      if (next === 1) {
        throw { code: "network_failed", messageKey: "drive.network_failed", retry: "manual" };
      }
      return {
        items: entries.map((entry) => ({ ...entry, name: `${facet}-${entry.name}` })),
        nextCursor: null,
      };
    });
    const drivePort: DrivePort = {
      listDirectory: listDirectory as never,
      listFacet: listFacet as never,
    };
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={drivePort} windowLabel="workspace"
        sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-reclick", accountLabel: "演示账号" } }));

    const nav = await screen.findByRole("navigation", { name: "主导航" });
    const allFilesBtn = within(nav).getByRole("button", { name: /全部文件/ });
    const recentBtn = within(nav).getByRole("button", { name: /最近添加/ });
    const starredBtn = within(nav).getByRole("button", { name: /已加星标/ });

    // 1. 全部文件: page-1 error -> re-click 全部文件 -> re-requests page 1 and succeeds; re-click again -> re-requests.
    await screen.findByRole("button", { name: "重试加载" });
    expect(listDirectory).toHaveBeenCalledTimes(1);
    fireEvent.click(allFilesBtn);
    await screen.findByText("海边日记.mp4");
    expect(listDirectory).toHaveBeenCalledTimes(2);
    fireEvent.click(allFilesBtn);
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(3));

    // 2. 最近添加: page-1 error -> re-click 最近添加 -> re-requests page 1 and succeeds; re-click again -> re-requests.
    fireEvent.click(recentBtn);
    await screen.findByRole("button", { name: "重试加载" });
    fireEvent.click(recentBtn);
    await screen.findByText("recent-海边日记.mp4");
    fireEvent.click(recentBtn);
    await waitFor(() => {
      const recentCalls = listFacet.mock.calls.filter((c) => c[0].facet === "recent");
      expect(recentCalls).toHaveLength(3);
      expect(recentCalls[1]?.[0]).toMatchObject({ facet: "recent", cursor: undefined });
    });

    // 3. 已加星标: page-1 error -> re-click 已加星标 -> re-requests page 1 and succeeds.
    fireEvent.click(starredBtn);
    await screen.findByRole("button", { name: "重试加载" });
    fireEvent.click(starredBtn);
    await screen.findByText("starred-海边日记.mp4");
    const starredCalls = listFacet.mock.calls.filter((c) => c[0].facet === "starred");
    expect(starredCalls).toHaveLength(2);
    expect(starredCalls[1]?.[0]).toMatchObject({ facet: "starred", cursor: undefined });
  });

  it("BRW-B11: breadcrumb is built from local ancestors without awaiting delayed DRV-04 getEntry", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    let resolveDelayedDrv04!: (value: unknown) => void;
    const delayedDrv04 = new Promise((resolve) => { resolveDelayedDrv04 = resolve; });
    const rootFolder: DriveEntry = {
      id: "sub-local-1",
      name: "本地子目录",
      kind: "folder",
      category: "folder",
      sizeBytes: null,
      modifiedAt: "2026-11-28T00:00:00Z",
      starred: false,
    };
    const childFile = recentEntry("child-1", "子目录文件.mp4");
    const getEntry = vi.fn(async (input: { entryId: string; localOnly?: boolean }) => {
      if (input.localOnly) {
        throw { code: "not_found", messageKey: "drive.not_found", retry: "none" };
      }
      return delayedDrv04;
    });
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async ({ parentId }) => ({
        items: parentId === "sub-local-1" ? [childFile] : [rootFolder],
        nextCursor: null,
      })),
      getEntry: getEntry as never,
    };
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={drivePort} windowLabel="workspace"
        sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-b11", accountLabel: "演示账号" } }));

    const folderOption = await screen.findByRole("option", { name: /本地子目录/ });
    fireEvent.dblClick(folderOption);

    // Subfolder heading and local-ancestor breadcrumb appear BEFORE the delayed DRV-04 resolves.
    await screen.findByRole("heading", { name: "本地子目录" });
    const breadcrumbNav = screen.getByRole("navigation", { name: "目录路径" });
    expect(within(breadcrumbNav).getByRole("button", { name: "全部文件" })).toBeInTheDocument();
    expect(within(breadcrumbNav).getByText("本地子目录")).toBeInTheDocument();
    await screen.findByText("子目录文件.mp4");

    // Clean up pending promise.
    resolveDelayedDrv04({ ...rootFolder, locationPath: [{ id: null, name: "全部文件" }] });
  });

  it("BRW-B03: local-first reconcile patches changed/added/removed rows in place while preserving scroll position and surviving selection", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    const initialItems: DriveEntry[] = Array.from({ length: 12 }, (_, idx) => ({
      id: `item-${idx}`,
      name: `文件-${idx}.mp4`,
      kind: "file",
      category: "video",
      sizeBytes: 1024 + idx,
      modifiedAt: "2026-11-28T00:00:00Z",
      starred: false,
    }));
    let releaseReconcile!: () => void;
    const reconcileGate = new Promise<void>((resolve) => { releaseReconcile = resolve; });
    const listDirectory = vi.fn(async ({ cursor }: { cursor?: string }) => {
      if (!cursor) {
        return { items: initialItems, nextCursor: "lr1:1" };
      }
      await reconcileGate;
      const changed = { ...initialItems[1]!, name: "文件-1-已改名.mp4", sizeBytes: 4096 };
      const added: DriveEntry = {
        id: "item-new",
        name: "新增文件.mp4",
        kind: "file",
        category: "video",
        sizeBytes: 2048,
        modifiedAt: "2026-11-28T01:00:00Z",
        starred: false,
      };
      // item-0 kept, item-1 changed, item-2..10 kept, item-11 removed, item-new added.
      return {
        items: [initialItems[0]!, changed, ...initialItems.slice(2, 11), added],
        nextCursor: null,
      };
    });
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    const { container } = render(
      <App sessionPort={sessionPort as never} drivePort={{ listDirectory: listDirectory as never }}
        windowLabel="workspace" sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-reconcile", accountLabel: "演示账号" } }));

    await screen.findByText("文件-0.mp4");
    await new Promise((r) => setTimeout(r, 30));
    const scrollEl = container.querySelector(".mp-content-scroll") as HTMLElement;
    expect(scrollEl).toBeTruthy();
    scrollEl.scrollTop = 240;

    // Select surviving item-0 and item-1 before reconcile settles.
    fireEvent.click(screen.getByRole("option", { name: /文件-0\.mp4/ }));
    fireEvent.click(screen.getByRole("option", { name: /文件-1\.mp4/ }), { ctrlKey: true });
    expect(screen.getByRole("option", { name: /文件-0\.mp4/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("option", { name: /文件-1\.mp4/ })).toHaveAttribute("aria-selected", "true");

    await act(async () => {
      releaseReconcile();
    });

    await screen.findByText("文件-1-已改名.mp4");
    expect(screen.getByText("新增文件.mp4")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText("文件-11.mp4")).not.toBeInTheDocument());
    expect(scrollEl.scrollTop).toBe(240);
    expect(screen.getByRole("option", { name: /文件-0\.mp4/ })).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("option", { name: /文件-1-已改名\.mp4/ })).toHaveAttribute("aria-selected", "true");
  });

  it("hides facet navigation when the drive port has no listFacet", async () => {
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={{ listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })) }}
        windowLabel="workspace" sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-facet", accountLabel: "演示账号" } }));
    const nav = await screen.findByRole("navigation", { name: "主导航" });
    expect(within(nav).queryByRole("button", { name: /最近添加/ })).not.toBeInTheDocument();
    expect(within(nav).queryByRole("button", { name: /已加星标/ })).not.toBeInTheDocument();
  });

  it("renders 108 starred items when drive_list_facet returns nextCursor '<sessionId>:0' (U2)", async () => {
    const page1Items: DriveEntry[] = Array.from({ length: 108 }, (_, idx) => ({
      id: `star-${idx}`,
      name: `星标文件-${idx}.jpg`,
      kind: "file",
      category: "image",
      sizeBytes: 2048 + idx,
      modifiedAt: "2026-11-28T00:00:00Z",
      starred: true,
    }));
    const listFacet = vi.fn(async ({ cursor }: { cursor?: string | null }) =>
      cursor
        ? { items: [], nextCursor: null }
        : { items: page1Items, nextCursor: "session-live:0" },
    );
    const drivePort: DrivePort = { listDirectory: vi.fn(), listFacet };
    render(
      <FilesPage sessionId="session-live" drivePort={drivePort} rootResetSignal={0} facet="starred"
        onSessionChanged={vi.fn()} />,
    );
    await screen.findByRole("listbox", { name: "文件与文件夹列表" });
    expect(document.querySelector(".mp-page-meta")).toBeNull();
    expect(screen.getByRole("listbox", { name: "文件与文件夹列表" })).toBeInTheDocument();
    expect(screen.getAllByRole("option").length).toBeGreaterThan(0);
    await waitFor(() => expect(listFacet).toHaveBeenCalledWith(
      expect.objectContaining({ facet: "starred", cursor: "session-live:0", expectedSessionId: "session-live" }),
    ));
  });
});

describe("BRW-B16 folder drill-down inside Recent / Starred", () => {
  beforeEach(() => {
    // Reduced motion: no FileList exit ghosts (aria-hidden body clones) over the live rows; wide viewport: no crumb collapse.
    document.documentElement.dataset.reducedMotion = "true";
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 1440 });
  });
  afterEach(() => {
    delete document.documentElement.dataset.reducedMotion;
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 1024 });
  });

  const imageEntry = (id: string, name: string): DriveEntry => ({ id, name, kind: "file", category: "image", sizeBytes: 1, modifiedAt: "2026-11-21T06:20:00Z", starred: false });

  const drillPort = (children: Record<string, DriveEntry[]>) => {
    const listFacet = vi.fn(async (_input: { facet: string }) => ({ items: [folderEntry], nextCursor: null }));
    const listDirectory = vi.fn(async ({ parentId }: { parentId: string | null }) => ({ items: (parentId ? children[parentId] : undefined) ?? [], nextCursor: null }));
    return { listFacet, listDirectory };
  };

  const list = async () => within(await screen.findByRole("listbox", { name: "文件与文件夹列表" }));
  const open = async (name: RegExp) => (await list()).findByRole("option", { name });
  const shown = async (name: RegExp) => (await list()).getByRole("option", { name });
  const hidden = async (name: RegExp) => expect((await list()).queryByRole("option", { name })).not.toBeInTheDocument();
  const crumbs = () => screen.getByRole("navigation", { name: "目录路径" });
  const facetCalls = (lf: { mock: { calls: { facet: string }[][] } }, f: string) => lf.mock.calls.filter((c) => c[0]?.facet === f);

  it("BRW-B16 opening a folder in Recent keeps the facet and builds facet crumbs", async () => {
    clearFacetSnapshots();
    const { listFacet, listDirectory } = drillPort({ "folder-a": [imageEntry("child-a", "海湾清晨.jpg")] });
    const resolve = vi.fn(() => ({
      sortField: "modifiedAt" as const, sortDirection: "desc" as const, foldersFirst: true,
      viewMode: "grid" as const, orderSettingGlobal: false, viewSettingGlobal: true,
    }));
    render(
      <FilesPage sessionId="s1" drivePort={{ listDirectory, listFacet }} rootResetSignal={0} facet="recent"
        displayModes={{ loaded: true, version: 0, resolve, saveSort: vi.fn(), saveView: vi.fn(),
          toggleOrderGlobal: vi.fn(), toggleViewGlobal: vi.fn() }}
        onSessionChanged={vi.fn()} />,
    );
    fireEvent.doubleClick(await open(/旅行照片/));
    // BRW-B16: the title shows the row's known name at once, with no network round (R59-E N1 in-page).
    expect(screen.getByRole("heading", { name: "旅行照片" })).toBeInTheDocument();
    await open(/海湾清晨/);
    // BRW-B16.1: children list through the normal folder path.
    expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ parentId: "folder-a", expectedSessionId: "s1" }));
    // BRW-B16.2: the crumb trail starts at the facet root, never 全部文件.
    expect(within(crumbs()).getByRole("button", { name: "最近添加" })).toBeInTheDocument();
    expect(within(crumbs()).queryByRole("button", { name: "全部文件" })).not.toBeInTheDocument();
    // BRW-B16.5: the display-mode key inside a facet folder is folder:<id>.
    expect(resolve).toHaveBeenCalledWith("folder:folder-a");
    // BRW-B16.1: the facet-list snapshot survives the folder listing.
    expect(peekFacetSnapshot("s1", "recent")?.state.items.map((item) => item.id)).toEqual(["folder-a"]);
  });

  it("BRW-B16 back from the first facet folder returns to the facet list", async () => {
    clearFacetSnapshots();
    const { listFacet, listDirectory } = drillPort({ "folder-a": [imageEntry("child-a", "子目录文件.jpg")] });
    const view = render(
      <div className="mp-content-scroll" data-testid="content-scroll">
        <FilesPage sessionId="s2" drivePort={{ listDirectory, listFacet }} rootResetSignal={0} facet="recent"
          onSessionChanged={vi.fn()} />
      </div>,
    );
    await open(/旅行照片/);
    const scroll = view.container.querySelector<HTMLElement>('[data-testid="content-scroll"]')!;
    const box = { value: 0 };
    Object.defineProperty(scroll, "scrollTop", { configurable: true, get: () => box.value, set: (next: number) => { box.value = next; } });
    act(() => { scroll.scrollTop = 160; scroll.dispatchEvent(new Event("scroll")); });

    fireEvent.doubleClick(await shown(/旅行照片/));
    await open(/子目录文件/);
    fireEvent.click(screen.getByRole("button", { name: "返回上一级" }));

    // BRW-B16.3: the B15 snapshot paints instantly — rows and scroll — then a silent revalidation runs.
    await shown(/旅行照片/);
    await hidden(/子目录文件/);
    expect(screen.getByRole("heading", { name: "最近添加" })).toBeInTheDocument();
    expect(scroll.scrollTop).toBe(160);
    await waitFor(() => expect(facetCalls(listFacet, "recent")).toHaveLength(2));
    expect(facetCalls(listFacet, "recent")[1]?.[0]).toMatchObject({ cursor: undefined });
  });

  it("BRW-B16 deeper folders and crumb-up stay inside the facet", async () => {
    clearFacetSnapshots();
    const subfolder: DriveEntry = { id: "folder-b", name: "海岸与灯塔", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: "2026-11-21T16:15:00Z", starred: false };
    const { listFacet, listDirectory } = drillPort({ "folder-a": [subfolder], "folder-b": [imageEntry("child-b", "灯塔晨光.jpg")] });
    render(
      <FilesPage sessionId="s3" drivePort={{ listDirectory, listFacet }} rootResetSignal={0} facet="recent"
        onSessionChanged={vi.fn()} />,
    );
    fireEvent.doubleClick(await open(/旅行照片/));
    fireEvent.doubleClick(await open(/海岸与灯塔/));
    await open(/灯塔晨光/);
    // BRW-B16.1: the subfolder goes deeper, still a directory listing inside the facet.
    expect(listDirectory).toHaveBeenCalledWith(expect.objectContaining({ parentId: "folder-b" }));
    expect(screen.getByRole("heading", { name: "海岸与灯塔" })).toBeInTheDocument();
    expect(within(crumbs()).getByRole("button", { name: "最近添加" })).toBeInTheDocument();
    expect(within(crumbs()).getByRole("button", { name: "旅行照片" })).toBeInTheDocument();
    expect(facetCalls(listFacet, "recent")).toHaveLength(1);

    // Crumb-up goes one level to the parent folder, still inside the facet.
    fireEvent.click(within(crumbs()).getByRole("button", { name: "旅行照片" }));
    await shown(/海岸与灯塔/);
    await hidden(/灯塔晨光/);
    expect(screen.getByRole("heading", { name: "旅行照片" })).toBeInTheDocument();
    expect(facetCalls(listFacet, "recent")).toHaveLength(1);

    // BRW-B16.2: the facet-root crumb returns to the facet list, never to 全部文件.
    fireEvent.click(within(crumbs()).getByRole("button", { name: "最近添加" }));
    await shown(/旅行照片/);
    expect(screen.getByRole("heading", { name: "最近添加" })).toBeInTheDocument();
    await waitFor(() => expect(facetCalls(listFacet, "recent")).toHaveLength(2));
  });

  it("BRW-B16 sidebar re-click inside a facet folder returns to the facet list", async () => {
    userEvent.setup({ pointerEventsCheck: 0 });
    clearFacetSnapshots();
    const { listFacet, listDirectory } = drillPort({ "folder-a": [imageEntry("child-d", "子目录文件.jpg")] });
    let projection!: (next: { phase?: string; session: unknown }) => void;
    const sessionControl = {
      attach: (receive: typeof projection) => { projection = receive; return () => {}; },
      retryLogout: vi.fn(),
    };
    render(
      <App sessionPort={sessionPort as never} drivePort={{ listDirectory, listFacet }} windowLabel="workspace"
        sessionControl={sessionControl as never} />,
    );
    act(() => projection({ session: { sessionId: "session-b16d", accountLabel: "演示账号" } }));
    const nav = await screen.findByRole("navigation", { name: "主导航" });
    const recentBtn = within(nav).getByRole("button", { name: /最近添加/ });
    fireEvent.click(recentBtn);
    fireEvent.dblClick(await open(/旅行照片/));
    await open(/子目录文件/);
    // BRW-B16.1: the drill-down never leaves the facet tab.
    expect(recentBtn).toHaveAttribute("aria-current", "page");

    // BRW-B16.4: re-clicking the active facet returns to the facet list and re-issues page 1.
    fireEvent.click(recentBtn);
    await shown(/旅行照片/);
    await hidden(/子目录文件/);
    expect(screen.getByRole("heading", { name: "最近添加" })).toBeInTheDocument();
    await waitFor(() => expect(facetCalls(listFacet, "recent")).toHaveLength(2));
    expect(facetCalls(listFacet, "recent")[1]?.[0]).toMatchObject({ cursor: undefined });
  });
});

