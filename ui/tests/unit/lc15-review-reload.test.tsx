import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { FilesPage, type DriveChangeEvent, type DriveEntry, type DriveFacet, type DrivePort } from "../../src/features/files";
import { useFilesNavigation } from "../../src/features/files/hooks/useFilesNavigation";
import { toCollectionEntry } from "../../src/features/files";
import { useDirectoryListing } from "../../src/features/files/hooks/useDirectoryListing";
import { deferred } from "./transfer-fixture";

const entry = (id: string): DriveEntry => ({ id, name: id, kind: "file", category: "image", sizeBytes: 1, modifiedAt: null, starred: true });
const a = entry("A"), b = entry("B"), c = entry("C"), d = entry("D"), x = entry("X");
const page = (items: DriveEntry[], nextCursor: string | null = null) => ({ items, nextCursor });

function listing(drivePort: DrivePort, sessionId: string, facet: DriveFacet | null = null) {
  const pageRef = { current: null };
  const tailRef = { current: null };
  const onSessionChanged = vi.fn();
  return renderHook(({ contentRevision }) => useDirectoryListing({
    drivePort, sessionId, facet, contentRevision, pageRef, tailRef, onSessionChanged, canList: true, rootResetSignal: 0,
  }), { initialProps: { contentRevision: 0 } });
}

it("F01 queues the drive change behind page one and its LR1 reconcile", async () => {
  const first = deferred<ReturnType<typeof page>>();
  const reconcile = deferred<ReturnType<typeof page>>();
  let receive!: (event: DriveChangeEvent) => void;
  const listDirectory = vi.fn<DrivePort["listDirectory"]>()
    .mockResolvedValueOnce(page([a])).mockReturnValueOnce(first.promise)
    .mockReturnValueOnce(reconcile.promise).mockResolvedValue(page([a, x]));
  const { result, rerender } = listing({
    listDirectory,
    subscribeChanges: (_, callback) => { receive = callback; return () => {}; },
  }, "f01");
  await act(async () => {});
  rerender({ contentRevision: 1 });
  act(() => receive({ accountScope: "account", parents: [null], facets: [] }));
  await act(async () => first.resolve(page([a], "lr1:1:1")));
  expect(listDirectory.mock.lastCall?.[0].cursor).toBe("lr1:1:1");
  expect(listDirectory).toHaveBeenCalledTimes(3);
  await act(async () => reconcile.resolve(page([a, x])));
  expect(listDirectory.mock.lastCall?.[0]).toMatchObject({ cursor: undefined, localOnly: true });
  expect(listDirectory).toHaveBeenCalledTimes(4);
  expect(result.current.state.items).toEqual([a, x]);
});

it.each([["recent", "r1:100:local:2:1"], ["starred", "s1:2:1"]] as const)(
  "F02 %s reload collects the fresh local cursor after the selected row crosses the head",
  async (facet, cursor) => {
    const tail = deferred<ReturnType<typeof page>>();
    const listFacet = vi.fn<NonNullable<DrivePort["listFacet"]>>()
      .mockResolvedValueOnce(page([a, b], "old-2")).mockResolvedValueOnce(page([c, d]))
      .mockResolvedValueOnce(page([x, a], cursor)).mockReturnValueOnce(tail.promise);
    const { result, rerender } = listing({ listFacet, listDirectory: vi.fn() }, `f02-${facet}`, facet);
    await act(async () => {});
    act(() => result.current.updateFiles((state) => ({ ...state, selectedIds: [b.id], selectionAnchorId: b.id })));
    await act(async () => rerender({ contentRevision: 1 }));
    expect(listFacet.mock.lastCall?.[0].cursor).toBe(cursor);
    expect(result.current.state.items.map((row) => row.id)).toEqual(["A", "B", "C", "D"]);
    await act(async () => tail.resolve(page([b, d])));
    expect(result.current.state.items.map((row) => row.id)).toEqual(["X", "A", "B", "D"]);
    expect(result.current.state.selectedIds).toEqual(["B"]);
    expect(result.current.state.selectionAnchorId).toBe("B");
  },
);

