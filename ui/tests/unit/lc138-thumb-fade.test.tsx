import { fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";
import { FileRow } from "../../src/components/FileRow";
import { clearKeptThumbnailImages, isThumbnailImageKept, keepThumbnailImage } from "../../src/components/thumbnailImageKeeper";

const makeEntry = (id: string, kind: "file" | "folder" = "file"): CollectionEntry => ({
  id,
  name: id,
  kind,
  category: kind === "folder" ? "folder" : "image",
  sizeLabel: "1 KB",
  modifiedLabel: "today",
});

const common = { selected: false, starredLabel: "star", onSelect: vi.fn(), onOpen: vi.fn(), onArrowNav: vi.fn() };

const tiles = [
  {
    name: "FileCard",
    make: (url: string) => <FileCard {...common} entry={makeEntry("card")} metaText="1 KB" thumbnailUrl={url} />,
    selector: "img.mp-file-card-thumb-img",
  },
  {
    name: "FileRow",
    make: (url: string) => <FileRow {...common} entry={makeEntry("row")} thumbnailUrl={url} />,
    selector: "img.mp-file-row-thumb-img",
  },
  {
    name: "FolderPreviewTile",
    make: (url: string) => <FileCard {...common} entry={makeEntry("folder", "folder")} metaText="1 KB" previewThumbs={[{ id: "child", url }]} />,
    selector: "img.mp-folder-preview-tile",
  },
];

describe("LC-138 thumbnail fade", () => {
  beforeEach(() => {
    clearKeptThumbnailImages();
    vi.stubGlobal("Image", function FakeImage() {
      return document.createElement("img");
    });
  });

  afterEach(() => {
    clearKeptThumbnailImages();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("lc138_a_held_picture_does_not_fade", () => {
    for (const tile of tiles) {
      const url = `http://mypikpak-thumb.localhost/held-${tile.name}`;
      keepThumbnailImage(url);
      const { container } = render(tile.make(url));
      const img = container.querySelector(tile.selector) as HTMLImageElement;
      expect(img).not.toBeNull();
      expect(img.classList.contains("is-loaded")).toBe(true);
      expect(img.classList.contains("is-cached")).toBe(true);
      expect(img.classList.contains("mp-thumb-fade-in")).toBe(false);

      // A held picture that then fails to load still ends as failed and is dropped.
      fireEvent.error(img);
      expect(container.querySelector(tile.selector)).toBeNull();
      expect(isThumbnailImageKept(url)).toBe(false);
    }
  });

  it("lc138_the_fade_plays_once", () => {
    for (const tile of tiles) {
      const endUrl = `http://mypikpak-thumb.localhost/end-${tile.name}`;
      const first = render(tile.make(endUrl));
      const firstImg = first.container.querySelector(tile.selector) as HTMLImageElement;
      fireEvent.load(firstImg);
      expect(firstImg.classList.contains("mp-thumb-fade-in")).toBe(true);
      fireEvent.animationEnd(firstImg);
      expect(firstImg.classList.contains("mp-thumb-fade-in")).toBe(false);
      expect(firstImg.classList.contains("is-loaded")).toBe(true);
      expect(firstImg.classList.contains("is-cached")).toBe(true);
      first.unmount();

      const cancelUrl = `http://mypikpak-thumb.localhost/cancel-${tile.name}`;
      const second = render(tile.make(cancelUrl));
      const secondImg = second.container.querySelector(tile.selector) as HTMLImageElement;
      fireEvent.load(secondImg);
      expect(secondImg.classList.contains("mp-thumb-fade-in")).toBe(true);
      fireEvent(secondImg, new Event("animationcancel"));
      expect(secondImg.classList.contains("mp-thumb-fade-in")).toBe(false);
      expect(secondImg.classList.contains("is-loaded")).toBe(true);
      expect(secondImg.classList.contains("is-cached")).toBe(true);
      second.unmount();
    }
  });
});
