import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { clearFacetSnapshots } from "../../src/features/files/state/facetSnapshots";

const entry = (id: string, name: string, starred = false): DriveEntry => ({
  id, name, kind: "file", category: "video", sizeBytes: 1,
  modifiedAt: "2026-12-01T10:00:00Z", starred,
});

function page(sessionId: string, drivePort: DrivePort, facet: "recent" | "starred" | null) {
  return (
    <div className="mp-content-scroll" data-testid="content-scroll">
      <FilesPage
        sessionId={sessionId}
        drivePort={drivePort}
        rootResetSignal={0}
        facet={facet}
        onSessionChanged={vi.fn()}
      />
    </div>
  );
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

function mockScroller() {
  const scroll = document.querySelector<HTMLElement>('[data-testid="content-scroll"]')!;
  const box = { value: 0 };
  Object.defineProperty(scroll, "scrollTop", {
    configurable: true,
    get: () => box.value,
    set: (next: number) => { box.value = next; },
  });
  return box;
}

describe("STU-B01 persisted facet first page", () => {
  it("cold-start entry paints the persisted page with no loading state, then reconciles in place", async () => {
    clearFacetSnapshots();
    const persisted = [entry("p1", "最近持久化.mp4"), entry("p2", "持久化文档.pdf")];
    const readFacetSnapshot = vi.fn(async ({ facet }: { facet: string }) => ({
      items: facet === "recent" ? persisted : [],
      nextCursor: null,
    }));
    const revalidation = deferred<{ items: DriveEntry[]; nextCursor: null }>();
    const listFacet = vi.fn(({ facet }: { facet: string }) =>
      facet === "recent"
        ? revalidation.promise
        : Promise.resolve({ items: [], nextCursor: null }));
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: [entry("root", "根目录.mp4")], nextCursor: null })),
      listFacet,
      readFacetSnapshot,
    };

    const view = render(page("s1", drivePort, null));
    await screen.findByText("根目录.mp4");
    // The persisted pages are loaded at app start, before the user enters the facet.
    await waitFor(() => expect(readFacetSnapshot).toHaveBeenCalledTimes(2));
    expect(readFacetSnapshot).toHaveBeenCalledWith(expect.objectContaining({
      facet: "recent", expectedSessionId: "s1", filterCategory: "all",
    }));

    const scroll = mockScroller();
    view.rerender(page("s1", drivePort, "recent"));

    // Painted from the persisted snapshot in the same commit: rows, no spinner.
    expect(screen.getByText("最近持久化.mp4")).toBeInTheDocument();
    expect(screen.queryByText("正在读取目录")).not.toBeInTheDocument();
    await waitFor(() => expect(listFacet).toHaveBeenCalledWith(
      expect.objectContaining({ facet: "recent", expectedSessionId: "s1", cursor: undefined }),
    ));

    fireEvent.click(screen.getByRole("option", { name: /最近持久化/ }));
    expect(screen.getByRole("option", { name: /最近持久化/ })).toHaveAttribute("aria-selected", "true");
    scroll.value = 240;

    // The silent revalidation patches in place: survivor keeps its selection,
    // scroll is untouched, removed and added rows reconcile.
    await act(async () => {
      revalidation.resolve({
        items: [entry("p1", "最近持久化.mp4"), entry("p3", "新加入.mp4")],
        nextCursor: null,
      });
    });
    await screen.findByText("新加入.mp4");
    await waitFor(() => expect(screen.queryByText("持久化文档.pdf")).not.toBeInTheDocument());
    expect(screen.getByRole("option", { name: /最近持久化/ })).toHaveAttribute("aria-selected", "true");
    expect(document.querySelector<HTMLElement>('[data-testid="content-scroll"]')!.scrollTop).toBe(240);
  });

  it("a failed revalidation keeps the snapshot and shows no error UI", async () => {
    clearFacetSnapshots();
    const readFacetSnapshot = vi.fn(async ({ facet }: { facet: string }) => ({
      items: facet === "starred" ? [entry("s1", "持久化星标.jpg", true)] : [],
      nextCursor: null,
    }));
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
      listFacet: vi.fn(async () => { throw { code: "network_failed", messageKey: "drive.network_failed", retry: "manual" }; }),
      readFacetSnapshot,
    };

    const view = render(page("s1", drivePort, null));
    await waitFor(() => expect(readFacetSnapshot).toHaveBeenCalledTimes(2));
    view.rerender(page("s1", drivePort, "starred"));

    expect(screen.getByText("持久化星标.jpg")).toBeInTheDocument();
    await waitFor(() => expect(drivePort.listFacet).toHaveBeenCalled());
    expect(screen.getByText("持久化星标.jpg")).toBeInTheDocument();
    expect(screen.queryByText("暂时无法读取此目录")).not.toBeInTheDocument();
  });

  it("a snapshot never paints for another account", async () => {
    clearFacetSnapshots();
    const readFacetSnapshot = vi.fn(async ({ facet, expectedSessionId }: { facet: string; expectedSessionId: string }) => ({
      items: facet === "recent" && expectedSessionId === "s1" ? [entry("s1-only", "一号账号专属.mp4")] : [],
      nextCursor: null,
    }));
    const drivePort: DrivePort = {
      listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
      listFacet: vi.fn(async () => ({ items: [entry("s2-row", "二号账号.mp4")], nextCursor: null })),
      readFacetSnapshot,
    };

    const view = render(page("s1", drivePort, null));
    await waitFor(() => expect(readFacetSnapshot).toHaveBeenCalledTimes(2));
    view.rerender(page("s2", drivePort, "recent"));

    // The previous session's snapshot is dropped; only the new account's
    // revalidated rows can paint.
    expect(screen.queryByText("一号账号专属.mp4")).not.toBeInTheDocument();
    await screen.findByText("二号账号.mp4");
  });
});