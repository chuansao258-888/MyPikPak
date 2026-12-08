import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FileList } from "../../src/components/FileList";
import type { CollectionEntry } from "../../src/components/FileCard";
import {
  VIEW_SWITCH_KEYFRAMES,
  VIEW_SWITCH_OPTIONS,
  VIEW_SWITCH_REDUCED_KEYFRAMES,
} from "../../src/components/motion";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";
import type { DriveEntry } from "../../src/domain/drive";

type FakeWaapi = {
  playState: AnimationPlayState;
  pending: boolean;
  commitStyles: ReturnType<typeof vi.fn>;
  cancel: ReturnType<typeof vi.fn>;
  finished: Promise<Animation>;
  onfinish: (() => void) | null;
  oncancel: (() => void) | null;
  finish: () => void;
};

type AnimateCall = {
  keyframes: Keyframe[];
  options: KeyframeAnimationOptions;
  animation: FakeWaapi;
};

const originalAnimate = HTMLElement.prototype.animate;

function installAnimate(): { animate: ReturnType<typeof vi.fn>; calls: AnimateCall[] } {
  const calls: AnimateCall[] = [];
  const animate = vi.fn((keyframes: Keyframe[] | PropertyIndexedKeyframes | null, options?: number | KeyframeAnimationOptions) => {
    const animation: FakeWaapi = {
      playState: "running",
      pending: false,
      commitStyles: vi.fn(),
      cancel: vi.fn(),
      finished: new Promise<Animation>(() => undefined),
      onfinish: null,
      oncancel: null,
      finish: () => {
        animation.playState = "finished";
        animation.onfinish?.();
      },
    };
    calls.push({ keyframes: keyframes as Keyframe[], options: options as KeyframeAnimationOptions, animation });
    return animation as unknown as Animation;
  });
  HTMLElement.prototype.animate = animate as unknown as HTMLElement["animate"];
  return { animate, calls };
}

const labels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已加星标",
};

const items: CollectionEntry[] = [
  { id: "item-1", name: "海边的清晨.mp4", kind: "file", category: "video", sizeLabel: "12 MB", modifiedLabel: "2026-12-01", starred: false },
];

const fileProps = { selectedIds: [] as string[], labels, onSelect: vi.fn(), onOpen: vi.fn() };

const VIEW_SWITCH_DURATION = VIEW_SWITCH_OPTIONS.duration;
const VIEW_SWITCH_EASING = VIEW_SWITCH_OPTIONS.easing;

function findViewSwitchCalls(calls: AnimateCall[]): AnimateCall[] {
  return calls.filter((call) => call.options.duration === VIEW_SWITCH_DURATION);
}

let restoreCardRect: (() => void) | null = null;

function stubCardRect(): void {
  const original = HTMLElement.prototype.getBoundingClientRect;
  Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", {
    configurable: true,
    writable: true,
    value: function getBoundingClientRect(this: HTMLElement) {
      return this.matches(".mp-file-card")
        ? new DOMRect(100, 120, 200, 192)
        : original.call(this);
    },
  });
  restoreCardRect = () => {
    Object.defineProperty(HTMLElement.prototype, "getBoundingClientRect", {
      configurable: true, writable: true, value: original,
    });
  };
}

function findExitGhosts(): Element[] {
  return Array.from(document.body.querySelectorAll(".mp-row-exit"));
}

afterEach(() => {
  restoreCardRect?.();
  restoreCardRect = null;
  document.querySelectorAll(".mp-row-exit").forEach((ghost) => ghost.remove());
  HTMLElement.prototype.animate = originalAnimate;
  delete document.documentElement.dataset.reducedMotion;
  cleanup();
});

