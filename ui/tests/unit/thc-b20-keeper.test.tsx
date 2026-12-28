import { fireEvent, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";
import { FileRow } from "../../src/components/FileRow";
import { Thumb } from "../../src/components/Thumb";
import {
  KEPT_THUMBNAIL_IMAGES,
  isThumbnailImageKept,
  keepThumbnailImage,
} from "../../src/components/thumbnailImageKeeper";
import { thumbnailUrlCache } from "../../src/components/thumbnailUrlCache";

/** The `src` holder of every `new Image()`; JSX `<img>` elements do not pass here. */
let created: HTMLImageElement[] = [];
const createdFor = (url: string) => created.filter((image) => image.getAttribute("src") === url).length;

beforeEach(() => {
  thumbnailUrlCache.reset();
  created = [];
  vi.stubGlobal("Image", function FakeImage() {
    const image = document.createElement("img");
    created.push(image);
    return image;
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const entry = (id: string, kind: "file" | "folder" = "file"): CollectionEntry => ({
  id,
  name: id,
  kind,
  category: kind === "folder" ? "folder" : "image",
  sizeLabel: "1 KB",
  modifiedLabel: "today",
});

const common = { selected: false, starredLabel: "star", onSelect: vi.fn(), onOpen: vi.fn(), onArrowNav: vi.fn() };
const card = (url: string) => <FileCard {...common} entry={entry("card")} metaText="1 KB" thumbnailUrl={url} />;
const row = (url: string) => <FileRow {...common} entry={entry("row")} thumbnailUrl={url} />;
const folder = (url: string) => (
  <FileCard {...common} entry={entry("folder", "folder")} metaText="1 KB" previewThumbs={[{ id: "child", url }]} />
);

const tiles = [
  { make: card, selector: "img.mp-file-card-thumb-img", url: "url://card" },
  { make: row, selector: "img.mp-file-row-thumb-img", url: "url://row" },
  { make: folder, selector: "img.mp-folder-preview-tile", url: "url://preview" },
];
const imageIn = (container: HTMLElement, selector: string) => container.querySelector(selector) as HTMLImageElement;

const completeAtMount = () => {
  vi.spyOn(HTMLImageElement.prototype, "complete", "get").mockReturnValue(true);
  vi.spyOn(HTMLImageElement.prototype, "naturalWidth", "get").mockReturnValue(64);
};

it("thc_b20_loaded_tile_is_kept_once", () => {
  for (const { make, selector, url } of tiles) {
    const first = render(make(url));
    fireEvent.load(imageIn(first.container, selector));
    expect(isThumbnailImageKept(url)).toBe(true);
    first.unmount();
    const second = render(make(url));
    fireEvent.load(imageIn(second.container, selector));
    expect(createdFor(url)).toBe(1);
    second.unmount();
  }
  completeAtMount();
  for (const { make, url } of tiles) {
    const cachedUrl = `${url}-complete`;
    render(make(cachedUrl));
    expect(isThumbnailImageKept(cachedUrl)).toBe(true);
    expect(createdFor(cachedUrl)).toBe(1);
  }
});

it("thc_b20_least_recently_shown_goes_first", () => {
  for (let index = 0; index < KEPT_THUMBNAIL_IMAGES; index++) keepThumbnailImage(`url://${index}`);
  expect(isThumbnailImageKept("url://0")).toBe(true);
  keepThumbnailImage("url://0");
  keepThumbnailImage("url://new");
  expect(isThumbnailImageKept("url://1")).toBe(false);
  expect(isThumbnailImageKept("url://0")).toBe(true);
  expect(isThumbnailImageKept("url://new")).toBe(true);
  const all = [...Array.from({ length: KEPT_THUMBNAIL_IMAGES }, (_, index) => `url://${index}`), "url://new"];
  expect(all.filter(isThumbnailImageKept)).toHaveLength(256);
  expect(created).toHaveLength(KEPT_THUMBNAIL_IMAGES + 1);
});

it("thc_b20_session_change_and_failed_address_drop", () => {
  thumbnailUrlCache.useSession("a");
  keepThumbnailImage("url://one");
  thumbnailUrlCache.useSession("a");
  expect(isThumbnailImageKept("url://one")).toBe(true);
  thumbnailUrlCache.useSession("b");
  expect(isThumbnailImageKept("url://one")).toBe(false);
  keepThumbnailImage("url://two");
  thumbnailUrlCache.reset();
  expect(isThumbnailImageKept("url://two")).toBe(false);

  for (const { make, selector, url } of tiles) {
    const { container } = render(make(url));
    const image = imageIn(container, selector);
    fireEvent.load(image);
    expect(isThumbnailImageKept(url)).toBe(true);
    fireEvent.error(image);
    expect(isThumbnailImageKept(url)).toBe(false);
  }
});

it("thc_b20_shared_thumb_never_keeps", () => {
  const loaded = render(<Thumb src="url://wallpaper" />);
  fireEvent.load(imageIn(loaded.container, "img"));
  completeAtMount();
  render(<Thumb src="url://cover" />);
  expect(isThumbnailImageKept("url://wallpaper")).toBe(false);
  expect(isThumbnailImageKept("url://cover")).toBe(false);
  expect(created).toHaveLength(0);
});

it("thc_b20_nothing_is_requested_before_a_load", () => {
  for (const { make, selector, url } of tiles) {
    const { container } = render(make(url));
    expect(imageIn(container, selector)).not.toBeNull();
    expect(isThumbnailImageKept(url)).toBe(false);
  }
  expect(created).toHaveLength(0);
});
