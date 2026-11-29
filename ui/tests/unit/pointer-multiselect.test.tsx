import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  beginDirectoryNavigation,
  createInitialFilesState,
  FilesPage,
  selectFilesEntry,
  settleFilesRequest,
  type DriveEntry,
  type DrivePort,
} from "../../src/features/files";

const entry = (id: string): DriveEntry => ({
  id, name: id, kind: "file", category: "doc", sizeBytes: 1, modifiedAt: "2026-11-20T10:00:00Z", starred: false,
});

function setup() {
  const drivePort: DrivePort = {
    listDirectory: vi.fn(async () => ({ items: [entry("a.txt"), entry("b.txt"), entry("c.txt")], nextCursor: null })),
  };
  render(<FilesPage sessionId="s1" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} />);
  return drivePort;
}

const selected = () => screen.getAllByRole("option").filter((node) => node.getAttribute("aria-selected") === "true").map((node) => node.textContent);

describe("BRW-B14 pointer multi-select on the real component tree", () => {
  it("ctrl+click accumulates on cards, shift+click ranges, and the list view behaves the same", async () => {
    setup();
    await screen.findByText("b.txt");
    const list = within(screen.getByRole("listbox", { name: "文件与文件夹列表" }));

    fireEvent.click(list.getByRole("option", { name: /a\.txt/ }));
    fireEvent.click(list.getByRole("option", { name: /c\.txt/ }), { ctrlKey: true });
    expect(selected()).toEqual(expect.arrayContaining([expect.stringContaining("a.txt"), expect.stringContaining("c.txt")]));

    // Shift from the anchor (c) back to a covers the whole display order.
    fireEvent.click(list.getByRole("option", { name: /a\.txt/ }), { shiftKey: true });
    expect(selected()).toHaveLength(3);
    // No native text selection is left behind by the shift drag.
    expect(window.getSelection()?.toString()).toBe("");
    // A range click never opens the item.
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("ctrl+click and shift+click work on rows after switching to the list view", async () => {
    setup();
    await screen.findByText("b.txt");
    fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
    const rows = within(screen.getByRole("listbox", { name: "文件与文件夹列表" }));

    fireEvent.click(rows.getByRole("option", { name: /a\.txt/ }));
    fireEvent.click(rows.getByRole("option", { name: /c\.txt/ }), { ctrlKey: true });
    expect(selected()).toHaveLength(2);
    fireEvent.click(rows.getByRole("option", { name: /b\.txt/ }), { shiftKey: true });
    expect(selected()).toHaveLength(2);
    fireEvent.click(rows.getByRole("option", { name: /a\.txt/ }), { shiftKey: true });
    expect(selected()).toHaveLength(3);
    expect(window.getSelection()?.toString()).toBe("");
  });
});

describe("BRW-B14 reducer range and anchor semantics", () => {
  const rangeEntries: DriveEntry[] = [
    { id: "dir-a", name: "目录A", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: "2026-11-22T10:00:00Z" },
    { id: "dir-b", name: "目录B", kind: "folder", category: "folder", sizeBytes: null, starred: false, modifiedAt: null },
    { id: "file-null-meta", name: "未知属性.bin", kind: "file", category: "other", sizeBytes: null, starred: false, modifiedAt: null },
  ];

  it("uses the loaded display order for shift and ctrl+shift ranges without moving the anchor, and resets it on navigation", () => {
    let s = createInitialFilesState("s1");
    s = settleFilesRequest(s, s.inFlight!, { ok: true, data: { items: rangeEntries, nextCursor: null } }).state;
    s = selectFilesEntry(s, "dir-a", { additive: false, range: false });
    s = selectFilesEntry(s, "file-null-meta", { additive: false, range: true });
    expect(s.selectedIds).toEqual(["dir-a", "dir-b", "file-null-meta"]);
    expect(s.selectionAnchorId).toBe("dir-a");
    s = selectFilesEntry(s, "dir-b", { additive: true, range: false });
    expect(s.selectionAnchorId).toBe("dir-b");
    s = selectFilesEntry(s, "file-null-meta", { additive: true, range: true });
    expect(new Set(s.selectedIds)).toEqual(new Set(["dir-a", "dir-b", "file-null-meta"]));
    expect(s.selectionAnchorId).toBe("dir-b");
    s = beginDirectoryNavigation(s, { parentId: "dir-a", breadcrumbs: [{ id: null, name: "全部文件" }, { id: "dir-a", name: "目录A" }] });
    expect(s.selectionAnchorId).toBeNull();
  });
});
