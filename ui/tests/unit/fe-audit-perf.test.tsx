import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FileList, type CollectionEntry, type FileListLabels } from "../../src/components";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";
import { COLLECTION_MEMBERSHIP_CHANGED_EVENT } from "../../src/components/collectionMembershipEvents";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import { CleanupDialog } from "../../src/features/duplicates/components/CleanupDialog";
import { useCollectionMemberships } from "../../src/app/hooks/useCollectionMemberships";
import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";
import type { DuplicateEntry, DuplicateGroup, DuplicatesPort } from "../../src/domain/duplicates";

const iconRenderCounter = vi.hoisted(() => ({ count: 0 }));

vi.mock("../../src/components/Icon", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../src/components/Icon")>();
  return {
    ...actual,
    Icon: (props: Parameters<typeof actual.Icon>[0]) => {
      iconRenderCounter.count += 1;
      return actual.Icon(props);
    },
  };
});

const thumbnailMocks = vi.hoisted(() => ({
  onVisibleEntriesChange: vi.fn(),
  onThumbnailError: vi.fn(),
  thumbnailUrls: new Map<string, string>(),
  folderPreviews: new Map(),
}));

vi.mock("../../src/components/useThumbnails", () => ({
  useThumbnails: () => ({
    thumbnailUrls: thumbnailMocks.thumbnailUrls,
    folderPreviews: thumbnailMocks.folderPreviews,
    onVisibleEntriesChange: thumbnailMocks.onVisibleEntriesChange,
    onThumbnailError: thumbnailMocks.onThumbnailError,
  }),
}));

const labels: FileListLabels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已加星标",
};

function makeItems(count: number): CollectionEntry[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `item-${index}`,
    name: `Item ${index}`,
    kind: "file",
    category: index % 4 === 0 ? "image" : "video",
    sizeLabel: "1 MB",
    modifiedLabel: "2026-12-01",
  }));
}

afterEach(() => vi.useRealTimers());

describe("FE-PERF-01 FileRow/FileCard memo", () => {
  it("does not re-render unaffected rows when one row's selection toggles", () => {
    const items = makeItems(200);
    const memberships = new Map([
      ["item-1", { count: 2, tooltip: "已在 2 个合集：A、B" }],
      ["item-2", { count: 1, tooltip: "已在 1 个合集：A" }],
    ]);
    const onSelect = vi.fn();
    const onOpen = vi.fn();
    const onItemDragStart = vi.fn();
    const props = {
      items,
      labels,
      viewMode: "list" as const,
      collectionMemberships: memberships,
      onItemDragStart,
      onSelect,
      onOpen,
    };
    const { rerender } = render(<FileList {...props} selectedIds={[]} />);

    iconRenderCounter.count = 0;
    // A page may recreate its drag handler each render; the shared wrapper must
    // still keep the unaffected rows memoized.
    rerender(<FileList {...props} onItemDragStart={vi.fn()} selectedIds={["item-5"]} />);
    // Only the toggled row re-renders (type tile + selection check).
    expect(iconRenderCounter.count).toBeLessThanOrEqual(3);
  });

  it("forwards the row's entry id to the shared drag callback", () => {
    const onItemDragStart = vi.fn();
    const onSelect = vi.fn();
    const onOpen = vi.fn();
    render(
      <FileList
        items={makeItems(10)}
        selectedIds={[]}
        viewMode="list"
        labels={labels}
        collectionMemberships={new Map([["item-1", { count: 1, tooltip: "已在 1 个合集：A" }]])}
        onItemDragStart={onItemDragStart}
        onSelect={onSelect}
        onOpen={onOpen}
      />,
    );
    fireEvent.dragStart(screen.getAllByRole("option")[1]!);
    expect(onItemDragStart).toHaveBeenCalledTimes(1);
    expect(onItemDragStart.mock.calls[0]?.[1]).toBe("item-1");
  });
});

describe("FE-PERF-02 thumbnail cache batching", () => {
  beforeEach(() => thumbnailUrlCache.reset());

  it("notifies listeners once per batch and preserves the other snapshot identity", () => {
    const listener = vi.fn();
    const unsubscribe = thumbnailUrlCache.subscribe(listener);
    thumbnailUrlCache.useSession("session-batch");
    const previewsBefore = thumbnailUrlCache.previewsSnapshot("session-batch");

    thumbnailUrlCache.setUrls("session-batch", [
      { id: "a", modifiedAt: null, url: "url://a" },
      { id: "b", modifiedAt: null, url: "url://b" },
      { id: "c", modifiedAt: "2026-12-01T00:00:00Z", url: "url://c" },
    ]);
    expect(listener).toHaveBeenCalledTimes(1);
    const urlsSnapshot = thumbnailUrlCache.urlsSnapshot("session-batch");
    expect(urlsSnapshot.size).toBe(3);
    expect(urlsSnapshot.get("c")).toBe("url://c");
    // A URL batch must not invalidate the previews Map reference.
    expect(thumbnailUrlCache.previewsSnapshot("session-batch")).toBe(previewsBefore);

    thumbnailUrlCache.setPreviews("session-batch", [
      { id: "folder", modifiedAt: null, children: [{ id: "child", category: "image" }] },
    ]);
    expect(listener).toHaveBeenCalledTimes(2);
    // A preview batch must not invalidate the URLs Map reference.
    expect(thumbnailUrlCache.urlsSnapshot("session-batch")).toBe(urlsSnapshot);
    expect(thumbnailUrlCache.previewsSnapshot("session-batch").get("folder")).toHaveLength(1);

    unsubscribe();
  });
});

