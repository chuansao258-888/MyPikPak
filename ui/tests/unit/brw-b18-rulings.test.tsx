import fs from "node:fs";
import path from "node:path";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { useRef, type MutableRefObject } from "react";
import { describe, expect, it, vi } from "vitest";
import { FilesPage, useBatchOperations, useDirectoryListing } from "../../src/features/files";
import { buildRestoreRecord } from "../../src/features/files/state/restoreRecords";
import { measureRestoreSnapshot, playRestoreMotion } from "../../src/features/files/motion/restoreMotion";
import { createInitialFilesState } from "../../src/features/files/state/reducer";
import { useTrashUndo } from "../../src/app/hooks/useTrashUndo";
import type { TrashPort } from "../../src/features/trash";
import type { BatchItemResult, DriveEntry, DriveListInput, DriveListOutput, DrivePort, DrivePortError, FilesState } from "../../src/features/files/state/types";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const readSrc = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");

const entry = (id: string, over: Partial<DriveEntry> = {}): DriveEntry => ({
  id, name: id, kind: "file", category: "other", sizeBytes: 1, modifiedAt: null, starred: false, ...over,
});

type Listing = ReturnType<typeof useDirectoryListing>;

function ListingHarness({ drivePort, trashRestore, sink }: {
  drivePort: DrivePort;
  trashRestore: { key: number; restoredIds: string[] } | null;
  sink: (listing: Listing) => void;
}) {
  const pageRef = useRef<HTMLDivElement | null>(null);
  const tailRef = useRef<HTMLDivElement | null>(null);
  const listing = useDirectoryListing({
    sessionId: "s", drivePort, canList: true, facet: null, rootResetSignal: 0, contentRevision: 0,
    trashRestore, pageRef, tailRef, onSessionChanged: () => {},
  });
  sink(listing);
  return (
    <div className="mp-content-scroll">
      <div ref={pageRef}>
        {listing.state.items.map((item) => (
          <div key={item.id} role="option" data-entry-id={item.id}>{item.name}</div>
        ))}
      </div>
      <div ref={tailRef} />
    </div>
  );
}

const paintedIds = () =>
  Array.from(document.querySelectorAll<HTMLElement>("[data-entry-id]")).map((el) => el.dataset.entryId!);

function makeDeferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((res) => { resolve = res; });
  return { promise, resolve };
}