describe("UI-R68b shared view-switch motion", () => {
  it("FileList animates both grid→list and list→grid with the shared non-overshooting keyframes", () => {
    const { calls } = installAnimate();
    const view = render(<FileList {...fileProps} items={items} viewMode="grid" />);

    calls.length = 0;
    view.rerender(<FileList {...fileProps} items={items} viewMode="list" />);
    const toList = findViewSwitchCalls(calls);
    expect(toList).toHaveLength(1);
    expect(toList[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
    expect(toList[0]!.options).toMatchObject({
      duration: 200,
      easing: "cubic-bezier(0.2, 0, 0, 1)",
      fill: "both",
    });
    expect(VIEW_SWITCH_KEYFRAMES).toEqual([
      { opacity: 0.65, transform: "translateY(6px)" },
      { opacity: 1, transform: "translateY(0)" },
    ]);
    for (const frame of toList[0]!.keyframes) {
      expect(String(frame.transform ?? "")).not.toContain("scale");
    }

    toList[0]!.animation.finish();
    calls.length = 0;
    view.rerender(<FileList {...fileProps} items={items} viewMode="grid" />);
    const toGrid = findViewSwitchCalls(calls);
    expect(toGrid).toHaveLength(1);
    expect(toGrid[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
    expect(toGrid[0]!.options).toMatchObject({
      duration: VIEW_SWITCH_DURATION,
      easing: VIEW_SWITCH_EASING,
      fill: "both",
    });
  });

  it("FileList uses the reduced keyframes under reduced motion", () => {
    const { calls } = installAnimate();
    const view = render(<FileList {...fileProps} items={items} viewMode="grid" />);

    calls.length = 0;
    document.documentElement.dataset.reducedMotion = "true";
    view.rerender(<FileList {...fileProps} items={items} viewMode="list" />);

    const reduced = calls.find((call) => call.options.duration === 120 && call.options.easing === "ease-out");
    expect(reduced).toBeDefined();
    expect(reduced!.keyframes).toEqual(VIEW_SWITCH_REDUCED_KEYFRAMES);
  });

  it("CollectionsPage animates both directions on an active collection", async () => {
    const { calls } = installAnimate();
    localStorage.clear();

    const collection: CollectionNode = {
      collectionId: "root", parentId: null, name: "合集根", itemCount: 1, directItemCount: 1,
      createdAtMs: 1, updatedAtMs: 1,
    };
    const entry: DriveEntry = {
      id: "doc-1", name: "说明.txt", kind: "file", category: "doc",
      sizeBytes: 10, modifiedAt: "2026-01-01T00:00:00Z", starred: false,
    };
    const port: CollectionsPort = {
      listTree: vi.fn(async () => [collection]),
      create: vi.fn(async () => collection),
      rename: vi.fn(async () => collection),
      move: vi.fn(async () => null),
      delete: vi.fn(async () => ({
        root: { id: "root", parentId: null, name: "合集根", createdAt: 1, updatedAt: 1, sortKey: 1024 },
        descendants: [],
        items: [],
      })),
      restore: vi.fn(async () => null),
      deletePreview: vi.fn(async () => ({ descendants: 0, distinctItems: 0 })),
      listItems: vi.fn(async () => [{ entryId: entry.id, addedAtMs: 1, entry }]),
      setMemberships: vi.fn(async () => null),
      removeItems: vi.fn(async () => null),
      entryMemberships: vi.fn(async () => []),
    };

    render(
      <CollectionsPage
        port={port}
        sessionId="view-switch"
        accountLabel="acct"
        drivePort={{}}
        onPublishFeedback={vi.fn()}
      />,
    );

    const tree = await screen.findByRole("tree", { name: "合集树" });
    fireEvent.click(within(tree).getByRole("button", { name: "合集根" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

    calls.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    const toList = findViewSwitchCalls(calls);
    expect(toList).toHaveLength(1);
    expect(toList[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
    expect(toList[0]!.options).toMatchObject({
      duration: 200,
      easing: "cubic-bezier(0.2, 0, 0, 1)",
      fill: "both",
    });

    toList[0]!.animation.finish();
    calls.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    const toGrid = findViewSwitchCalls(calls);
    expect(toGrid).toHaveLength(1);
    expect(toGrid[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
    expect(toGrid[0]!.options).toMatchObject({
      duration: 200,
      easing: "cubic-bezier(0.2, 0, 0, 1)",
      fill: "both",
    });
  });
});

describe("UI-R68c cross-scope view switching", () => {
  const gridItems: CollectionEntry[] = [
    { id: "old-1", name: "旧页面一.mp4", kind: "file", category: "video", sizeLabel: "12 MB", modifiedLabel: "2026-12-01", starred: false },
    { id: "old-2", name: "旧页面二.mp4", kind: "file", category: "video", sizeLabel: "8 MB", modifiedLabel: "2026-12-02", starred: false },
  ];
  const nextScopeItems: CollectionEntry[] = [
    { id: "new-1", name: "新页面.txt", kind: "file", category: "doc", sizeLabel: "1 KB", modifiedLabel: "2026-12-03", starred: false },
  ];

  it("ui_r68c_scope_change_grid_to_list_skips_exit_ghosts_and_view_switch_motion", () => {
    const { calls } = installAnimate();
    stubCardRect();
    const view = render(
      <FileList {...fileProps} items={gridItems} viewMode="grid" scopeKey="1" />,
    );

    calls.length = 0;
    view.rerender(
      <FileList {...fileProps} items={nextScopeItems} viewMode="list" scopeKey="2" />,
    );

    expect(findExitGhosts()).toHaveLength(0);
    expect(findViewSwitchCalls(calls)).toHaveLength(0);
  });

  it("ui_r68c_same_scope_grid_to_list_still_animates_without_exit_ghosts", () => {
    const { calls } = installAnimate();
    stubCardRect();
    const view = render(
      <FileList {...fileProps} items={gridItems} viewMode="grid" scopeKey="1" />,
    );

    calls.length = 0;
    view.rerender(
      <FileList {...fileProps} items={gridItems.slice(0, 1)} viewMode="list" scopeKey="1" />,
    );

    expect(findExitGhosts()).toHaveLength(0);
    const switchCalls = findViewSwitchCalls(calls);
    expect(switchCalls).toHaveLength(1);
    expect(switchCalls[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
  });

  it("ui_r68c_deactivating_clears_active_exit_ghosts", () => {
    installAnimate();
    stubCardRect();
    const visibleItems = gridItems.slice(0, 1);
    const view = render(
      <FileList {...fileProps} items={gridItems} viewMode="grid" scopeKey="1" />,
    );

    view.rerender(
      <FileList {...fileProps} items={visibleItems} viewMode="grid" scopeKey="1" />,
    );
    expect(findExitGhosts()).toHaveLength(1);
    expect(findExitGhosts()[0]).toHaveAttribute("data-entry-id", "old-2");

    view.rerender(
      <FileList {...fileProps} active={false} items={visibleItems} viewMode="grid" scopeKey="1" />,
    );
    expect(findExitGhosts()).toHaveLength(0);
  });

  it("ui_r68c_collections_switch_does_not_animate_view_switch", async () => {
    const { calls } = installAnimate();
    localStorage.clear();

    const gridCollection: CollectionNode = {
      collectionId: "grid-col", parentId: null, name: "网格合集", itemCount: 1, directItemCount: 1,
      createdAtMs: 1, updatedAtMs: 1,
    };
    const listCollection: CollectionNode = {
      collectionId: "list-col", parentId: null, name: "列表合集", itemCount: 1, directItemCount: 1,
      createdAtMs: 1, updatedAtMs: 1,
    };
    const entry: DriveEntry = {
      id: "doc-1", name: "说明.txt", kind: "file", category: "doc",
      sizeBytes: 10, modifiedAt: "2026-01-01T00:00:00Z", starred: false,
    };
    const port: CollectionsPort = {
      listTree: vi.fn(async () => [gridCollection, listCollection]),
      create: vi.fn(async () => gridCollection),
      rename: vi.fn(async () => gridCollection),
      move: vi.fn(async () => null),
      delete: vi.fn(async () => ({
        root: { id: "grid-col", parentId: null, name: "网格合集", createdAt: 1, updatedAt: 1, sortKey: 1024 },
        descendants: [],
        items: [],
      })),
      restore: vi.fn(async () => null),
      deletePreview: vi.fn(async () => ({ descendants: 0, distinctItems: 0 })),
      listItems: vi.fn(async () => [{ entryId: entry.id, addedAtMs: 1, entry }]),
      setMemberships: vi.fn(async () => null),
      removeItems: vi.fn(async () => null),
      entryMemberships: vi.fn(async () => []),
    };
    // COL-3e remembers the poster/list toggle per collection; the second
    // collection is seeded as list so the switch also changes the view.
    localStorage.setItem("mypikpak.collections.preferences:acct:list-col", JSON.stringify({ view: "list" }));

    render(
      <CollectionsPage
        port={port}
        sessionId="view-switch-scope"
        accountLabel="acct"
        drivePort={{}}
        onPublishFeedback={vi.fn()}
      />,
    );

    const tree = await screen.findByRole("tree", { name: "合集树" });
    fireEvent.click(within(tree).getByRole("button", { name: "网格合集" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");

    calls.length = 0;
    fireEvent.click(within(tree).getByRole("button", { name: "列表合集" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    expect(screen.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
    expect(findViewSwitchCalls(calls)).toHaveLength(0);
    // Horizontal collection navigation still runs the 140ms slide-in transition.
    const horizontalNavCalls = calls.filter(
      (call) => call.options.duration === 140
        && call.keyframes.some((frame) => frame.transform === "translateX(0)"),
    );
    expect(horizontalNavCalls).toHaveLength(1);

    calls.length = 0;
    fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
    await screen.findByRole("option", { name: /说明\.txt/ });
    const withinCollection = findViewSwitchCalls(calls);
    expect(withinCollection).toHaveLength(1);
    expect(withinCollection[0]!.keyframes).toEqual(VIEW_SWITCH_KEYFRAMES);
  });
});