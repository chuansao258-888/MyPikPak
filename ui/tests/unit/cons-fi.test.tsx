import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { type MutableRefObject, type RefObject } from "react";
import { describe, expect, it, vi } from "vitest";
import { FileList } from "../../src/components/FileList";
import { TrashHeaderTools } from "../../src/components/TrashHeaderTools";
import { FilesBody } from "../../src/features/files/components/FilesBody";
import { PinnedEntriesPage } from "../../src/features/files/components/PinnedEntriesPage";
import { FilesPage } from "../../src/features/files";
import { useBatchOperations } from "../../src/features/files/hooks/useBatchOperations";
import { useLocalPins } from "../../src/features/files/hooks/useLocalPins";
import { createInitialFilesState } from "../../src/features/files/state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, DrivePortError, FilesState, LocalPin } from "../../src/features/files/state/types";
import { zhCN } from "../../src/locales/zh-CN";
import type { CollectionEntry } from "../../src/components";

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------
const driveEntry = (id: string, over: Partial<DriveEntry> = {}): DriveEntry => ({
  id, name: id, kind: "file", category: "other", sizeBytes: 1, modifiedAt: null, starred: false, ...over,
});

function makeOps(opts: {
  items: DriveEntry[];
  selectedIds: string[];
  drivePort?: DrivePort;
  moveToTrash?: (input: { entryIds: string[] }) => Promise<BatchItemResult[]>;
  onTrashSucceeded?: (ids: string[], o: { toast: boolean }) => void;
}) {
  let st: FilesState = {
    ...createInitialFilesState("s"), loadStatus: "ready", items: opts.items,
    selectedIds: opts.selectedIds, inFlight: null,
  };
  const stateRef = { current: st } as MutableRefObject<FilesState>;
  const updateFiles = (updater: (prev: FilesState) => FilesState) => { st = updater(st); stateRef.current = st; };
  const announce = vi.fn();
  const showToast = vi.fn();
  const { result } = renderHook(() => useBatchOperations({
    sessionId: "s",
    drivePort: opts.drivePort ?? { listDirectory: async () => ({ items: [], nextCursor: null }) },
    stateRef,
    mountedRef: { current: true } as MutableRefObject<boolean>,
    onSessionChangedRef: { current: vi.fn() } as unknown as MutableRefObject<(e: DrivePortError, s: string) => void>,
    updateFiles,
    selectedEntries: opts.items.filter((i) => opts.selectedIds.includes(i.id)),
    allSelectedStarred: false,
    moveToTrash: opts.moveToTrash,
    onTrashSucceeded: opts.onTrashSucceeded,
    announce, showToast, navigateToFolder: vi.fn(),
  }));
  return { result, get st() { return st; }, announce, showToast };
}

const labels = {
  collectionAriaLabel: "l", colName: "名称", colSize: "大小", colModified: "修改时间",
  folderKindLabel: "文件夹", starredLabel: "星标",
};

// ---------------------------------------------------------------------------
// CON-A-1 (CONS-R6): 移到回收站 runs immediately, no confirm dialog, T2 undo
// ---------------------------------------------------------------------------
describe("CON-A-1 trash one-contract (CONS-R6)", () => {
  it("CON-A-1 context-menu / host trash entry runs immediately with the undo capsule, no dialog", async () => {
    let resolve!: (r: BatchItemResult[]) => void;
    const moveToTrash = vi.fn(() => new Promise<BatchItemResult[]>((res) => { resolve = res; }));
    const onTrashSucceeded = vi.fn();
    const items = [driveEntry("a"), driveEntry("b")];
    const ops = makeOps({ items, selectedIds: [], moveToTrash, onTrashSucceeded });

    act(() => { ops.result.current.openTrashConfirmForEntries([items[0]!], null); });

    // one IPC, the undo capsule (toast:true), and no BatchConfirmDialog for trash.
    expect(moveToTrash).toHaveBeenCalledTimes(1);
    expect(onTrashSucceeded).toHaveBeenCalledWith(["a"], { toast: true });
    expect(ops.result.current.confirm).toBeNull();
    // UX-01: the row is optimistically removed before the port answers.
    expect(ops.st.items.some((i) => i.id === "a")).toBe(false);

    await act(async () => { resolve([{ entryId: "a", name: "a", outcome: "succeeded" }]); });
  });
});

