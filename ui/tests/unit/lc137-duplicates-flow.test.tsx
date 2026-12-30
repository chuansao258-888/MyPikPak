import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import { useDuplicatesFlow } from "../../src/app/hooks/useDuplicatesFlow";
import { defaultKeepRules } from "../../src/domain/keepRules";
import type { DuplicateEntry, DuplicateGroup, DuplicateScope, DuplicatesPort, DuplicatesResult } from "../../src/domain/duplicates";

const entry = (id: string, patch: Partial<DuplicateEntry> = {}): DuplicateEntry => ({
  id,
  name: id,
  parentId: null,
  parentPath: "",
  modifiedAt: null,
  createdAt: "2024-01-01T00:00:00Z",
  starred: false,
  inCollections: 0,
  ...patch,
});

const group = (hash: string, items: DuplicateEntry[]): DuplicateGroup => ({
  contentHash: hash,
  sizeBytes: 2_000_000,
  entries: items,
});

const makeResult = (groups: DuplicateGroup[], generation = 1): DuplicatesResult => ({
  generation,
  coverage: { files: 10, filesWithHash: 10, building: false },
  groups,
  folders: [],
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makePort(overrides: Partial<DuplicatesPort> = {}): DuplicatesPort {
  return {
    find: vi.fn(async () => makeResult([group("h1", [entry("keep", { starred: true }), entry("remove")])])),
    cancel: vi.fn(async () => null),
    verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, exists: true, trashed: false, unverified: false, contentHash: "h1", sizeBytes: 2_000_000,
    }))),
    keepRules: vi.fn(async () => defaultKeepRules()),
    setKeepRules: vi.fn(async ({ rules }) => rules),
    entryMemberships: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, collectionIds: [] }))),
    listCollectionIds: vi.fn(async () => []),
    setMemberships: vi.fn(async () => null),
    moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId, name: entryId, outcome: "succeeded" as const,
    }))),
    restore: vi.fn(async ({ entryIds }: { entryIds: string[] }) => ({
      status: "restored" as const,
      results: entryIds.map((entryId) => ({ entryId, outcome: "succeeded" as const })),
    })),
    reconcileMutation: vi.fn(async () => ({ results: [] })),
    ...overrides,
  };
}

const drivePort = {} as React.ComponentProps<typeof DuplicatesView>["drivePort"];

