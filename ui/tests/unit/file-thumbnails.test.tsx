import { render, screen, fireEvent } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";
import { FileRow } from "../../src/components/FileRow";
import { FileList } from "../../src/components/FileList";
import { parseDriveListOutput } from "../../src/features/files/state/reducer";
import { toCollectionEntry } from "../../src/features/files/format";

const labels = {
  collectionAriaLabel: "文件列表",
  colName: "名称",
  colSize: "大小",
  colModified: "修改时间",
  folderKindLabel: "文件夹",
  starredLabel: "已星标",
};

const imageEntry: CollectionEntry = {
  id: "img-1",
  name: "photo.jpg",
  kind: "file",
  category: "image",
  sizeLabel: "1.2 MB",
  modifiedLabel: "2026/11/27",
  modifiedAt: "2026-11-27T10:00:00Z",
};

const folderWithPreviews: CollectionEntry = {
  id: "folder-1",
  name: "Photos",
  kind: "folder",
  category: "folder",
  sizeLabel: "—",
  modifiedLabel: "2026/11/27",
  previewChildren: [
    { id: "c1", category: "image", modifiedAt: "2026-11-27T10:00:00Z" },
    { id: "c2", category: "video", modifiedAt: "2026-11-27T10:01:00Z" },
    { id: "c3", category: "image", modifiedAt: "2026-11-27T10:02:00Z" },
  ],
};

describe("Thumbnails & folder previews", () => {
  it("renders thumbnail in grid card with fade-in class on load and falls back to icon on error", () => {
    const { container } = render(
      <FileCard
        entry={imageEntry}
        selected={false}
        metaText="1.2 MB"
        starredLabel="已星标"
        thumbnailUrl="http://mypikpak-thumb.localhost/abc"
        onSelect={vi.fn()}
        onOpen={vi.fn()}
        onArrowNav={vi.fn()}
      />,
    );
    const img = container.querySelector("img.mp-file-card-thumb-img") as HTMLImageElement;
    expect(img).toBeTruthy();
    expect(img.classList.contains("is-loaded")).toBe(false);
    fireEvent.load(img);
    expect(img.classList.contains("is-loaded")).toBe(true);

    // Error falls back to type icon (unmounts img).
    fireEvent.error(img);
    expect(container.querySelector("img.mp-file-card-thumb-img")).toBeNull();
    expect(container.querySelector("svg")).toBeTruthy();
  });

  it("renders thumbnail in list row leading tile and falls back on error", () => {
    const { container } = render(
      <FileRow
        entry={imageEntry}
        selected={false}
        starredLabel="已星标"
        thumbnailUrl="http://mypikpak-thumb.localhost/abc"
        onSelect={vi.fn()}
        onOpen={vi.fn()}
        onArrowNav={vi.fn()}
      />,
    );
    const img = container.querySelector("img.mp-file-row-thumb-img") as HTMLImageElement;
    expect(img).toBeTruthy();
    fireEvent.load(img);
    expect(img.classList.contains("is-loaded")).toBe(true);
    fireEvent.error(img);
    expect(container.querySelector("img.mp-file-row-thumb-img")).toBeNull();
  });

  it("renders up to 3 preview tiles for folders from local previewChildren", () => {
    const urls = new Map<string, string>([
      ["c1", "http://mypikpak-thumb.localhost/1"],
      ["c2", "http://mypikpak-thumb.localhost/2"],
      ["c3", "http://mypikpak-thumb.localhost/3"],
    ]);
    render(
      <FileList
        items={[folderWithPreviews]}
        selectedIds={[]}
        viewMode="grid"
        labels={labels}
        thumbnailUrls={urls}
        onSelect={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    const tiles = screen.getByTestId("folder-preview-tiles").querySelectorAll("img.mp-folder-preview-tile");
    expect(tiles).toHaveLength(3);
  });

  it("requests thumbnails only for visible items", () => {
    const onVisible = vi.fn();
    const items: CollectionEntry[] = Array.from({ length: 40 }, (_, i) => ({
      ...imageEntry,
      id: `img-${i}`,
      name: `photo-${i}.jpg`,
    }));
    render(
      <FileList
        items={items}
        selectedIds={[]}
        viewMode="grid"
        labels={labels}
        onVisibleEntriesChange={onVisible}
        onSelect={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    expect(onVisible).toHaveBeenCalled();
    const lastBatch = onVisible.mock.calls.at(-1)?.[0] as readonly CollectionEntry[];
    expect(lastBatch.length).toBeLessThan(items.length);
  });

  it("preserves and validates previewChildren through parseDriveListOutput and toCollectionEntry (U1)", () => {
    const parsed = parseDriveListOutput({
      items: [
        {
          id: "folder-live",
          name: "相册",
          kind: "folder",
          category: "folder",
          sizeBytes: null,
          modifiedAt: "2026-11-28T00:00:00Z",
          starred: false,
          previewChildren: [
            { id: "p1", category: "image", modifiedAt: "2026-11-28T00:01:00Z" },
            { id: " ", category: "image", modifiedAt: null },
            { id: "p2", category: "video", modifiedAt: null },
            { id: "p3", category: "invalid-cat", modifiedAt: null },
            { id: "p4", category: "doc", modifiedAt: 123 },
            { id: "p5", category: "image" },
            { id: "p6", category: "image", modifiedAt: null },
          ],
        },
      ],
      nextCursor: null,
    });
    expect(parsed).not.toBeNull();
    expect(parsed!.items[0]!.previewChildren).toEqual([
      { id: "p1", category: "image", modifiedAt: "2026-11-28T00:01:00Z" },
      { id: "p2", category: "video", modifiedAt: null },
      { id: "p5", category: "image", modifiedAt: null },
    ]);

    const collectionEntry = toCollectionEntry(parsed!.items[0]!, new Date("2026-11-28T01:00:00Z"));
    const urls = new Map<string, string>([
      ["p1", "http://mypikpak-thumb.localhost/p1"],
      ["p2", "http://mypikpak-thumb.localhost/p2"],
      ["p5", "http://mypikpak-thumb.localhost/p5"],
    ]);
    render(
      <FileList
        items={[collectionEntry]}
        selectedIds={[]}
        viewMode="grid"
        labels={labels}
        thumbnailUrls={urls}
        onSelect={vi.fn()}
        onOpen={vi.fn()}
      />,
    );
    const tiles = screen.getByTestId("folder-preview-tiles").querySelectorAll("img.mp-folder-preview-tile");
    expect(tiles).toHaveLength(3);
  });
});