// ---------------------------------------------------------------------------
// CONS-R5: keyboard contract on the list; Delete fires exactly once (no page handler)
// ---------------------------------------------------------------------------
describe("CONS-R5 keyboard contract", () => {
  it("CONS-R5 files Delete routes through the list and issues one moveToTrash (no double from a page handler)", async () => {
    const drivePort: DrivePort = { listDirectory: async () => ({ items: [driveEntry("f1", { name: "海湾.jpg" })], nextCursor: null }), renameEntry: vi.fn() };
    const moveToTrash = vi.fn(async (input: { entryIds: string[] }) => input.entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const })));
    render(
      <FilesPage sessionId="s5" drivePort={drivePort} rootResetSignal={0} onSessionChanged={vi.fn()} moveToTrash={moveToTrash as never} />,
    );
    const row = await screen.findByRole("option", { name: /海湾.jpg/ });
    fireEvent.click(row); // select
    row.focus();
    fireEvent.keyDown(row, { key: "Delete" });
    await waitFor(() => expect(moveToTrash).toHaveBeenCalledTimes(1));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("CONS-R5 FileList fires Ctrl+A / Delete / F2 handlers once each and prevents default", () => {
    const onSelectAll = vi.fn();
    const onDelete = vi.fn();
    const onRename = vi.fn();
    const items: CollectionEntry[] = [
      { id: "x", name: "x", kind: "file", category: "other", sizeLabel: "", modifiedLabel: "" },
      { id: "y", name: "y", kind: "file", category: "other", sizeLabel: "", modifiedLabel: "" },
    ];
    render(
      <FileList items={items} selectedIds={[]} viewMode="list" labels={labels}
        onSelect={vi.fn()} onOpen={vi.fn()}
        onSelectAllKey={onSelectAll} onDeleteKey={onDelete} onRenameKey={onRename} />,
    );
    const list = screen.getByRole("listbox");
    const ctrlA = new KeyboardEvent("keydown", { key: "a", ctrlKey: true, bubbles: true, cancelable: true });
    list.dispatchEvent(ctrlA);
    expect(onSelectAll).toHaveBeenCalledTimes(1);
    expect(ctrlA.defaultPrevented).toBe(true);
    fireEvent.keyDown(list, { key: "Delete" });
    expect(onDelete).toHaveBeenCalledTimes(1);
    fireEvent.keyDown(list, { key: "F2" });
    expect(onRename).toHaveBeenCalledTimes(1);
  });
});

// ---------------------------------------------------------------------------
// CON-R-3 (CONS-R5): focus returns to the row after it is recycled and remounts
// ---------------------------------------------------------------------------
describe("CON-R-3 virtual focus restore", () => {
  it("CON-R-3 DOM focus returns to the anchor row after it leaves and re-enters the window", () => {
    const items = (ids: string[]): CollectionEntry[] => ids.map((id) => ({ id, name: id, kind: "file", category: "other", sizeLabel: "", modifiedLabel: "" }));
    const { rerender } = render(
      <FileList items={items(["a", "b", "c"])} selectedIds={[]} viewMode="list" labels={labels} onSelect={vi.fn()} onOpen={vi.fn()} />,
    );
    const rowA = document.querySelector('[data-entry-id="a"]') as HTMLElement;
    rowA.focus();
    expect(document.activeElement?.getAttribute("data-entry-id")).toBe("a");

    // scroll away: the anchor row is unmounted, focus falls to <body>, anchor id is kept.
    rerender(<FileList items={items(["b", "c"])} selectedIds={[]} viewMode="list" labels={labels} onSelect={vi.fn()} onOpen={vi.fn()} />);
    expect(document.activeElement).toBe(document.body);

    // scroll back: the row remounts → focus returns to it.
    rerender(<FileList items={items(["a", "b", "c"])} selectedIds={[]} viewMode="list" labels={labels} onSelect={vi.fn()} onOpen={vi.fn()} />);
    expect(document.activeElement?.getAttribute("data-entry-id")).toBe("a");
  });
});

