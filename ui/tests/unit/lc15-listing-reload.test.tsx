import { act, renderHook } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { useDirectoryListing } from "../../src/features/files/hooks/useDirectoryListing";
import { useFilesNavigation } from "../../src/features/files/hooks/useFilesNavigation";
import { toCollectionEntry, type DriveEntry, type DriveListInput, type DriveListOutput } from "../../src/features/files";

const a: DriveEntry = { id: "a", name: "A.jpg", kind: "file", category: "image", sizeBytes: 1, modifiedAt: null, starred: false };
const b = { ...a, id: "b", name: "B.jpg" };
const folder: DriveEntry = { ...a, id: "x", name: "X", kind: "folder", category: "folder" };

it("LC-15 restores the folder on back and keeps A+B and scroll during an in-place reload", async () => {
  const scroll = document.createElement("div");
  scroll.className = "mp-content-scroll";
  const pageRef = { current: scroll.appendChild(document.createElement("div")) };
  const tailRef = { current: null };
  const onSessionChanged = vi.fn();
  const root: DriveListOutput = { items: [folder, a, b], nextCursor: null };
  let reload = Promise.resolve(root);
  let revisionPort: ((input: DriveListInput) => Promise<DriveListOutput>) | undefined;
  const listDirectory = vi.fn((input: DriveListInput) =>
    input.parentId === "x" ? Promise.resolve({ items: [], nextCursor: null })
      : revisionPort ? revisionPort(input) : reload);
  const { result, rerender } = renderHook(({ contentRevision, rootResetSignal = 0 }: { contentRevision: number; rootResetSignal?: number }) => {
    const listing = useDirectoryListing({
      sessionId: "lc15", drivePort: { listDirectory }, canList: true, facet: null,
      rootResetSignal, contentRevision, pageRef, tailRef, onSessionChanged,
    });
    return { ...listing, ...useFilesNavigation({ ...listing, sessionId: "lc15", pageRef }) };
  }, { initialProps: { contentRevision: 0 } });

  await act(async () => {});
  scroll.scrollTop = 120;
  const single = { additive: false, range: false };
  act(() => result.current.handleSelectEntry(folder.id, single));
  await act(async () => result.current.handleOpenEntry(toCollectionEntry(folder, new Date(0))));
  await act(async () => result.current.handleNavigateCrumb(result.current.state.breadcrumbs[0]!));
  expect(result.current.state.selectedIds, "back restores X").toEqual(["x"]);
  expect(scroll.scrollTop, "back restores the previous position").toBe(120);

  act(() => {
    result.current.handleSelectEntry(a.id, single);
    result.current.handleSelectEntry(b.id, { ...single, additive: true });
  });
  scroll.scrollTop = 240;
  let settle!: (value: typeof root) => void;
  reload = new Promise((resolve) => { settle = resolve; });
  rerender({ contentRevision: 1 });
  expect(result.current.state.selectedIds, "selection while reload is pending").toEqual(["a", "b"]);
  expect(result.current.state.items).toEqual(root.items);
  expect(scroll.scrollTop).toBe(240);
  reload = Promise.resolve(root);
  await act(async () => settle(root));
  expect(result.current.state.selectedIds, "selection after reload settles").toEqual(["a", "b"]);
  expect(scroll.scrollTop).toBe(240);

  listDirectory.mockClear();
  revisionPort = async ({ cursor }) => {
    if (cursor) throw new Error("A partial remote head must not start a new cursor chain");
    return { items: [folder], nextCursor: "remote-next" };
  };
  await act(async () => rerender({ contentRevision: 2 }));
  expect(listDirectory.mock.calls.map(([input]) => [input.localOnly, input.cursor])).toEqual([[false, undefined]]);
  expect(result.current.state.items).toEqual([folder, a, b]);
  expect(result.current.state.selectedIds).toEqual(["a", "b"]);
  expect(scroll.scrollTop).toBe(240);

  await act(async () => result.current.changeQuery({ sortField: "name" }));
  expect(result.current.state.selectedIds).toEqual([]);
  expect(scroll.scrollTop, "LC-20 starts a new sort at the top").toBe(0);
});

it.each(["ready root re-click", "content revision"] as const)("LC-15 %s starts non-local and follows reconcile to the cloud-only row", async (trigger) => {
  const serverOnly = { ...a, id: "server-only", name: "Cloud only.jpg" };
  const listDirectory = vi.fn<(input: DriveListInput) => Promise<DriveListOutput>>()
    .mockResolvedValueOnce({ items: [a], nextCursor: null })
    .mockImplementation(async ({ cursor, localOnly }) => {
      if (localOnly) return { items: [a], nextCursor: null };
      if (cursor === "lr1:2:1") return { items: [a, serverOnly], nextCursor: null };
      return { items: [a], nextCursor: "lr1:2:1" };
    });
  const scroll = document.createElement("div");
  scroll.className = "mp-content-scroll";
  const pageRef = { current: scroll.appendChild(document.createElement("div")) };
  const tailRef = { current: null };
  const { result, rerender } = renderHook(({ signal }) => useDirectoryListing({
    sessionId: `lc15-${trigger}`, drivePort: { listDirectory }, canList: true, facet: null, pageRef, tailRef,
    rootResetSignal: trigger === "ready root re-click" ? signal : 0,
    contentRevision: trigger === "content revision" ? signal : 0, onSessionChanged: vi.fn(),
  }), { initialProps: { signal: 0 } });
  await act(async () => {});
  act(() => result.current.updateFiles((state) => ({ ...state, selectedIds: [a.id], selectionAnchorId: a.id })));
  scroll.scrollTop = 240;
  listDirectory.mockClear();

  await act(async () => rerender({ signal: 1 }));

  expect(listDirectory.mock.calls.map(([input]) => [input.localOnly, input.cursor])).toEqual([
    [false, undefined], [false, "lr1:2:1"],
  ]);
  expect(result.current.state.items).toEqual([a, serverOnly]);
  expect(result.current.state.selectedIds).toEqual([a.id]);
  expect(result.current.state.selectionAnchorId).toBe(a.id);
  expect(scroll.scrollTop).toBe(240);
});