// BRW-B18-R1: a restore signal landing while a request is in flight keeps the restore record and
// defers the one silent revalidation through pendingChangeScopeRef (beginLocalRefresh would be a
// no-op mid-flight); the revalidation runs the moment the slot frees.
describe("brw_b18_rulings (useDirectoryListing)", () => {
  it("brw_b18a_restore_during_inflight_request_still_revalidates", async () => {
    let page = makeDeferred<DriveListOutput>();
    const listDirectory = vi.fn((_input: DriveListInput) => page.promise);
    const drivePort: DrivePort = { listDirectory };
    let listing!: Listing;
    const view = render(<ListingHarness drivePort={drivePort} trashRestore={null} sink={(l) => { listing = l; }} />);
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(1));
    expect(listing.state.inFlight).not.toBeNull();

    act(() => {
      listing.updateFiles((prev) => ({
        ...prev,
        restorableTrash: buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [{ entry: entry("z"), snapshotIndex: 0 }]),
      }));
    });
    view.rerender(<ListingHarness drivePort={drivePort} trashRestore={{ key: 1, restoredIds: ["z"] }} sink={(l) => { listing = l; }} />);

    // Rows paint now; the record survives (claimed) and no second request is issued yet.
    expect(listing.state.items.map((item) => item.id)).toEqual(["z"]);
    expect(listing.state.restorableTrash?.restoredIds).toEqual(["z"]);
    expect(listing.state.inFlight).not.toBeNull();
    expect(listDirectory).toHaveBeenCalledTimes(1);

    // The in-flight page settles → the deferred silent revalidation (page 1, localOnly:false).
    const first = page;
    page = makeDeferred();
    act(() => { first.resolve({ items: [entry("q")], nextCursor: null }); });
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2));
    expect(listDirectory.mock.calls[1]![0]).toMatchObject({ parentId: null, localOnly: false });
    expect(listDirectory.mock.calls[1]![0].cursor ?? undefined).toBeUndefined();

    page.resolve({ items: [entry("q"), entry("z")], nextCursor: null });
    await screen.findByText("z");
    expect(listing.state.items.map((item) => item.id)).toEqual(["q", "z"]);
  });

  // BRW-B18-R8: scope gating runs through the real hook, not a test-side copy of sameRestoreScope.
  it("brw_b18b_scope_changed_only_silent_refresh", async () => {
    const listDirectory = vi.fn(async (_input: DriveListInput): Promise<DriveListOutput> => {
      return { items: [entry("q.mp4")], nextCursor: null };
    });
    const drivePort: DrivePort = { listDirectory };
    let listing!: Listing;
    const view = render(<ListingHarness drivePort={drivePort} trashRestore={null} sink={(l) => { listing = l; }} />);
    await screen.findByText("q.mp4");

    act(() => {
      listing.updateFiles((prev) => ({
        ...prev,
        restorableTrash: buildRestoreRecord({ sessionId: "s", parentId: "elsewhere", facet: null }, [{ entry: entry("z"), snapshotIndex: 0 }]),
      }));
    });
    view.rerender(<ListingHarness drivePort={drivePort} trashRestore={{ key: 1, restoredIds: ["z"] }} sink={(l) => { listing = l; }} />);

    expect(paintedIds()).toEqual(["q.mp4"]); // "z" belongs to another scope and is not inserted
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2));
    expect(listDirectory.mock.calls[1]![0]).toMatchObject({ localOnly: false });
    expect(paintedIds()).toEqual(["q.mp4"]);
  });

  it("brw_b18b_same_scope_restore_reinserts_through_the_real_hook", async () => {
    let calls = 0;
    const listDirectory = vi.fn(async () => {
      calls += 1;
      return calls === 1
        ? { items: [entry("a"), entry("b"), entry("c")], nextCursor: null as string | null }
        : { items: [entry("a"), entry("z"), entry("b"), entry("c")], nextCursor: null as string | null };
    });
    const drivePort: DrivePort = { listDirectory };
    let listing!: Listing;
    const view = render(<ListingHarness drivePort={drivePort} trashRestore={null} sink={(l) => { listing = l; }} />);
    await screen.findByText("b");

    act(() => {
      listing.updateFiles((prev) => ({
        ...prev,
        restorableTrash: buildRestoreRecord({ sessionId: "s", parentId: null, facet: null }, [{ entry: entry("z"), snapshotIndex: 1 }]),
      }));
    });
    view.rerender(<ListingHarness drivePort={drivePort} trashRestore={{ key: 1, restoredIds: ["z"] }} sink={(l) => { listing = l; }} />);

    expect(paintedIds()).toEqual(["a", "z", "b", "c"]);
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2));
    expect(paintedIds()).toEqual(["a", "z", "b", "c"]);
  });
});