it("F04 a shifted remote head keeps the displaced selected row", async () => {
  const listDirectory = vi.fn<DrivePort["listDirectory"]>()
    .mockResolvedValueOnce(page([a, b], "old-2")).mockResolvedValueOnce(page([c, d]))
    .mockResolvedValueOnce(page([x, a], "new-2"));
  const { result, rerender } = listing({ listDirectory }, "f04");
  await act(async () => {});
  act(() => result.current.updateFiles((state) => ({ ...state, selectedIds: [b.id], selectionAnchorId: b.id })));
  await act(async () => rerender({ contentRevision: 1 }));
  expect(result.current.state.items.map((row) => row.id)).toEqual(["X", "A", "B", "C", "D"]);
  expect(result.current.state.selectedIds).toEqual(["B"]);
  expect(listDirectory).toHaveBeenCalledTimes(3);
});

it.each([true, false])("F05 重试 starts at page one after a failed sidebar re-click (empty: %s)", async (empty) => {
  const rows = empty ? [] : [a];
  const listDirectory = vi.fn<DrivePort["listDirectory"]>().mockResolvedValueOnce(page(rows))
    .mockRejectedValueOnce({ code: "network", retry: "manual", messageKey: "drive.network_error" })
    .mockResolvedValueOnce(page([x]));
  const props = { sessionId: `f05-${empty}`, drivePort: { listDirectory }, onSessionChanged: vi.fn() };
  const view = render(<FilesPage {...props} rootResetSignal={0} />);
  await act(async () => {});
  await act(async () => view.rerender(<FilesPage {...props} rootResetSignal={1} />));
  expect(screen.queryByRole("option", { name: /A/ }) !== null).toBe(!empty);
  fireEvent.click(screen.getByRole("button", { name: /^重试$/ }));
  expect(listDirectory).toHaveBeenCalledTimes(3);
  expect(listDirectory.mock.lastCall?.[0]).toMatchObject({ cursor: undefined, localOnly: false });
  expect(await screen.findByRole("option", { name: /X/ })).toBeVisible();
});


it("F10 fuller extraction breadcrumbs arriving during listing preserve the navigation restore", async () => {
  const folder = { ...a, id: "folder", kind: "folder" as const, category: "folder" as const };
  const incoming = deferred<ReturnType<typeof page>>();
  const listDirectory = vi.fn<DrivePort["listDirectory"]>()
    .mockResolvedValueOnce(page([folder])).mockResolvedValueOnce(page([a]))
    .mockResolvedValueOnce(page([folder])).mockReturnValueOnce(incoming.promise);
  const scroll = document.createElement("div");
  scroll.className = "mp-content-scroll";
  const pageRef = { current: scroll.appendChild(document.createElement("div")) };
  const tailRef = { current: null };
  const onSessionChanged = vi.fn();
  const { result, rerender } = renderHook(({ navigateRequest }: { navigateRequest: Parameters<typeof useFilesNavigation>[0]["navigateRequest"] }) => {
    const view = useDirectoryListing({
      drivePort: { listDirectory }, sessionId: "f10", facet: null, contentRevision: 0, pageRef, tailRef,
      onSessionChanged, canList: true, rootResetSignal: 0,
    });
    return { ...view, ...useFilesNavigation({ ...view, sessionId: "f10", pageRef, navigateRequest }) };
  }, { initialProps: { navigateRequest: null } as { navigateRequest: Parameters<typeof useFilesNavigation>[0]["navigateRequest"] } });
  await act(async () => {});
  await act(async () => result.current.handleOpenEntry(toCollectionEntry(folder, new Date(0))));
  act(() => result.current.handleSelectEntry(a.id, { additive: false, range: false }));
  scroll.scrollTop = 480;
  await act(async () => result.current.handleNavigateCrumb(result.current.state.breadcrumbs[0]!));
  const path = [{ id: null, name: "Root" }, { id: folder.id, name: "Extracted" }];
  rerender({ navigateRequest: { token: 1, path } });
  rerender({ navigateRequest: { token: 2, path: [path[0]!, { id: "parent", name: "Parent" }, path[1]!] } });
  await act(async () => incoming.resolve(page([a])));
  expect(result.current.state.breadcrumbs).toHaveLength(3);
  expect(result.current.state.selectedIds).toEqual(["A"]);
  expect(scroll.scrollTop).toBe(480);
});

