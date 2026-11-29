import { act, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveChangeEvent, type DriveEntry, type DrivePort } from "../../src/features/files";
import { clearFacetSnapshots, peekFacetSnapshot } from "../../src/features/files/state/facetSnapshots";

const entry = (id: string, starred = false): DriveEntry => ({
  id, name: id, kind: "file", category: "video", sizeBytes: 1, modifiedAt: "2026-11-20T10:00:00Z", starred,
});

/** jsdom has no layout, so scrollTop becomes a plain accessor the app can read and write. */
function mockScroller() {
  const scroll = document.querySelector<HTMLElement>('[data-testid="content-scroll"]')!;
  const box = { value: 0 };
  Object.defineProperty(scroll, "scrollTop", { configurable: true, get: () => box.value, set: (next: number) => { box.value = next; } });
  return box;
}

function page(sessionId: string, drivePort: DrivePort, facet: "recent" | "starred") {
  return (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <FilesPage sessionId={sessionId} drivePort={drivePort} rootResetSignal={0} facet={facet} onSessionChanged={vi.fn()} />
    </div>
  );
}

describe("BRW-B15 facet snapshot re-entry", () => {
  it("re-entering a facet paints the snapshot with no loading state, then revalidates", async () => {
    clearFacetSnapshots();
    const rows: Record<string, DriveEntry[]> = {
      recent: [entry("海边日记.mp4"), entry("拍摄清单.pdf")],
      starred: [entry("老照片.jpg", true)],
    };
    const listFacet = vi.fn(async (input: { facet: string }) => ({ items: [...(rows[input.facet] ?? [])], nextCursor: null }));
    const drivePort: DrivePort = { listDirectory: vi.fn(), listFacet };
    const view = render(page("s1", drivePort, "recent"));
    const scroll = mockScroller();
    await screen.findByText("海边日记.mp4");
    scroll.value = 320;
    act(() => document.querySelector<HTMLElement>('[data-testid="content-scroll"]')!.dispatchEvent(new Event("scroll")));

    view.rerender(page("s1", drivePort, "starred"));
    await screen.findByText("老照片.jpg");

    view.rerender(page("s1", drivePort, "recent"));

    // Painted from the snapshot in the same commit: rows visible, no loading placeholder,
    // and the leaving facet's scroll position is back.
    expect(screen.getByText("海边日记.mp4")).toBeInTheDocument();
    expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
    expect(document.querySelector<HTMLElement>('[data-testid="content-scroll"]')!.scrollTop).toBe(320);
    // One silent revalidation runs for the re-entered facet.
    expect(listFacet.mock.calls.filter((call) => call[0].facet === "recent")).toHaveLength(2);
  });

  it("a drive change event for another facet updates that facet's stored snapshot", async () => {
    clearFacetSnapshots();
    let receive!: (event: DriveChangeEvent) => void;
    const rows: Record<string, DriveEntry[]> = {
      recent: [entry("海边日记.mp4")],
      starred: [entry("老照片.jpg", true)],
    };
    const listFacet = vi.fn(async (input: { facet: string; localOnly?: boolean }) => ({
      items: input.localOnly && input.facet === "starred" ? [entry("新星标.jpg", true)] : [...(rows[input.facet] ?? [])],
      nextCursor: null,
    }));
    const drivePort: DrivePort = {
      listDirectory: vi.fn(),
      listFacet,
      subscribeChanges: (_input, onEvent) => { receive = onEvent; return () => undefined; },
    };
    const view = render(page("s1", drivePort, "starred"));
    await screen.findByText("老照片.jpg");
    view.rerender(page("s1", drivePort, "recent"));
    await screen.findByText("海边日记.mp4");
    expect(peekFacetSnapshot("s1", "starred")?.state.items.map((item) => item.id)).toEqual(["老照片.jpg"]);

    act(() => receive({ accountScope: "account", parents: [], facets: ["starred"] }));
    await waitFor(() => expect(peekFacetSnapshot("s1", "starred")?.state.items.map((item) => item.id)).toEqual(["新星标.jpg"]));
    // Another facet's event never forces the open facet to re-read.
    expect(listFacet.mock.calls.filter((call) => call[0].facet === "recent" && call[0].localOnly)).toHaveLength(0);
  });
});