// ---------------------------------------------------------------------------
// CON-P-6 (CONS-R11 / CONS-R7): pinned metadata + failure toast
// ---------------------------------------------------------------------------
describe("CON-P-6 pinned page", () => {
  const pin: LocalPin = { entryId: "p1", parentId: null, name: "旅行照片", entryKind: "folder", category: "folder", pinnedAt: 1 };

  it("CON-P-6 known size/modified are shown; unknown cells are empty, never 「未知」", () => {
    const known = new Map([["p1", { sizeLabel: "2 KB", modifiedLabel: "2026-11-22" }]]);
    render(<PinnedEntriesPage pins={[pin]} knownMeta={known} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    expect(screen.getByText("2 KB")).toBeInTheDocument();
    expect(screen.getByText("2026-11-22")).toBeInTheDocument();
    expect(screen.queryByText("未知")).toBeNull();
  });

  it("CON-P-6 without metadata the row shows no 「未知」", () => {
    render(<PinnedEntriesPage pins={[pin]} onOpen={vi.fn()} onUnpin={vi.fn()} />);
    expect(screen.getByText("旅行照片")).toBeInTheDocument();
    expect(screen.queryByText("未知")).toBeNull();
  });

  it("CON-P-6 pin is optimistic; failure rolls back and surfaces via the write-error channel", async () => {
    let rejectPin!: (e: unknown) => void;
    const drivePort = {
      pinEntry: () => new Promise<void>((_, rej) => { rejectPin = rej; }),
      unpinEntry: async () => {},
      listPins: async () => [],
    } as unknown as DrivePort;
    const onWriteError = vi.fn();
    const { result } = renderHook(() => useLocalPins("s", drivePort, onWriteError));
    const entry = driveEntry("z", { name: "z", sizeBytes: 10, modifiedAt: "2026-11-22T00:00:00Z" });

    act(() => { void result.current.pinEntries([entry], null); });
    // optimistic: pinned before the port answers.
    expect(result.current.pinnedIds.has("z")).toBe(true);
    // known metadata captured from the drive entry.
    expect(result.current.knownMeta.get("z")?.sizeLabel).toBeTruthy();

    // the port operation is queued on the per-key chain; flush so pinEntry (and its rejector) exists.
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    await act(async () => { rejectPin({ code: "network_failed", messageKey: "drive.load_failed", retry: "none" }); });
    await waitFor(() => expect(result.current.pinnedIds.has("z")).toBe(false)); // rolled back
    expect(onWriteError).toHaveBeenCalledTimes(1);
  });
});

// ---------------------------------------------------------------------------
// CON-P-8: star/rename success stay T0 (announce, no toast); unused keys deleted
// ---------------------------------------------------------------------------
describe("CON-P-8 star/rename T0 feedback", () => {
  it("CON-P-8 starredToast/unstarredToast locale keys are removed", () => {
    expect((zhCN.files as Record<string, unknown>).starredToast).toBeUndefined();
    expect((zhCN.files as Record<string, unknown>).unstarredToast).toBeUndefined();
  });

  it("CON-P-8 star success announces (T0) and shows no toast", async () => {
    const setStarred = vi.fn(async (input: { entryIds: string[] }) => input.entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const })) as BatchItemResult[]);
    const drivePort = { listDirectory: async () => ({ items: [], nextCursor: null }), setStarred } as DrivePort;
    const items = [driveEntry("a", { starred: false })];
    const { result, announce, showToast } = makeOps({ items, selectedIds: ["a"], drivePort });
    await act(async () => { result.current.runStar(); });
    expect(announce).toHaveBeenCalledTimes(1);
    expect(showToast).not.toHaveBeenCalled();
  });
});