describe("LC-137 duplicates scope, stale result and undo", () => {
  beforeEach(() => {
    Object.defineProperty(window, "innerWidth", { configurable: true, writable: true, value: 1440 });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it("lc137_the_same_folder_is_searched_again", async () => {
    const p = makePort();
    const setActivePage = vi.fn();
    const flow = renderHook(
      ({ activePage }) => useDuplicatesFlow({ sessionId: "s1", port: p, activePage, setActivePage }),
      { initialProps: { activePage: "files" as "files" | "duplicates" } },
    );

    act(() => flow.result.current.open({ kind: "folder", id: "f1", recursive: true }));
    const firstToken = flow.result.current.openToken;
    expect(firstToken).toBe(1);

    const view = render(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "folder", id: "f1", recursive: true }}
        openToken={firstToken}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    expect(await screen.findByText("remove")).toBeVisible();
    expect(p.find).toHaveBeenCalledTimes(1);

    act(() => flow.result.current.open({ kind: "folder", id: "f1", recursive: true }));
    expect(flow.result.current.openToken).toBe(2);

    view.rerender(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "folder", id: "f1", recursive: true }}
        openToken={flow.result.current.openToken}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );

    await waitFor(() => expect(p.find).toHaveBeenCalledTimes(2));
    // Same scope keeps old result visible while searching again.
    expect(screen.getByText("remove")).toBeVisible();
  });

  it("lc137_a_folder_opens_as_that_folder_after_the_whole_drive", async () => {
    const folderScope: DuplicateScope = { kind: "folder", id: "folder-a", recursive: true };
    const find = vi.fn(async ({ scope }: { scope: DuplicateScope }) =>
      scope.kind === "all"
        ? makeResult([group("all", [entry("all-1", { starred: true }), entry("all-2")])], 1)
        : makeResult([group("f", [entry("folder-1", { starred: true }), entry("folder-2")])], 2),
    );
    const p = makePort({ find });

    const view = render(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "all" }}
        openToken={1}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    expect(await screen.findByText("all-2")).toBeVisible();
    expect(screen.getByText("全部文件")).toBeVisible();

    view.rerender(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={folderScope}
        openToken={2}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );

    expect(await screen.findByText("folder-2")).toBeVisible();
    expect(screen.getByText("当前文件夹及其子文件夹")).toBeVisible();
    expect(find).toHaveBeenLastCalledWith(expect.objectContaining({ scope: folderScope }));
  });

  it("lc137_a_running_search_goes_on", async () => {
    const pending = deferred<DuplicatesResult>();
    const find = vi.fn().mockReturnValue(pending.promise);
    const p = makePort({ find });

    const view = render(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "folder", id: "f1", recursive: true }}
        openToken={1}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    await waitFor(() => expect(find).toHaveBeenCalledTimes(1));

    // Pressing again for the same scope while running keeps the running search alive.
    view.rerender(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "folder", id: "f1", recursive: true }}
        openToken={2}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    expect(find).toHaveBeenCalledTimes(1);
    expect(p.cancel).not.toHaveBeenCalled();

    await act(async () => {
      pending.resolve(makeResult([group("h1", [entry("a", { starred: true }), entry("b")])]));
    });
    expect(await screen.findByText("b")).toBeVisible();
  });

  it("lc137_an_old_scope_is_not_shown", async () => {
    vi.useFakeTimers();
    const second = deferred<DuplicatesResult>();
    const find = vi.fn()
      .mockResolvedValueOnce(makeResult([group("all", [entry("old-a", { starred: true }), entry("old-b")])], 1))
      .mockReturnValueOnce(second.promise);
    const p = makePort({ find });

    const view = render(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "all" }}
        openToken={1}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );

    await act(async () => { await Promise.resolve(); });
    expect(screen.getByText("old-b")).toBeVisible();

    await act(async () => {
      view.rerender(
        <DuplicatesView
          port={p}
          drivePort={drivePort}
          sessionId="s1"
          scope={{ kind: "folder", id: "f2", recursive: true }}
          openToken={2}
          onBack={vi.fn()}
          onContentRevision={vi.fn()}
        />,
      );
      await Promise.resolve();
    });

    // Before 200 ms, old result has not been replaced yet.
    act(() => { vi.advanceTimersByTime(199); });
    expect(screen.getByText("old-b")).toBeVisible();

    // At 200 ms, old scope result is cleared and loading + stop button show.
    act(() => { vi.advanceTimersByTime(1); });
    expect(screen.queryByText("old-b")).toBeNull();
    expect(screen.getByText("正在查找重复文件…")).toBeVisible();
    expect(screen.getByRole("button", { name: "停止" })).toBeVisible();

    await act(async () => {
      second.resolve(makeResult([group("f2", [entry("new-a", { starred: true }), entry("new-b")])], 2));
      await Promise.resolve();
    });
    expect(screen.getByText("new-b")).toBeVisible();
  });

  it("lc137_undo_shows_the_groups_again", async () => {
    const initialGroups = [
      group("h1", [entry("g1-keep", { starred: true }), entry("g1-drop")]),
      group("h2", [entry("g2-keep", { starred: true }), entry("g2-drop")]),
    ];
    const postCleanupSearch = deferred<DuplicatesResult>();
    const find = vi.fn()
      .mockResolvedValueOnce(makeResult(initialGroups, 1))
      .mockReturnValueOnce(postCleanupSearch.promise);
    const restore = vi.fn(async () => ({
      status: "restored" as const,
      results: [
        { entryId: "g1-drop", outcome: "succeeded" as const },
        { entryId: "g2-drop", outcome: "failed" as const },
      ],
    }));
    const verify = vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId,
      exists: true,
      trashed: false,
      unverified: false,
      contentHash: entryId.startsWith("g2") ? "h2" : "h1",
      sizeBytes: 2_000_000,
    })));
    const p = makePort({ find, verify, restore });

    render(
      <DuplicatesView
        port={p}
        drivePort={drivePort}
        sessionId="s1"
        scope={{ kind: "all" }}
        openToken={1}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );

    expect(await screen.findByText("g1-drop")).toBeVisible();
    expect(screen.getByText("g2-drop")).toBeVisible();

    // Clean up both selected duplicates.
    fireEvent.click(screen.getByRole("button", { name: "移到回收站" }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(dialog.querySelector("[data-dialog-confirm]")!);

    // Undo button appears while the post-cleanup search is still running.
    const undoBtn = await screen.findByRole("button", { name: "撤销" });
    expect(find).toHaveBeenCalledTimes(2);

    fireEvent.click(undoBtn);

    // The running post-cleanup search is cancelled and NO new search starts.
    await waitFor(() => expect(p.cancel).toHaveBeenCalledTimes(1));
    expect(find).toHaveBeenCalledTimes(2);

    // g1 came back (both copies kept -> group remains); g2-drop failed (only 1 copy -> group dropped).
    await waitFor(() => expect(screen.queryByText("g2-keep")).toBeNull());
    expect(screen.getByText("g1-drop")).toBeVisible();
    expect(screen.getByText("g1-keep")).toBeVisible();
    expect(screen.queryByText("g2-drop")).toBeNull();
    expect(screen.queryByText("没有找到重复文件")).toBeNull();
  });
});
