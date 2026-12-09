// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Filmstrip } from "../../src/features/viewer/components/Filmstrip";
import {
  FILMSTRIP_BUFFER,
  FilmstripThumbnailCache,
  PREFETCH_RADIUS,
  computeFilmstripWindow,
  computePrefetchIndices,
  type FilmItem,
  type PlaybackPort,
} from "../../src/features/viewer";

afterEach(cleanup);

describe("FilmstripThumbnailCache and windowing", () => {
  it("evicts LRU entries by max items and max bytes while protecting current item and reporting entryId", () => {
    const evicted: { url: string; entryId: string }[] = [];
    const cache = new FilmstripThumbnailCache(3, 1000, (url, entryId) =>
      evicted.push({ url, entryId }),
    );
    const protectedIds = new Set(["a"]);

    cache.set("a", "blob:a", 300, protectedIds);
    cache.set("b", "blob:b", 300, protectedIds);
    cache.set("c", "blob:c", 300, protectedIds);
    expect(cache.size).toBe(3);

    cache.get("b");
    cache.set("d", "blob:d", 300, protectedIds);
    expect(cache.size).toBe(3);
    expect(cache.has("a")).toBe(true);
    expect(cache.has("c")).toBe(false);
    expect(evicted).toContainEqual({ url: "blob:c", entryId: "c" });

    cache.set("e", "blob:e", 600, protectedIds);
    expect(cache.bytes).toBeLessThanOrEqual(1000);
    expect(cache.has("a")).toBe(true);
  });

  it("computes bounded window and prefetch radius = 2", () => {
    expect(FILMSTRIP_BUFFER).toBe(4);
    expect(PREFETCH_RADIUS).toBe(2);
    expect(computeFilmstripWindow(30, 0, 10)).toEqual({ start: 0, end: 13 });
    expect(computeFilmstripWindow(30, 1, 10)).toEqual({ start: 6, end: 23 });
    expect(computePrefetchIndices(5, 20)).toEqual([6, 4, 7, 3]);
    expect(computePrefetchIndices(0, 20)).toEqual([1, 2]);
  });

  it("requests thumbnails immediately when the filmstrip mounts", async () => {
    const items: FilmItem[] = [{ entryId: "item-0", name: "img.jpg", category: "image" }];
    const port = {
      readThumbnail: vi.fn(async () => ({ blobUrl: "blob:item-0", byteSize: 42 })),
      release: vi.fn(),
    } as unknown as PlaybackPort;
    const props = {
      items,
      currentIndex: 0,
      sessionId: "s-1",
      sessionKey: { playbackId: "pb-1", windowId: "viewer", generation: 1 },
      port,
      collapsed: false,
      onToggleCollapse: () => undefined,
    };
    render(<Filmstrip {...props} />);
    await waitFor(() => expect(port.readThumbnail).toHaveBeenCalledTimes(1));
  });

  it("selects entry on click, never requests outside window, and ignores late gen-1 results", async () => {
    const items: FilmItem[] = Array.from({ length: 30 }, (_, idx) => ({
      entryId: `item-${idx}`,
      name: `img-${idx}.jpg`,
      category: "image",
    }));

    const requested: string[] = [];
    const released: string[] = [];
    let resolveLate!: (v: { blobUrl: string; byteSize?: number }) => void;

    const port = {
      readThumbnail: vi.fn(({ entryId, key }) => {
        requested.push(entryId);
        if (key.generation === 1 && entryId === "item-0") {
          return new Promise<{ blobUrl: string; byteSize?: number }>((resolve) => {
            resolveLate = resolve;
          });
        }
        return Promise.resolve({ blobUrl: `blob:${key.generation}:${entryId}`, byteSize: 512 });
      }),
      release: vi.fn((url: string) => released.push(url)),
    } as unknown as PlaybackPort;

    const onSelectEntry = vi.fn();
    const { rerender, container } = render(
      <Filmstrip
        items={items}
        currentIndex={0}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
        onSelectEntry={onSelectEntry}
      />,
    );

    await waitFor(() => {
      expect(requested.length).toBeGreaterThan(0);
    });
    expect(requested).not.toContain("item-25");
    // UI-R58-B2: the strip now renders the buffered window (computeFilmstripWindow(30,0,10) = 0..13)
    // so it can scroll horizontally, instead of one page-group.
    expect(container.querySelectorAll(".mp-viewer-thumb-btn").length).toBe(14);

    fireEvent.click(screen.getByRole("listitem", { name: "img-3.jpg" }));
    expect(onSelectEntry).toHaveBeenCalledWith("item-3");

    rerender(
      <Filmstrip
        items={items}
        currentIndex={1}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 2 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
        onSelectEntry={onSelectEntry}
      />,
    );

    resolveLate({ blobUrl: "blob:stale-gen-1", byteSize: 512 });
    await waitFor(() => {
      expect(released).toContain("blob:stale-gen-1");
    });
  });

  it("MU-21: group change while requests are pending clears cancelled in-flight markers so all visible thumbnails load", async () => {
    const items: FilmItem[] = Array.from({ length: 16 }, (_, idx) => ({
      entryId: `item-${idx}`,
      name: `img-${idx}.jpg`,
      category: "image",
    }));

    const callCounts = new Map<string, number>();
    const pendingResolvers: Array<() => void> = [];
    let deferFirstWave = true;

    const port = {
      readThumbnail: vi.fn(({ entryId }) => {
        const count = (callCounts.get(entryId) ?? 0) + 1;
        callCounts.set(entryId, count);
        if (deferFirstWave) {
          return new Promise<{ blobUrl: string; byteSize?: number }>((resolve) => {
            pendingResolvers.push(() => resolve({ blobUrl: `blob:1:${entryId}`, byteSize: 256 }));
          });
        }
        return Promise.resolve({ blobUrl: `blob:2:${entryId}`, byteSize: 256 });
      }),
      release: vi.fn(),
    } as unknown as PlaybackPort;

    const { rerender } = render(
      <Filmstrip
        items={items}
        currentIndex={0}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
      />,
    );

    await waitFor(() => expect(callCounts.size).toBeGreaterThan(0));
    deferFirstWave = false;
    rerender(
      <Filmstrip
        items={items}
        currentIndex={10}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
      />,
    );

    await waitFor(() => {
      const imgs = document.querySelectorAll(".mp-viewer-thumb-img");
      // UI-R58-B2: the whole windowed range (group 1 = items 6..15) is rendered and settles to images.
      expect(imgs.length).toBe(10); // items 6..15
    });

    // Resolve old wave and verify every entry was requested at most 3 times (wave 1 + currentIndex rerender + settled group).
    for (const r of pendingResolvers) r();
    for (const count of callCounts.values()) {
      expect(count).toBeLessThanOrEqual(3);
    }
  });

  it("UI-R58-B2: a click selects a thumbnail, a >4px drag suppresses selection (drag-to-scroll)", async () => {
    const items: FilmItem[] = Array.from({ length: 8 }, (_, idx) => ({
      entryId: `item-${idx}`,
      name: `img-${idx}.jpg`,
      category: "image",
    }));
    const port = {
      readThumbnail: vi.fn(async ({ entryId }: { entryId: string }) => ({ blobUrl: `blob:${entryId}`, byteSize: 256 })),
      release: vi.fn(),
    } as unknown as PlaybackPort;
    const onSelectEntry = vi.fn();

    const { getByRole } = render(
      <Filmstrip
        items={items}
        currentIndex={0}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
        onSelectEntry={onSelectEntry}
      />,
    );

    const thumb = getByRole("listitem", { name: "img-0.jpg" });

    // A plain click selects.
    fireEvent.click(thumb);
    expect(onSelectEntry).toHaveBeenCalledWith("item-0");

    // A 20px drag past the threshold scrolls instead of selecting.
    onSelectEntry.mockClear();
    fireEvent.pointerDown(thumb, { button: 0, pointerId: 1, clientX: 100 });
    fireEvent.pointerMove(thumb, { pointerId: 1, clientX: 120 });
    fireEvent.pointerUp(thumb, { pointerId: 1 });
    fireEvent.click(thumb);
    expect(onSelectEntry).not.toHaveBeenCalled();

    // A 2px move stays under the 4px threshold and still selects.
    fireEvent.pointerDown(thumb, { button: 0, pointerId: 2, clientX: 100 });
    fireEvent.pointerMove(thumb, { pointerId: 2, clientX: 102 });
    fireEvent.pointerUp(thumb, { pointerId: 2 });
    fireEvent.click(thumb);
    expect(onSelectEntry).toHaveBeenCalledWith("item-0");
  });

  it("UI-R72: group arrows page the thumbnail window and disable at the ends", async () => {
    const items: FilmItem[] = Array.from({ length: 30 }, (_, idx) => ({
      entryId: `item-${idx}`,
      name: `img-${idx}.jpg`,
      category: "image",
    }));
    const port = {
      readThumbnail: vi.fn(async ({ entryId }: { entryId: string }) => ({ blobUrl: `blob:${entryId}`, byteSize: 256 })),
      release: vi.fn(),
    } as unknown as PlaybackPort;

    render(
      <Filmstrip
        items={items}
        currentIndex={0}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
      />,
    );

    const prev = screen.getByRole("button", { name: "上一组" });
    const next = screen.getByRole("button", { name: "下一组" });
    expect(prev).toBeDisabled();
    expect(next).not.toBeDisabled();
    expect(screen.getByRole("listitem", { name: "img-0.jpg" })).toBeTruthy();

    fireEvent.click(next);
    await waitFor(() => expect(screen.getByRole("listitem", { name: "img-20.jpg" })).toBeTruthy());
    expect(prev).not.toBeDisabled();

    fireEvent.click(next);
    await waitFor(() => expect(next).toBeDisabled());

    fireEvent.click(prev);
    await waitFor(() => expect(next).not.toBeDisabled());
  });

  it("UI-R72: a single group hides the arrows", () => {
    const items: FilmItem[] = Array.from({ length: 4 }, (_, idx) => ({
      entryId: `item-${idx}`,
      name: `img-${idx}.jpg`,
      category: "image",
    }));
    const port = {
      readThumbnail: vi.fn(async ({ entryId }: { entryId: string }) => ({ blobUrl: `blob:${entryId}`, byteSize: 256 })),
      release: vi.fn(),
    } as unknown as PlaybackPort;
    render(
      <Filmstrip
        items={items}
        currentIndex={0}
        sessionId="s-1"
        sessionKey={{ playbackId: "pb-1", windowId: "viewer", generation: 1 }}
        port={port}
        collapsed={false}
        onToggleCollapse={() => undefined}
      />,
    );
    expect(screen.queryByRole("button", { name: "上一组" })).toBeNull();
    expect(screen.queryByRole("button", { name: "下一组" })).toBeNull();
  });
});
