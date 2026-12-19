import { cleanup, render, screen } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { afterEach, expect, it, vi } from "vitest";
import { NavIndicator, useNavIndicator } from "../../src/components/NavIndicator";
import { entryVisual, shareEntryVisual } from "../../src/domain/entryVisual";
import { SharesPage } from "../../src/features/shares/SharesPage";
import { record, sharePort } from "./share-fixture";
import { FilesPage } from "../../src/features/files/FilesPage";
import type { DrivePort } from "../../src/features/files";

const offsetTopDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetTop");
const offsetHeightDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  if (offsetTopDescriptor) Object.defineProperty(HTMLElement.prototype, "offsetTop", offsetTopDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "offsetTop");
  if (offsetHeightDescriptor) Object.defineProperty(HTMLElement.prototype, "offsetHeight", offsetHeightDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "offsetHeight");
});

it("ux_01_nav_indicator_follows_resize", () => {
  const observers: ResizeObserver[] = [];
  class TestResizeObserver {
    constructor(private readonly callback: ResizeObserverCallback) { observers.push(this as unknown as ResizeObserver); }
    observe() {}
    unobserve() {}
    disconnect = vi.fn();
    trigger() { this.callback([], this as unknown as ResizeObserver); }
  }
  vi.stubGlobal("ResizeObserver", TestResizeObserver);
  const animate = vi.fn(() => ({
    playState: "finished", pending: false, cancel: vi.fn(),
    onfinish: null, oncancel: null, commitStyles: vi.fn(),
  }) as unknown as Animation);
  const animateDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "animate");
  Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, value: animate });

  function Harness({ top, height }: { top: number; height: number }) {
    const { listRef, indicatorRef } = useNavIndicator({ activeKey: "shares", itemCount: 2 });
    return <nav ref={listRef}><button aria-current="page" data-top={top} data-height={height}>分享</button>
      <button>文件</button><NavIndicator indicatorRef={indicatorRef} /></nav>;
  }
  Object.defineProperty(HTMLElement.prototype, "offsetTop", { configurable: true, get() { return Number(this.getAttribute("data-top") ?? 0); } });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", { configurable: true, get() { return Number(this.getAttribute("data-height") ?? 0); } });
  const view = render(<Harness top={12} height={24} />);
  const plate = view.container.querySelector(".mp-nav-indicator") as HTMLElement;
  expect(plate.style.transform).toBe("translateY(12px)");
  // MO-FIX-1: a real ResizeObserver notifies once right after observe(); the hook ignores that one.
  for (const observer of observers) (observer as unknown as TestResizeObserver).trigger();
  view.rerender(<Harness top={46} height={32} />);
  for (const observer of observers) (observer as unknown as TestResizeObserver).trigger();
  expect(plate.style.transform).toBe("translateY(46px)");
  expect(plate.style.height).toBe("32px");
  expect(animate).not.toHaveBeenCalled();
  view.unmount();
  expect(observers.every((observer) => (observer as unknown as TestResizeObserver).disconnect.mock.calls.length > 0)).toBe(true);
  if (animateDescriptor) Object.defineProperty(HTMLElement.prototype, "animate", animateDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "animate");
});

it("ux_02_share_rows_use_kind_icon", async () => {
  const list = vi.fn().mockResolvedValue({ items: [{ ...record, name: "视频.mp4", fileCount: 1 }], counts: null, nextCursor: null });
  render(<SharesPage sessionId="session" port={sharePort({ list })} contentRevision={0} onSessionChanged={vi.fn()} />);
  const row = (await screen.findByRole("button", { name: /^视频\.mp4/ })).closest(".mp-share-row-name-cell")!;
  expect(row.querySelector("[data-icon='video']")).not.toBeNull();
  expect(row.querySelector(".mp-tile-video")).not.toBeNull();
});

it("ru_07_single_icon_mapping", () => {
  expect(entryVisual("folder").icon).toBe("folder");
  expect(entryVisual("file", "image").icon).toBe("image");
  expect(entryVisual("torrent").icon).toBe("archive");
  expect(shareEntryVisual("photo.jpg", 1).icon).toBe("image");
  expect(shareEntryVisual("folder", 8).icon).toBe("folder");
  const files = [
    "../../src/components/FileRow.tsx",
    "../../src/components/ListItem.tsx",
    "../../src/features/cloud-downloads/CloudTasksPage.tsx",
    "../../src/features/history/HistoryPage.tsx",
    "../../src/features/shares/SharesPage.tsx",
  ];
  for (const file of files) {
    const source = readFileSync(new URL(file, import.meta.url), "utf8");
    expect(source).not.toMatch(/Icon\s+name=\{(?:entry\.category|kindIcon\()/);
    expect(source).not.toMatch(/name="doc"/);
  }
});

it("ux_12_no_count_on_load_failure", async () => {
  const drivePort: DrivePort = { listDirectory: vi.fn().mockRejectedValue({ code: "network_failed", messageKey: "drive.load_failed", retry: "manual" }) };
  render(<FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  expect(screen.queryByText("云盘 / 根目录")).not.toBeInTheDocument();
  expect(await screen.findByRole("heading", { name: "暂时无法读取此目录" })).toBeInTheDocument();
  expect(screen.queryByText(/0 个项目/)).not.toBeInTheDocument();

  cleanup();
  const facetPort: DrivePort = {
    listDirectory: vi.fn(),
    listFacet: vi.fn().mockRejectedValue({ code: "network_failed", messageKey: "drive.load_failed", retry: "manual" }),
  };
  render(<FilesPage sessionId="s1" drivePort={facetPort} facet="recent" rootResetSignal={0} onSessionChanged={vi.fn()} />);
  expect(await screen.findByRole("heading", { name: "暂时无法读取此目录" })).toBeInTheDocument();
  expect(screen.queryByText(/0 个项目/)).not.toBeInTheDocument();
});
