import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "react";
import { SearchResultsPage } from "../../src/features/search";
import type { DriveEntry, DrivePort, BatchItemResult } from "../../src/features/files";
import { hit, port } from "./search-helpers";

type LocalPins = NonNullable<ComponentProps<typeof SearchResultsPage>["localPins"]>;

function fakePins(pinned: string[] = []) {
  const pinnedIds = new Set(pinned);
  const pinEntries = vi.fn(async (entries: DriveEntry[], _parentId: string | null) => {
    entries.forEach((entry) => pinnedIds.add(entry.id));
  });
  const unpinEntries = vi.fn(async (ids: string[]) => {
    ids.forEach((id) => pinnedIds.delete(id));
  });
  const fake = { pinnedIds, pinEntries, unpinEntries, pins: [] as { entryId: string }[] };
  return { ...fake, asProp: fake as unknown as LocalPins };
}

const threeHits = () => port({
  query: vi.fn(async () => ({
    items: [
      hit("v1", "海边日记.mp4", { parentId: "p1" }),
      hit("i1", "海岸日出.jpg", { category: "image", parentId: "p2" }),
      hit("f1", "相册文件夹", { kind: "folder", category: "folder", sizeBytes: null, parentId: "p1" }),
    ],
    nextCursor: null,
    coverage: { source: "local", completeness: "complete", reason: null },
  })) as import("../../src/features/search").SearchPort["query"],
});

const activeIndex = {
  phase: "active" as const, generation: 1,
  coverage: { source: "local" as const, completeness: "complete" as const, reason: null },
  scannedDirectories: 3, indexedEntries: 9,
  supportedFilters: [] as import("../../src/features/search").SearchFilter[], lastError: null,
};

function renderPage(searchPort = threeHits(), overrides: Partial<ComponentProps<typeof SearchResultsPage>> = {}) {
  return render(
    <SearchResultsPage
      sessionId="s1"
      active
      port={searchPort}
      drivePort={{ listDirectory: vi.fn() }}
      query={{ keyword: "海", filter: null, token: 1 }}
      indexStatus={activeIndex}
      onRebuild={vi.fn()}
      onCancelRebuild={vi.fn()}
      onFilterChange={vi.fn()}
      onOpenFolder={vi.fn()}
      onSessionChanged={vi.fn()}
      {...overrides}
    />,
  );
}

afterEach(cleanup);

