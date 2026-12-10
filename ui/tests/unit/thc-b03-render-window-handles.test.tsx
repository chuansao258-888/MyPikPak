import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { FileList, type CollectionEntry, type FileListLabels } from "../../src/components";
import { useThumbnails, type ThumbnailPort } from "../../src/components/useThumbnails";
import { GRID_OVERSCAN_ROWS, LIST_OVERSCAN_ROWS } from "../../src/components/useVirtualRows";

afterEach(() => vi.useRealTimers());

const labels: FileListLabels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已加星标",
};

const image = (index: number): CollectionEntry => ({
  id: `item-${index}`,
  name: `Item ${index}`,
  kind: "file",
  category: "image",
  sizeLabel: "12 MB",
  modifiedLabel: "2026-12-10",
});

function makePort() {
  const requests: { entryId: string; modifiedAt?: string | null }[][] = [];
  const port: ThumbnailPort = {
    requestThumbnailHandles: vi.fn(
      async (input: {
        expectedSessionId: string;
        entries: { entryId: string; modifiedAt?: string | null }[];
      }) => {
        requests.push(input.entries);
        return [];
      },
    ),
    cancelThumbnails: vi.fn(async () => {}),
  };
  return { port, requests };
}

function Harness({
  items,
  viewMode,
  port,
  sessionId,
}: {
  items: CollectionEntry[];
  viewMode: "grid" | "list";
  port: ThumbnailPort;
  sessionId: string;
}) {
  const { thumbnailUrls, onVisibleEntriesChange } = useThumbnails({ sessionId, drivePort: port });
  return (
    <div className="mp-content-scroll" data-testid="scroll">
      <FileList
        items={items}
        selectedIds={[]}
        viewMode={viewMode}
        labels={labels}
        onSelect={() => undefined}
        onOpen={() => undefined}
        thumbnailUrls={thumbnailUrls}
        onVisibleEntriesChange={onVisibleEntriesChange}
      />
    </div>
  );
}

const requestedIds = (requests: { entryId: string }[][]) =>
  new Set(requests[requests.length - 1]!.map((entry) => entry.entryId));

const itemIds = (from: number, to: number) =>
  Array.from({ length: to - from + 1 }, (_, offset) => `item-${from + offset}`);

// THC-B03 (amended 2026-12-10): handles are requested for visible rows ± 2
// (grid AND list), plus each folder's preview children. The expected sets
// below use the literal 2 so reverting the overscan constants fails the test.
//
// jsdom geometry: clientHeight is 0, so computeViewportBounds falls back to
// the 800px default viewport with top = scrollTop. List stride is 56px
// (1 column); grid stride is 192 + 20 = 212px with 3 columns (innerWidth
// 1024). Visible rows are derived from that geometry alone — the assertion
// is on the requested id set, never on container geometry.
it("thc_b03_only_render_window_tiles_request_handles", async () => {
  vi.useFakeTimers();
  expect(GRID_OVERSCAN_ROWS).toBe(2);
  expect(LIST_OVERSCAN_ROWS).toBe(2);

  // --- list: 120 rows, one folder (index 8) with two preview children ------
  const listItems = Array.from({ length: 120 }, (_, index) =>
    index === 8
      ? {
          ...image(index),
          kind: "folder" as const,
          category: "folder" as const,
          previewChildren: [
            { id: "preview-a", category: "image" as const, modifiedAt: null },
            { id: "preview-b", category: "image" as const, modifiedAt: null },
          ],
        }
      : image(index),
  );
  const list = makePort();
  const listView = render(
    <Harness items={listItems} viewMode="list" port={list.port} sessionId="thc-b03-list" />,
  );
  await act(async () => {});

  // scrollTop 0: visible rows 0..14 (floor(799/56)), window rows 0..16.
  expect(list.requests.length).toBe(1);
  expect(requestedIds(list.requests)).toEqual(
    new Set([...itemIds(0, 16).filter((id) => id !== "item-8"), "preview-a", "preview-b"]),
  );

  // scrollTop 1120: visible rows 20..34, window rows 18..36 (folder is away).
  const listScroll = screen.getByTestId("scroll");
  act(() => {
    listScroll.scrollTop = 56 * 20;
    fireEvent.scroll(listScroll);
  });
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {});
  expect(list.requests.length).toBe(2);
  expect(requestedIds(list.requests)).toEqual(new Set(itemIds(18, 36)));
  listView.unmount();

  // --- grid: 300 tiles, 3 columns ------------------------------------------
  const gridItems = Array.from({ length: 300 }, (_, index) => image(index));
  const grid = makePort();
  render(
    <Harness items={gridItems} viewMode="grid" port={grid.port} sessionId="thc-b03-grid" />,
  );
  await act(async () => {});

  // scrollTop 0: visible rows 0..3 (floor(799/212)), window rows 0..5.
  expect(grid.requests.length).toBe(1);
  expect(requestedIds(grid.requests)).toEqual(new Set(itemIds(0, 17)));

  // scrollTop 2120: visible rows 10..13, window rows 8..15 → tiles 24..47.
  const gridScroll = screen.getByTestId("scroll");
  act(() => {
    gridScroll.scrollTop = 212 * 10;
    fireEvent.scroll(gridScroll);
  });
  act(() => {
    vi.advanceTimersByTime(250);
  });
  await act(async () => {});
  expect(grid.requests.length).toBe(2);
  expect(requestedIds(grid.requests)).toEqual(new Set(itemIds(24, 47)));
});