// BRW-B18-R5: a trash settle that arrives after the restore signal for the same ids must not
// remove the re-inserted rows (finishBatch skips ids claimed by the completed restore).
describe("brw_b18_late_trash_settle_keeps_restored_rows", () => {
  it("undo completing before the trash response keeps the row through settle and revalidation", async () => {
    const rows = [entry("x.mp4"), entry("y.mp4")];
    const listDirectory = vi.fn(async (_input: DriveListInput): Promise<DriveListOutput> => ({
      items: rows.map((row) => ({ ...row })), nextCursor: null,
    }));
    const drivePort: DrivePort = { listDirectory };
    let resolveTrash!: (results: BatchItemResult[]) => void;
    const moveToTrash = vi.fn(() => new Promise<BatchItemResult[]>((res) => { resolveTrash = res; }));
    const shell = (trashRestore: { key: number; restoredIds: string[] } | null) => (
      <div className="mp-content-scroll">
        <FilesPage
          sessionId="b18-late"
          drivePort={drivePort}
          rootResetSignal={0}
          facet={null}
          trashRestore={trashRestore}
          moveToTrash={moveToTrash}
          onTrashSucceeded={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      </div>
    );
    const view = render(shell(null));
    await screen.findByText("x.mp4");

    fireEvent.click(screen.getByText("x.mp4"));
    fireEvent.keyDown(screen.getByText("x.mp4"), { key: "Delete" });
    await waitFor(() => expect(moveToTrash).toHaveBeenCalledTimes(1));
    expect(screen.queryByText("x.mp4")).toBeNull(); // optimistic remove, the response is still pending

    view.rerender(shell({ key: 1, restoredIds: ["x.mp4"] }));
    expect(screen.getByText("x.mp4")).toBeInTheDocument(); // the restore re-inserts before the settle

    act(() => { resolveTrash([{ entryId: "x.mp4", name: "x.mp4", outcome: "succeeded" }]); });
    expect(screen.getByText("x.mp4")).toBeInTheDocument(); // the late trash settle cannot remove it
    await waitFor(() => expect(listDirectory).toHaveBeenCalledTimes(2)); // silent revalidation ran
    expect(screen.getByText("x.mp4")).toBeInTheDocument();
  });
});

// BRW-B18-R4: only a trash batch replaces the restore record; a retry of failed items merges
// into the existing record of the same scope.
describe("brw_b18_r4_batch_record_ownership", () => {
  it("non-trash batches keep the record and a failed-item retry merges into it", async () => {
    const items = [entry("a"), entry("b"), entry("c")];
    let st: FilesState = { ...createInitialFilesState("s"), inFlight: null, loadStatus: "ready", items };
    const stateRef = { current: st } as MutableRefObject<FilesState>;
    const updateFiles = (updater: (prev: FilesState) => FilesState) => { st = updater(st); stateRef.current = st; };
    let trashCalls = 0;
    const moveToTrash = vi.fn(async (input: { entryIds: string[] }) => {
      trashCalls += 1;
      return input.entryIds.map((entryId) => ({
        entryId, name: entryId, outcome: trashCalls === 1 ? "failed" : "succeeded",
      })) as BatchItemResult[];
    });
    const drivePort: DrivePort = {
      listDirectory: async () => ({ items: [], nextCursor: null }),
      setStarred: async (input) => input.entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" })) as BatchItemResult[],
    };
    const { result } = renderHook(() => useBatchOperations({
      sessionId: "s", drivePort, stateRef,
      mountedRef: { current: true } as MutableRefObject<boolean>,
      onSessionChangedRef: { current: vi.fn() } as unknown as MutableRefObject<(error: DrivePortError, expectedSessionId: string) => void>,
      updateFiles,
      selectedEntries: [], allSelectedStarred: false,
      moveToTrash,
      reconcileTrashMutation: undefined,
      onTrashSucceeded: undefined, onUndoTrash: undefined,
      announce: vi.fn(), showToast: vi.fn(), navigateToFolder: vi.fn(),
    }));

    act(() => { result.current.openTrashConfirmForEntries(items.slice(0, 2), null); });
    act(() => { result.current.submitConfirm([{ id: "a", name: "a", sizeBytes: 1 }, { id: "b", name: "b", sizeBytes: 1 }]); });
    expect(st.restorableTrash?.entries.map((item) => item.entry.id)).toEqual(["a", "b"]);

    await waitFor(() => expect(result.current.batch).not.toBeNull()); // both items failed → T3 with 重试
    act(() => { result.current.retryFailedBatch(); });
    await waitFor(() => expect(moveToTrash).toHaveBeenCalledTimes(2));
    expect(st.restorableTrash?.entries.map((item) => item.entry.id)).toEqual(["a", "b"]); // retry merged, not replaced

    act(() => { result.current.runStarForEntries([items[2]!]); });
    await waitFor(() => expect(st.items.find((item) => item.id === "c")?.starred).toBe(true));
    expect(st.restorableTrash?.entries.map((item) => item.entry.id)).toEqual(["a", "b"]); // untouched by star
  });
});

// BRW-B18-R9: a session change clears the app-level restore signal, so the new session never
// re-inserts the previous account's rows.
describe("brw_b18_r9_trash_restore_session_reset", () => {
  it("session change clears trashRestore", async () => {
    const restore = vi.fn(async () => ({
      status: "restored" as const,
      results: [{ entryId: "x", name: "x", outcome: "succeeded" as const }],
      targetLabel: "全部文件",
    }));
    const trashPort = { restore } as unknown as TrashPort;
    const activeSessionIdRef = { current: "s1" };
    let state!: ReturnType<typeof useTrashUndo>;
    let sessionId = "s1";
    function Harness() {
      state = useTrashUndo({
        sessionId, activeSessionIdRef, trashPort, announceApp: vi.fn(), clearAppToast: vi.fn(),
      });
      return null;
    }
    const view = render(<Harness />);
    act(() => { state.handleTrashSucceeded(["x"], { toast: false }); });
    await act(async () => { await state.handleUndoTrash(); });
    expect(state.trashRestore?.restoredIds).toEqual(["x"]);

    sessionId = "s2";
    view.rerender(<Harness />);
    expect(state.trashRestore).toBeNull();
  });
});

// BRW-B18-R3/R10: the tint is an ::after overlay driven by an opacity-only keyframe, and the
// duration exists in exactly one place (the JS flag timer hands it to CSS as a custom property).
describe("brw_b18_r3_restore_tint_is_an_overlay", () => {
  const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const tintRule = (css: string, selector: string) => css.match(new RegExp(`${escapeRe(selector)}\\s*\\{[^}]+\\}`))?.[0] ?? "";
  const keyframes = (css: string, name: string) => css.match(new RegExp(`@keyframes ${name}\\s*\\{(?:[^{}]|\\{[^}]*\\})*\\}`))?.[0] ?? "";

  it("file rows tint via ::after with opacity-only keyframes", () => {
    const css = readSrc("src/components/styles/components/file-list.css");
    const rule = tintRule(css, '.mp-file-row[data-restoring="true"]::after');
    expect(rule).toContain('content: ""');
    expect(rule).toContain("position: absolute");
    expect(rule).toContain("background: var(--color-accent-tint-row)");
    const frames = keyframes(css, "mp-file-restore-tint");
    expect(frames).toContain("opacity");
    expect(frames).not.toMatch(/background/);
  });

  it("file cards tint via ::after with opacity-only keyframes", () => {
    const css = readSrc("src/components/styles/components/file-grid.css");
    const rule = tintRule(css, '.mp-file-card[data-restoring="true"]::after');
    expect(rule).toContain('content: ""');
    expect(rule).toContain("position: absolute");
    expect(rule).toContain("background: var(--surface-card-selected-bg)");
    const frames = keyframes(css, "mp-file-card-restore-tint");
    expect(frames).toContain("opacity");
    expect(frames).not.toMatch(/background/);
  });

  it("brw_b18_r10 the CSS never hard-codes the tint duration", () => {
    const list = readSrc("src/components/styles/components/file-list.css");
    const grid = readSrc("src/components/styles/components/file-grid.css");
    expect(list).not.toMatch(/--mp-restore-tint-duration:\s*[0-9]/);
    expect(grid).not.toMatch(/--mp-restore-tint-duration:\s*[0-9]/);
    expect(list).toContain("var(--mp-restore-tint-duration");
    expect(grid).toContain("var(--mp-restore-tint-duration");
    expect(readSrc("src/features/files/hooks/useDirectoryListing.ts")).toContain('"--mp-restore-tint-duration"');
  });
});

// BRW-B18-R7: snapshot positions are content-relative, so scrolling between the snapshot and the
// FLIP playback cannot shift the animation delta.
describe("brw_b18_r7_content_relative_flip_snapshot", () => {
  it("measures tops against the scroll content and keeps the delta under scrolling", () => {
    const rect = (top: number) => () => ({ top, bottom: top + 56 }) as DOMRect;
    const scroll = document.createElement("div");
    scroll.className = "mp-content-scroll";
    const container = document.createElement("div");
    scroll.appendChild(container);
    const row = document.createElement("div");
    row.dataset.entryId = "n";
    container.appendChild(row);

    scroll.scrollTop = 100;
    row.getBoundingClientRect = rect(-50); // contentTop = 50
    const snapshot = measureRestoreSnapshot(container);
    expect(snapshot.get("n")).toBe(50);

    const animateSpy = vi.fn(() => ({ finished: Promise.resolve() }));
    row.animate = animateSpy as unknown as typeof row.animate;
    scroll.scrollTop = 120;
    row.getBoundingClientRect = rect(0); // contentTop = 120 again → delta = 50 - 120
    playRestoreMotion(container, ["r"], snapshot);
    expect(animateSpy).toHaveBeenCalledTimes(1);
    const [keyframes, options] = animateSpy.mock.calls[0] as unknown as [Keyframe[], KeyframeAnimationOptions];
    expect(keyframes[0]).toEqual({ transform: "translateY(-70px)" });
    expect(options.duration).toBeGreaterThan(0);
  });
});
