import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { SearchResultsPage, type SearchPort } from "../../src/features/search";
import { openDriveEntry, type OpenDriveEntryDeps } from "../../src/app/openDriveEntry";
import { hit, hitsPort, port, readyStatus } from "./search-helpers";

const richDrivePort = (getEntry = vi.fn(async (input: { entryId: string }) => ({
  id: input.entryId, name: "海边日记.mp4", kind: "file" as const, category: "video" as const,
  sizeBytes: 100, modifiedAt: "2026-11-22T10:00:00.000Z", createdAt: null, starred: false,
  locationPath: [{ id: null, name: "全部文件" }], folderStats: null,
}))) => ({
  listDirectory: vi.fn(), getEntry,
  setStarred: vi.fn(async () => []),
  renameEntry: vi.fn(), listFolders: vi.fn(async () => []),
  moveEntries: vi.fn(), copyEntries: vi.fn(),
});

function renderResults(searchPort: SearchPort, drivePort: unknown, props: Record<string, unknown> = {}) {
  return render(<div className="mp-shell">
    <SearchResultsPage sessionId="s1" active port={searchPort}
      drivePort={drivePort as never} query={{ keyword: "海", filter: null, token: 1 }}
      indexStatus={readyStatus()}
      onRebuild={vi.fn()} onCancelRebuild={vi.fn()} onFilterChange={vi.fn()} onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()} {...props} />
  </div>);
}