it("F11 a new sort cancels the frames from a pending facet snapshot restore", async () => {
  const scroll = document.body.appendChild(document.createElement("div"));
  scroll.className = "mp-content-scroll";
  const pageRef = { current: scroll.appendChild(document.createElement("div")) };
  const tailRef = { current: null };
  const listFacet = vi.fn<NonNullable<DrivePort["listFacet"]>>().mockResolvedValue(page([a]));
  const frames: FrameRequestCallback[] = [];
  const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => frames.push(callback));
  try {
    const { result, rerender, unmount } = renderHook(({ contentRevision }) => useDirectoryListing({
      drivePort: { listFacet, listDirectory: vi.fn() }, facet: "starred", sessionId: "f11", contentRevision,
      pageRef, tailRef, onSessionChanged: vi.fn(), canList: true, rootResetSignal: 0,
    }), { initialProps: { contentRevision: 0 } });
    await act(async () => {});
    act(() => result.current.restoreFacetScroll(600));
    await act(async () => rerender({ contentRevision: 1 }));
    expect(scroll.scrollTop).toBe(600);
    await act(async () => result.current.changeQuery({ sortField: "name" }));
    act(() => frames.splice(0).forEach((callback) => callback(16)));
    expect(scroll.scrollTop).toBe(0);
    unmount();
  } finally {
    raf.mockRestore();
    scroll.remove();
  }
});

it.each(["wheel", "touchstart", "pointerdown", "keydown"] as const)(
  "LC-143 %s on the scroller cancels a pending scroll restore immediately",
  async (eventType) => {
    const scroll = document.body.appendChild(document.createElement("div"));
    scroll.className = "mp-content-scroll";
    const pageRef = { current: scroll.appendChild(document.createElement("div")) };
    const option = document.createElement("div");
    option.setAttribute("role", "option");
    pageRef.current.appendChild(option);
    const tailRef = { current: null };
    const listFacet = vi.fn<NonNullable<DrivePort["listFacet"]>>().mockResolvedValue(page([a]));
    const frames: FrameRequestCallback[] = [];
    const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => frames.push(callback));
    try {
      const { result, rerender, unmount } = renderHook(({ contentRevision }) => useDirectoryListing({
        drivePort: { listFacet, listDirectory: vi.fn() }, facet: "starred", sessionId: `lc143-${eventType}`, contentRevision,
        pageRef, tailRef, onSessionChanged: vi.fn(), canList: true, rootResetSignal: 0,
      }), { initialProps: { contentRevision: 0 } });
      await act(async () => {});
      act(() => result.current.restoreFacetScroll(480));
      await act(async () => rerender({ contentRevision: 1 }));
      expect(scroll.scrollTop).toBe(480);
      scroll.scrollTop = 120;
      act(() => { scroll.dispatchEvent(new Event(eventType, { bubbles: true })); });
      act(() => frames.splice(0).forEach((callback) => callback(16)));
      expect(scroll.scrollTop).toBe(120);
      unmount();
    } finally {
      raf.mockRestore();
      scroll.remove();
    }
  },
);

it("LC-143 a pending scroll restore ends after more than 5 frames once a row is painted and stops at 30 frames per request", async () => {
  const scroll = document.body.appendChild(document.createElement("div"));
  scroll.className = "mp-content-scroll";
  const pageRef = { current: scroll.appendChild(document.createElement("div")) };
  const option = document.createElement("div");
  option.setAttribute("role", "option");
  pageRef.current.appendChild(option);
  const tailRef = { current: null };
  const listFacet = vi.fn<NonNullable<DrivePort["listFacet"]>>().mockResolvedValue(page([a]));
  const frames: FrameRequestCallback[] = [];
  const raf = vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => frames.push(callback));
  try {
    const { result, rerender, unmount } = renderHook(({ contentRevision }) => useDirectoryListing({
      drivePort: { listFacet, listDirectory: vi.fn() }, facet: "recent", sessionId: "lc143-settle", contentRevision,
      pageRef, tailRef, onSessionChanged: vi.fn(), canList: true, rootResetSignal: 0,
    }), { initialProps: { contentRevision: 0 } });
    await act(async () => {});
    act(() => result.current.restoreFacetScroll(400));
    await act(async () => rerender({ contentRevision: 1 }));
    for (let i = 0; i < 6 && frames.length > 0; i += 1) {
      act(() => frames.splice(0).forEach((callback) => callback(16 * (i + 1))));
    }
    expect(frames).toHaveLength(0);
    // Moving the scroll after it settled must not be pulled back on a later rerender.
    scroll.scrollTop = 900;
    await act(async () => rerender({ contentRevision: 2 }));
    expect(scroll.scrollTop).toBe(900);
    unmount();
  } finally {
    raf.mockRestore();
    scroll.remove();
  }
});