describe("CONS lane se", () => {
  it("SEL-A04 search results get 固定/取消固定 in the context menu and bottom bar on the shared localPins", async () => {
    const pins = fakePins();
    const drivePort = { listDirectory: vi.fn(), pinEntry: vi.fn(), unpinEntry: vi.fn() } as unknown as DrivePort;
    renderPage(threeHits(), { localPins: pins.asProp, drivePort });
    await screen.findByText("海边日记.mp4");

    fireEvent.click(screen.getByText("海边日记.mp4"));
    // Bottom bar parity with FilesPage: same label, backed by the same localPins functions.
    const barPin = await screen.findByRole("button", { name: "固定" });
    fireEvent.click(barPin);
    expect(pins.pinEntries).toHaveBeenCalledTimes(1);
    const barCall = pins.pinEntries.mock.calls[0]!;
    expect(barCall[0].map((entry: DriveEntry) => entry.id)).toEqual(["v1"]);
    // Each pin records the hit's own parent path so the 已固定 page opens correctly.
    expect(barCall[1]).toBe("p1");

    // Context menu parity: 固定 appears on the right-clicked hit.
    fireEvent.contextMenu(screen.getByText("海岸日出.jpg"));
    const menuItem = await screen.findByRole("menuitem", { name: "固定" });
    fireEvent.click(menuItem);
    expect(pins.pinEntries).toHaveBeenCalledTimes(2);
    const menuCall = pins.pinEntries.mock.calls[1]!;
    expect(menuCall[0].map((entry: DriveEntry) => entry.id)).toEqual(["i1"]);
    expect(menuCall[1]).toBe("p2");
    cleanup();

    // Already-pinned selection flips to 取消固定 and calls unpinEntries (same names as FilesPage).
    const pinned = fakePins(["v1"]);
    renderPage(threeHits(), { localPins: pinned.asProp, drivePort });
    await screen.findByText("海边日记.mp4");
    fireEvent.click(screen.getByText("海边日记.mp4"));
    const barUnpin = await screen.findByRole("button", { name: "取消固定" });
    fireEvent.click(barUnpin);
    expect(pinned.unpinEntries).toHaveBeenCalledWith(["v1"]);
  });

  it("SEL-A05 DriveSort compacts below the shared 1120 px breakpoint like FilesPage", async () => {
    const onChangeSort = vi.fn();
    const stub = (matches: boolean) => vi.stubGlobal("matchMedia", (query: string) => ({
      matches, media: query, onchange: null,
      addEventListener: vi.fn(), removeEventListener: vi.fn(), addListener: vi.fn(), removeListener: vi.fn(), dispatchEvent: vi.fn(),
    }));
    // Narrow window (980 px → matchMedia matches): icon-only compact control.
    stub(true);
    Object.defineProperty(window, "innerWidth", { value: 980, configurable: true, writable: true });
    renderPage(threeHits(), { onChangeSort });
    await screen.findByText("海边日记.mp4");
    expect(document.querySelector(".mp-search-results .mp-sort-icon")).not.toBeNull();
    expect(document.querySelector(".mp-search-results .mp-sort-trigger")).toBeNull();
    cleanup();
    // Wide window (1440 px): full sort trigger, same as FilesPage.
    stub(false);
    Object.defineProperty(window, "innerWidth", { value: 1440, configurable: true, writable: true });
    renderPage(threeHits(), { onChangeSort });
    await screen.findByText("海边日记.mp4");
    expect(document.querySelector(".mp-search-results .mp-sort-trigger")).not.toBeNull();
    expect(document.querySelector(".mp-search-results .mp-sort-icon")).toBeNull();
    vi.unstubAllGlobals();
  });

  it("CON-P-7 index failure never shows 没有匹配结果 and always offers 「重试」", async () => {
    const failedIndex = {
      phase: "failed" as const, generation: 2,
      coverage: { source: "none" as const, completeness: "none" as const, reason: null },
      scannedDirectories: 1, indexedEntries: 0, supportedFilters: [], lastError: "network_failed",
    };
    const onRebuild = vi.fn();

    // First failure without results: shared failure state + 重试, not 「没有匹配结果」.
    renderPage(port({ query: vi.fn(async () => ({
      items: [], nextCursor: null,
      coverage: { source: "none" as const, completeness: "none" as const, reason: null },
    })) as import("../../src/features/search").SearchPort["query"] }),
      { indexStatus: failedIndex, onRebuild });
    await screen.findByText("索引建立失败：网络错误");
    expect(screen.queryByText("没有匹配结果")).toBeNull();
    const retry = screen.getByRole("button", { name: "重试" });
    fireEvent.click(retry);
    expect(onRebuild).toHaveBeenCalledTimes(1);
    cleanup();

    // With results already shown: keep content, inline notice + 重试 (CONS-R10).
    renderPage(threeHits(), { indexStatus: failedIndex, onRebuild });
    await screen.findByText("海边日记.mp4");
    const notice = document.querySelector(".mp-search-results .mp-inline-notice");
    expect(notice).not.toBeNull();
    expect(within(notice as HTMLElement).getByRole("button", { name: "重试" })).toBeInTheDocument();
    expect(within(notice as HTMLElement).getByText("索引建立失败：网络错误")).toBeInTheDocument();
    expect(screen.queryByText("没有匹配结果")).toBeNull();
    cleanup();

    // Query request failure without data: EmptyState failure with 重试.
    renderPage(port({
      query: vi.fn(async () => { throw { code: "network_failed", messageKey: "search.remote_failed", retry: "manual" }; }) as import("../../src/features/search").SearchPort["query"],
    }));
    await screen.findByText("搜索失败");
    expect(screen.getByRole("button", { name: "重试" })).toBeInTheDocument();
    expect(screen.queryByText("没有匹配结果")).toBeNull();
  });

  it("CONS-R5 / CON-A-4 Ctrl+A, Delete and F2 drive the shared list contract on search results", async () => {
    let rejectTrash: (error: unknown) => void = () => {};
    const moveToTrash = vi.fn((_input: { entryIds: string[]; expectedSessionId: string; requestId: string }) =>
      new Promise<BatchItemResult[]>((_resolve, reject) => { rejectTrash = reject; }));
    const onPublishFeedback = vi.fn();
    const drivePort = {
      listDirectory: vi.fn(),
      renameEntry: vi.fn(async () => ({})),
    } as unknown as DrivePort;
    renderPage(threeHits(), { moveToTrash, onPublishFeedback, drivePort });
    await screen.findByText("海边日记.mp4");

    // F2 = rename the single selection through the existing rename dialog.
    fireEvent.click(screen.getByText("海边日记.mp4"));
    fireEvent.keyDown(screen.getByText("海边日记.mp4"), { key: "F2" });
    expect(await screen.findByText("新名称")).toBeInTheDocument();
    fireEvent.click(document.querySelector("[data-dialog-cancel]") as HTMLElement);
    await waitFor(() => expect(screen.queryByText("新名称")).toBeNull());

    // Ctrl+A selects exactly the header 全选 id set (all loaded hits, CONS-R1).
    fireEvent.keyDown(document.querySelector(".mp-search-results [role='listbox']") as HTMLElement, { key: "a", ctrlKey: true });
    await waitFor(() => expect(document.querySelector('[aria-label="已选 3 项"]')).not.toBeNull());

    // Delete = the bottom-bar 移到回收站 function itself: optimistic before the port settles.
    fireEvent.keyDown(document.querySelector(".mp-search-results [role='listbox']") as HTMLElement, { key: "Delete" });
    expect(moveToTrash).toHaveBeenCalledTimes(1);
    expect(moveToTrash.mock.calls[0]![0].entryIds).toEqual(["v1", "i1", "f1"]);
    await waitFor(() => expect(screen.queryByText("海边日记.mp4")).toBeNull(), { timeout: 2_000 });

    // Failure rolls the rows back and reports in-page from locale strings.
    rejectTrash({ code: "network_failed", messageKey: "ipc.network_failed", retry: "manual" });
    await screen.findByText("海边日记.mp4");
    await screen.findByText("海岸日出.jpg");
    await screen.findByText("相册文件夹");
    await waitFor(() => expect(onPublishFeedback).toHaveBeenCalledWith(expect.any(String), "alert", undefined));
  });
});