describe("FE-PERF-05 duplicates rendering", () => {
  const duplicateEntry = (id: string, patch: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
    id,
    name: id,
    parentId: null,
    parentPath: "",
    modifiedAt: null,
    createdAt: "2024-01-01T00:00:00Z",
    starred: false,
    inCollections: 0,
    ...patch,
  });

  const duplicateGroup = (): DuplicateGroup => ({
    contentHash: "hash",
    sizeBytes: 2_000_000,
    entries: [duplicateEntry("keep", { starred: true }), duplicateEntry("remove")],
  });

  const duplicatesPort = (): DuplicatesPort => ({
    find: vi.fn(async () => ({
      generation: 1,
      coverage: { files: 2, filesWithHash: 2, building: false },
      groups: [duplicateGroup()],
    })),
  }) as unknown as DuplicatesPort;

  it("does not re-run onVisibleEntriesChange on unrelated state updates", async () => {
    thumbnailMocks.onVisibleEntriesChange.mockClear();
    render(
      <DuplicatesView
        port={duplicatesPort()}
        drivePort={{} as never}
        sessionId="session-duplicates"
        scope={{ kind: "all" }}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    await screen.findByText("remove");
    // Let the initial load and its visibility report settle before measuring, so a late
    // mount-time report is not mistaken for one caused by the click.
    await waitFor(async () => {
      const before = thumbnailMocks.onVisibleEntriesChange.mock.calls.length;
      await act(async () => { await new Promise((resolve) => setTimeout(resolve, 50)); });
      expect(thumbnailMocks.onVisibleEntriesChange.mock.calls.length).toBe(before);
    });
    thumbnailMocks.onVisibleEntriesChange.mockClear();

    await act(async () => {
      fireEvent.click(screen.getAllByRole("checkbox", { name: /^移到回收站：/ })[0]!);
    });
    expect(thumbnailMocks.onVisibleEntriesChange).not.toHaveBeenCalled();
  });

  it("shows the formatted reclaimable size, not raw bytes", () => {
    render(
      <CleanupDialog
        open
        count={2}
        bytes={2_000_000}
        membershipCount={0}
        pending={false}
        onCancel={vi.fn()}
        onConfirm={vi.fn()}
      />,
    );
    expect(screen.getByText(/可释放 1\.9 MB/)).toBeInTheDocument();
    expect(screen.queryByText(/字节/)).toBeNull();
  });
});

describe("FE-PERF-06 collection membership debounce & cache", () => {
  const entry = (id: string): CollectionEntry => ({
    id,
    name: id,
    kind: "file",
    category: "image",
    sizeLabel: "1 MB",
    modifiedLabel: "",
  });

  const node = (collectionId: string): CollectionNode => ({
    collectionId,
    parentId: null,
    name: `Collection ${collectionId}`,
    itemCount: 0,
    directItemCount: 0,
    createdAtMs: 0,
    updatedAtMs: 0,
  });

  it("debounces rapid visible updates and only queries uncached ids until the change event", async () => {
    vi.useFakeTimers();
    const listTree = vi.fn(async () => [node("c1")]);
    const entryMemberships = vi.fn(async ({ entryIds }: { entryIds: string[] }) =>
      entryIds.map((entryId) => ({ entryId, collectionIds: entryId === "a" ? ["c1"] : [] })),
    );
    const port = { listTree, entryMemberships } as unknown as CollectionsPort;
    const { result } = renderHook(() => useCollectionMemberships(port, "session-memberships"));

    // Leading edge: the first visible batch is queried immediately.
    act(() => result.current.onVisibleEntriesChange([entry("a")]));
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(entryMemberships).toHaveBeenCalledTimes(1);
    expect(vi.mocked(entryMemberships).mock.calls[0]?.[0].entryIds).toEqual(["a"]);
    expect(result.current.badges.get("a")?.count).toBe(1);

    // A rapid scroll burst is coalesced into one trailing query.
    act(() => result.current.onVisibleEntriesChange([entry("a"), entry("b")]));
    act(() => result.current.onVisibleEntriesChange([entry("a"), entry("b"), entry("c")]));
    expect(entryMemberships).toHaveBeenCalledTimes(1);
    await act(async () => {
      vi.advanceTimersByTime(80);
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(entryMemberships).toHaveBeenCalledTimes(2);
    // "a" is cached, so only the newly visible ids are queried.
    expect(vi.mocked(entryMemberships).mock.calls[1]?.[0].entryIds).toEqual(["b", "c"]);

    // Re-reporting the same visible ids is served entirely from the cache.
    act(() => result.current.onVisibleEntriesChange([entry("a"), entry("b"), entry("c")]));
    await act(async () => {
      vi.advanceTimersByTime(80);
      await Promise.resolve();
    });
    expect(entryMemberships).toHaveBeenCalledTimes(2);

    // A membership change clears the per-session cache and re-queries now.
    act(() => {
      window.dispatchEvent(new CustomEvent(COLLECTION_MEMBERSHIP_CHANGED_EVENT));
    });
    await act(async () => {
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(entryMemberships).toHaveBeenCalledTimes(3);
    expect(vi.mocked(entryMemberships).mock.calls[2]?.[0].entryIds).toEqual(["a", "b", "c"]);
  });
});