describe("search results selection bar (R59-E SRC-B03/B05)", () => {
  it("ux_04_selection_bar_keeps_icon_actions_and_header_summary_separate", async () => {
    const user = userEvent.setup();
    renderResults(hitsPort(), richDrivePort(), { onShare: vi.fn(), onDownload: vi.fn(), onAddToCollections: vi.fn() });
    await user.click(await screen.findByRole("option", { name: /海边日记\.mp4/ }));
    const bar = await waitFor(() => document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!);
    const summary = document.querySelector<HTMLElement>(".mp-selection-header")!;
    expect(within(summary).getByLabelText("已选 1 项")).toBeVisible();
    expect(within(summary).getByRole("button", { name: "取消选择" })).toHaveAttribute("title", "取消选择");
    expect(bar.querySelector("[aria-label^='已选']")).toBeNull();
    expect(within(bar).getByRole("button", { name: "加入片单" })).toBeVisible();
    expect(within(bar).getByRole("button", { name: "下载到 PC" })).toBeVisible();
    for (const button of bar.querySelectorAll<HTMLButtonElement>("button.mp-icon-button")) {
      expect(button.getAttribute("aria-label")).toBeTruthy();
      expect(button).not.toHaveAttribute("title");
    }
    expect(bar.querySelectorAll("button:not(.mp-icon-button)")).toHaveLength(0);
    await user.click(within(summary).getByRole("button", { name: "取消选择" }));
    expect(document.querySelector(".mp-selection-bar")?.getAttribute("data-open")).toBe("false");
  });

  it("one selected hit opens the shared capsule with the Files actions; two drop the single-only ones", async () => {
    const user = userEvent.setup();
    renderResults(hitsPort(), richDrivePort(), {
      onShare: vi.fn(), onDownload: vi.fn(), moveToTrash: vi.fn(async () => []),
    });
    // The ad-hoc toolbar is gone (SRC-B03).
    expect(document.querySelector(".mp-search-result-actions")).toBeNull();
    await user.click(await screen.findByRole("option", { name: /海边日记\.mp4/ }));
    const bar = await waitFor(() => document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!);
    for (const label of ["分享", "加星标", "详细信息", "下载到 PC", "移动到", "复制到", "重命名", "移到回收站"]) {
      expect(within(bar).queryByRole("button", { name: label })).not.toBeNull();
    }
    expect(document.querySelector(".mp-selection-header [aria-label=\"已选 1 项\"]")).not.toBeNull();
    fireEvent.click(screen.getByRole("option", { name: /海岸日出\.jpg/ }), { ctrlKey: true });
    expect(document.querySelector(".mp-selection-header [aria-label=\"已选 2 项\"]")).not.toBeNull();
    expect(within(bar).queryByRole("button", { name: "详细信息" })).toBeNull();
    expect(within(bar).queryByRole("button", { name: "重命名" })).toBeNull();
    expect(within(bar).getByRole("button", { name: "移到回收站" })).toBeInTheDocument();
  });

  it("详细信息 works for a folder hit", async () => {
    const user = userEvent.setup();
    const drivePort = richDrivePort();
    renderResults(hitsPort(), drivePort);
    await user.click(await screen.findByRole("option", { name: /相册文件夹/ }));
    const bar = await waitFor(() => document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!);
    await user.click(within(bar).getByRole("button", { name: "详细信息" }));
    await waitFor(() => expect(drivePort.getEntry).toHaveBeenCalledWith({ entryId: "f1", expectedSessionId: "s1" }));
    await screen.findByRole("dialog");
  });

  it("trashing a hit removes it from the results", async () => {
    const user = userEvent.setup();
    const drivePort = richDrivePort();
    const moveToTrash = vi.fn(async () => [
      { entryId: "v1", name: "海边日记.mp4", outcome: "succeeded" as const },
    ]);
    const onContentRevision = vi.fn();
    renderResults(hitsPort(), drivePort, { moveToTrash, onContentRevision });
    await user.click(await screen.findByRole("option", { name: /海边日记\.mp4/ }));
    const bar = document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!;
    await user.click(within(bar).getByRole("button", { name: "移到回收站" }));
    await waitFor(() => expect(moveToTrash).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByRole("option", { name: /海边日记\.mp4/ })).toBeNull());
    expect(screen.getByRole("option", { name: /海岸日出\.jpg/ })).toBeInTheDocument();
    await waitFor(() => expect(onContentRevision).toHaveBeenCalled());
  });

  it("LC-1: trashing the last hit shows the empty state before the backend answers, and a failure brings the hit back", async () => {
    const user = userEvent.setup();
    let reject!: (error: unknown) => void;
    const moveToTrash = vi.fn(() => new Promise<never>((_resolve, fail) => { reject = fail; }));
    renderResults(port({
      query: vi.fn(async () => ({
        items: [hit("v1", "海边日记.mp4")], nextCursor: null,
        coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
      })),
    }), richDrivePort(), { moveToTrash });
    await user.click(await screen.findByRole("option", { name: /海边日记\.mp4/ }));
    const bar = document.querySelector<HTMLElement>(".mp-selection-bar[data-open=\"true\"]")!;
    await user.click(within(bar).getByRole("button", { name: "移到回收站" }));
    expect(screen.queryByRole("option")).toBeNull();
    expect(screen.getByText("没有匹配结果")).toBeInTheDocument();

    await act(async () => { reject({ code: "network", messageKey: "drive.network_error", retry: "manual" }); });
    expect(screen.getByRole("option", { name: /海边日记\.mp4/ })).toBeInTheDocument();
    expect(screen.queryByText("没有匹配结果")).toBeNull();
  });

  it("N2 (SRC-B05): hiding the results page for a folder visit and coming back keeps results and scroll with zero re-queries", async () => {
    const searchPort = hitsPort();
    const pageProps = {
      sessionId: "s1", port: searchPort, drivePort: { listDirectory: vi.fn() },
      query: { keyword: "海", filter: null, token: 1 },
      indexStatus: readyStatus(),
      onRebuild: vi.fn(), onCancelRebuild: vi.fn(), onFilterChange: vi.fn(), onOpenFolder: vi.fn(),
      onSessionChanged: vi.fn(),
    };
    const Wrapper = ({ children }: { children: ReactNode }) => (
      <div className="mp-content-scroll">{children}</div>
    );
    const page = render(<SearchResultsPage {...pageProps} active />, { wrapper: Wrapper });
    await screen.findByRole("option", { name: /海边日记\.mp4/ });
    expect(searchPort.query).toHaveBeenCalledTimes(1);
    const scroll = page.container.querySelector<HTMLElement>(".mp-content-scroll")!;
    Object.defineProperty(scroll, "scrollTop", { value: 0, writable: true, configurable: true });
    scroll.scrollTop = 140;
    scroll.dispatchEvent(new Event("scroll"));
    page.rerender(<SearchResultsPage {...pageProps} active={false} />);
    scroll.scrollTop = 0; // the folder page scrolled the shared box
    page.rerender(<SearchResultsPage {...pageProps} active />);
    expect(screen.getAllByRole("option", { name: /海边日记\.mp4/ })[0]).toBeInTheDocument();
    expect(searchPort.query).toHaveBeenCalledTimes(1);
    expect(scroll.scrollTop).toBe(140);
  });

  it("N2 (SRC-B05): the kept page comes back selection-free", async () => {
    const user = userEvent.setup();
    const searchPort = hitsPort();
    const pageProps = {
      sessionId: "s1", port: searchPort, drivePort: { listDirectory: vi.fn() },
      query: { keyword: "海", filter: null, token: 1 },
      indexStatus: readyStatus(),
      onRebuild: vi.fn(), onCancelRebuild: vi.fn(), onFilterChange: vi.fn(), onOpenFolder: vi.fn(),
      onSessionChanged: vi.fn(),
    };
    const page = render(<SearchResultsPage {...pageProps} active />);
    await user.click(await screen.findByRole("option", { name: /海边日记\.mp4/ }));
    expect(document.querySelector(".mp-selection-header [aria-label=\"已选 1 项\"]")).not.toBeNull();
    page.rerender(<SearchResultsPage {...pageProps} active={false} />);
    page.rerender(<SearchResultsPage {...pageProps} active />);
    expect(document.querySelector(".mp-selection-header [aria-label=\"已选 1 项\"]")).toBeNull();
  });
});