// ---------------------------------------------------------------------------
// CONS-R7: bulk actions ignore repeats while the same batch is in flight
// ---------------------------------------------------------------------------
describe("CONS-R7 batch in-flight dedup", () => {
  it("CONS-R7 a different target still runs while another trash batch is in flight", () => {
    const moveToTrash = vi.fn(() => new Promise<BatchItemResult[]>(() => {}));
    const items = [driveEntry("a"), driveEntry("b")];
    const { result } = makeOps({ items, selectedIds: ["a"], moveToTrash });
    act(() => { result.current.openTrashConfirmForEntries([items[0]!]); });
    act(() => { result.current.openTrashConfirmForEntries([items[1]!]); });
    expect(moveToTrash).toHaveBeenCalledTimes(2);
  });

  it("CONS-R7 same-frame double click issues one IPC", async () => {
    let resolve!: (r: BatchItemResult[]) => void;
    const moveToTrash = vi.fn(() => new Promise<BatchItemResult[]>((res) => { resolve = res; }));
    const items = [driveEntry("a"), driveEntry("b")];
    const { result } = makeOps({ items, selectedIds: ["a", "b"], moveToTrash });

    act(() => { result.current.openTrashConfirm(); });
    act(() => { result.current.openTrashConfirm(); }); // same-frame repeat while in flight
    expect(moveToTrash).toHaveBeenCalledTimes(1);

    await act(async () => { resolve([{ entryId: "a", name: "a", outcome: "succeeded" }, { entryId: "b", name: "b", outcome: "succeeded" }]); });
    // a new batch can start once the previous settled.
    const { result: r2 } = makeOps({ items, selectedIds: ["a"], moveToTrash });
    act(() => { r2.current.openTrashConfirm(); });
    expect(moveToTrash).toHaveBeenCalledTimes(2);
  });
});

// ---------------------------------------------------------------------------
// CONS-R9: trash refresh is a 28px (size="sm") IconButton
// ---------------------------------------------------------------------------
describe("CONS-R9 trash refresh control", () => {
  it("CONS-R9 refresh uses the shared sm icon-button size", () => {
    render(<TrashHeaderTools countText="" refreshLabel="刷新" emptyLabel="" onRefresh={vi.fn()} />);
    const refresh = screen.getByRole("button", { name: "刷新" });
    expect(refresh.className).toContain("mp-icon-button--sm");
  });
});

// ---------------------------------------------------------------------------
// CONS-R10: first-load failure uses the shared failure state + 「重试」
// ---------------------------------------------------------------------------
describe("CONS-R10 first-load failure state", () => {
  it("CONS-R10 first-load failure renders an EmptyState region with a 重试 button (not 重试加载)", () => {
    const state: FilesState = {
      ...createInitialFilesState("s"), loadStatus: "error", parentId: "p1",
      error: { code: "network_failed", messageKey: "drive.load_failed", retry: "manual" } as DrivePortError,
    };
    render(
      <FilesBody canList state={state} collectionItems={[]} tailRef={{ current: null } as RefObject<HTMLDivElement | null>}
        onRetryInitial={vi.fn()} onRetryAppend={vi.fn()} onNavigateCrumb={vi.fn()} onSelectEntry={vi.fn()}
        onClearSelection={vi.fn()} onOpenEntry={vi.fn()} onLoadMore={vi.fn()} onContext={vi.fn()} onBlankContext={vi.fn()} />,
    );
    expect(screen.getByText("暂时无法读取此目录")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "重试" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重试加载" })).toBeNull();
  });
});
