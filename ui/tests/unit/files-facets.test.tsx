import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import {
  FilesPage,
  createInitialFilesState,
  beginRetryInitial,
  type DriveEntry,
  type DrivePort,
} from "../../src/features/files";
import { App } from "../../src/app";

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

  it("opening a folder in a facet routes through the all-files directory view", async () => {
    const onOpenFolderOutsideFacet = vi.fn();
    const drivePort: DrivePort = {
      listDirectory: vi.fn(),
      listFacet: vi.fn(async () => ({ items: [folderEntry], nextCursor: null })),
    };
    render(
      <FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} facet="recent"
        onOpenFolderOutsideFacet={onOpenFolderOutsideFacet} onSessionChanged={vi.fn()} />,
    );
    const card = await screen.findByText("旅行照片");
    fireEvent.doubleClick(card);
    expect(onOpenFolderOutsideFacet).toHaveBeenCalledWith(expect.objectContaining({ id: "folder-a" }));
    expect(drivePort.listDirectory).not.toHaveBeenCalled();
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
    await screen.findByText("108 个项目");
    expect(screen.getByRole("listbox", { name: "文件与文件夹列表" })).toBeInTheDocument();
    expect(screen.getAllByRole("option").length).toBeGreaterThan(0);
    await waitFor(() => expect(listFacet).toHaveBeenCalledWith(
      expect.objectContaining({ facet: "starred", cursor: "session-live:0", expectedSessionId: "session-live" }),
    ));
  });
});