describe("search open location", () => {
  it("search_menu_offers_open_location_for_single", async () => {
    const onOpenLocation = vi.fn();
    renderResults(hitsPort(), richDrivePort(), { onOpenLocation });
    const item = await screen.findByRole("option", { name: /海边日记/ });
    fireEvent.contextMenu(item);
    await userEvent.click(await screen.findByRole("menuitem", { name: "打开所在文件夹" }));
    expect(onOpenLocation).toHaveBeenCalledWith(expect.objectContaining({ id: "v1" }));
  });

  it("search_open_location_hidden_for_multi_select", async () => {
    renderResults(hitsPort(), richDrivePort(), { onOpenLocation: vi.fn() });
    const item = await screen.findByRole("option", { name: /海边日记/ });
    await userEvent.click(item);
    fireEvent.click(screen.getByRole("option", { name: /海岸日出/ }), { ctrlKey: true });
    fireEvent.contextMenu(item);
    expect(await screen.findByRole("menu", { name: "条目操作" })).toBeInTheDocument();
    expect(screen.queryByRole("menuitem", { name: "打开所在文件夹" })).toBeNull();
  });

  for (const kind of ["file", "folder"] as const) {
    it(kind === "file" ? "search_open_location_navigates_and_selects_file" : "search_open_location_for_folder_selects_folder_in_parent", async () => {
      const path = [{ id: null, name: "全部文件" }, { id: "parent", name: "父目录" }];
      const deps: OpenDriveEntryDeps = {
        sessionId: "s1", activeSessionIdRef: { current: "s1" },
        getEntry: vi.fn(async () => ({ id: "item", name: "项目", kind, category: "video" as const, sizeBytes: 1,
          modifiedAt: "2026-01-01", createdAt: null, starred: false, locationPath: path, folderStats: null })),
        canPlayMedia: true, openMediaEntry: vi.fn(), setFilesNavigate: vi.fn(),
        clearFilesSearchOrigin: vi.fn(), openFilesPage: vi.fn(),
        navSeqRef: { current: 0 },
      };
      const origin = vi.fn();
      openDriveEntry(deps, { id: "item", kind, category: "video" }, undefined, origin);
      await waitFor(() => expect(deps.setFilesNavigate).toHaveBeenCalledWith(expect.objectContaining({ path, selectEntryId: "item" })));
      expect(origin).toHaveBeenCalledWith("parent");
      expect(deps.openFilesPage).toHaveBeenCalled();
      expect(deps.openMediaEntry).not.toHaveBeenCalled();
      expect(deps.clearFilesSearchOrigin).not.toHaveBeenCalled();
    });
  }
});
