import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ActiveSessionProvider, FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { CollectionDeleteDialog } from "../../src/features/collections/components/CollectionDeleteDialog";
import { CollectionTree } from "../../src/features/collections/components/CollectionTree";
import { useCollectionDeletion } from "../../src/features/collections/hooks/useCollectionDeletion";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { DuplicatesView } from "../../src/features/duplicates/DuplicatesView";
import { useDuplicateCleanup } from "../../src/features/duplicates/hooks/useDuplicateCleanup";
import { NameDialog } from "../../src/features/files/dialogs/NameDialog";
import { useNameDialog } from "../../src/features/files/hooks/useNameDialog";
import { createInitialFilesState } from "../../src/features/files/state/reducer";
import type { BatchItemResult, DriveEntry, DrivePort, FilesState } from "../../src/features/files/state/types";
import { FloatingBubble } from "../../src/features/floating-bubble/FloatingBubble";
import { HistoryPage } from "../../src/features/history/HistoryPage";
import type { HistoryEntry, HistoryPort } from "../../src/features/history/state/types";
import { OrganizeDialog } from "../../src/features/library/organize/OrganizeDialog";
import { useOrganize } from "../../src/features/library/organize/useOrganize";
import { SharesPage } from "../../src/features/shares/SharesPage";
import type { SharePort, ShareRecord } from "../../src/features/shares/state/types";
import type { CollectionNode, CollectionsPort, DeletedCollectionSnapshot } from "../../src/domain/collections";
import type { DuplicateGroup, DuplicatesPort, DuplicatesResult } from "../../src/domain/duplicates";
import type { LibraryPort, OrganizePlan } from "../../src/domain/library";
import type { QueueSummary } from "../../src/domain/queues";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function mockDialogElement() {
  if (!HTMLDialogElement.prototype.showModal) {
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  }
  if (!HTMLDialogElement.prototype.close) {
    HTMLDialogElement.prototype.close = function () { this.open = false; };
  }
}

beforeEach(() => {
  mockDialogElement();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const EMPTY_DUPLICATES: DuplicatesResult = {
  generation: 1,
  coverage: { files: 10, filesWithHash: 10, building: false },
  groups: [],
  folders: [],
};

function sampleDuplicateGroup(id: string): DuplicateGroup {
  return {
    contentHash: `h-${id}`,
    sizeBytes: 1024,
    entries: [
      { id: `${id}-keep`, parentId: "root", name: `${id}-keep.bin`, parentPath: "/", modifiedAt: "2026-01-01T00:00:00Z", createdAt: "2026-01-01T00:00:00Z", starred: false, inCollections: 0 },
      { id: `${id}-drop`, parentId: "root", name: `${id}-drop.bin`, parentPath: "/", modifiedAt: "2026-01-02T00:00:00Z", createdAt: "2026-01-02T00:00:00Z", starred: false, inCollections: 0 },
    ],
  };
}

function sampleCollectionNode(id: string, name: string, parentId: string | null = null): CollectionNode {
  return {
    collectionId: id,
    parentId,
    name,
    itemCount: 2,
    directItemCount: 2,
    createdAtMs: 1_700_000_000_000,
    updatedAtMs: 1_700_000_000_000,
  };
}

function sampleSnapshot(id: string, name: string): DeletedCollectionSnapshot {
  return {
    root: { id, parentId: null, name, createdAt: 1_700_000_000_000, updatedAt: 1_700_000_000_000, sortKey: 0 },
    descendants: [],
    items: [],
  };
}

function makeDriveEntry(id: string, name: string): DriveEntry {
  return {
    id,
    name,
    kind: "file",
    category: "video",
    sizeBytes: 100,
    modifiedAt: "2026-01-01T00:00:00Z",
    starred: false,
  };
}

function makeCollectionsPort(overrides: Partial<CollectionsPort> = {}): CollectionsPort {
  return {
    listTree: vi.fn(async () => [sampleCollectionNode("c1", "片单A"), sampleCollectionNode("c2", "片单B")]),
    create: vi.fn(async ({ name, parentId }) => sampleCollectionNode("c-new", name, parentId ?? null)),
    rename: vi.fn(async ({ collectionId, name }) => sampleCollectionNode(collectionId, name)),
    move: vi.fn(async () => null),
    deletePreview: vi.fn(async () => ({ descendants: 0, distinctItems: 2 })),
    delete: vi.fn(async ({ collectionId }) => sampleSnapshot(collectionId, "片单A")),
    restore: vi.fn(async () => null),
    listItems: vi.fn(async () => [
      { entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Keep.mp4") },
      { entryId: "e2", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e2", "Gone.mp4") },
    ]),
    setMemberships: vi.fn(async () => null),
    removeItems: vi.fn(async () => null),
    entryMemberships: vi.fn(async () => []),
    ...overrides,
  };
}

function makeDuplicatesPort(overrides: Partial<DuplicatesPort> = {}): DuplicatesPort {
  return {
    find: vi.fn(async () => EMPTY_DUPLICATES),
    verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
      entryId,
      exists: true,
      trashed: false,
      unverified: false,
      contentHash: "h-d1",
      sizeBytes: 1024,
    }))),
    keepRules: vi.fn(async () => []),
    setKeepRules: vi.fn(async ({ rules }) => rules),
    entryMemberships: vi.fn(async () => []),
    listCollectionIds: vi.fn(async () => []),
    setMemberships: vi.fn(async () => null),
    moveToTrash: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({ entryId, name: entryId, outcome: "succeeded" as const }))),
    restore: vi.fn(async () => ({ status: "restored" as const, results: [] })),
    reconcileMutation: vi.fn(async () => null),
    ...overrides,
  };
}

function makeHistoryEntry(id = "h1", name = "video.mp4"): HistoryEntry {
  return {
    entryId: id,
    name,
    category: "video",
    durationMs: 120_000,
    positionMs: 30_000,
    updatedAt: "2026-12-01T10:00:00Z",
    status: "resumable",
  };
}

function makeHistoryPort(overrides: Partial<HistoryPort> = {}): HistoryPort {
  return {
    list: vi.fn(async () => ({
      entries: [makeHistoryEntry()],
      nextCursor: null,
      nextPageToken: null,
    })),
    issueClearToken: vi.fn(async () => ({ token: "tok-clear", affectedCount: 1 })),
    clear: vi.fn(async () => ({ entries: [], historyClearEpoch: 1 })),
    deleteEntries: vi.fn(async () => ({ entries: [], historyClearEpoch: 1 })),
    ...overrides,
  };
}

function makeShare(id: string, name: string): ShareRecord {
  return {
    id,
    name,
    status: "active",
    expirationDisplayLabel: null,
    createdAt: "2026-01-01T00:00:00Z",
    modifiedAt: "2026-01-01T00:00:00Z",
    sizeBytes: 2048,
    viewCount: 0,
    saveCount: 0,
    followerCount: 0,
    fileCount: 1,
    entryKind: "file",
  };
}

function makeBubbleSummary(tasks: { id: string; name: string }[]): QueueSummary {
  return {
    sessionId: "s1",
    cloud: {
      activeCount: 0,
      failedCount: 0,
      completedCount: 0,
      recent: [],
    },
    upload: {
      activeCount: 0,
      failedCount: 0,
      completedCount: 0,
      recent: [],
    },
    download: {
      activeCount: tasks.length,
      failedCount: 0,
      completedCount: 0,
      recent: tasks.map((task) => ({
        taskId: task.id,
        name: task.name,
        state: "running" as const,
        source: "download" as const,
      })),
    },
    completedRows: [],
  };
}

function makeOrganizePlan(): OrganizePlan {
  return {
    planId: "plan-1",
    destinationId: "dest-1",
    allTogether: true,
    notices: [],
    nextCursor: null,
    rows: [
      {
        rowId: "r1",
        entryId: "e1",
        name: "Work.mp4",
        fromPath: "/Inbox/Work.mp4",
        toPath: "/Library/Work.mp4",
        decision: "move",
        ticked: true,
        group: "ready",
        reason: null,
        key: { number: "ABC-001", part: null },
        entries: [{ id: "e1", name: "Work.mp4", kind: "video" }],
      },
    ],
  } as unknown as OrganizePlan;
}

async function waitForConfirmButton(): Promise<HTMLButtonElement> {
  return waitFor(() => {
    const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
    expect(btn).not.toBeNull();
    return btn!;
  });
}

describe("LC-128 steps-aside hard gate proofs", () => {
  it("lc128_cleanup_dialog_steps_aside", async () => {
    const req = deferred<{ entryId: string; name: string; outcome: "succeeded" | "failed" | "unknown" }[]>();
    const group = sampleDuplicateGroup("d1");
    const port = makeDuplicatesPort({
      find: vi.fn(async () => ({ ...EMPTY_DUPLICATES, groups: [group] })),
      moveToTrash: vi.fn(() => req.promise),
    });
    render(
      <DuplicatesView
        port={port}
        drivePort={{}}
        sessionId="s1"
        scope={{ kind: "all" }}
        onBack={vi.fn()}
        onContentRevision={vi.fn()}
      />,
    );
    await screen.findByText("d1-drop.bin");
    const barTrashBtn = screen.getByRole("button", { name: zhCN.duplicates.moveToTrash });
    fireEvent.click(barTrashBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      fail: async () => {
        await act(async () => {
          req.resolve([{ entryId: "d1-drop", name: "d1-drop.bin", outcome: "failed" }]);
        });
      },
      expectAfterFailure: () => {
        expect(screen.getByText(zhCN.duplicates.cleanupNotice(0, 0, 1, 0, 0))).toBeTruthy();
      },
    });
  });

  it("lc128_bubble_confirm_steps_aside", async () => {
    const req = deferred<void>();
    const onError = vi.fn();
    render(
      <FloatingBubble
        sessionId="s1"
        summary={makeBubbleSummary([{ id: "t1", name: "alpha.bin" }])}
        transferPort={{
          removeRecords: vi.fn(() => req.promise),
        }}
        onOpenCreate={vi.fn()}
        onOpenFull={vi.fn()}
        onOpenFailed={vi.fn()}
        onError={onError}
      />,
    );
    const ball = screen.getByRole("button", { name: zhCN.bubble.ariaLabel(1) });
    fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!, { pointerType: "mouse" });
    await screen.findByText("alpha.bin");
    const clearBtn = screen.getByRole("button", { name: "清除…" });
    fireEvent.click(clearBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(screen.queryByText("alpha.bin")).toBeNull();
      },
      fail: async () => {
        await act(async () => { req.reject(new Error("boom")); });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("alpha.bin")).toBeTruthy();
        expect(onError).toHaveBeenCalledWith(zhCN.bubble.clearFailed);
      },
    });
  });

  it("lc128_history_clear_dialog_steps_aside", async () => {
    const req = deferred<{ entries: HistoryEntry[]; historyClearEpoch: number }>();
    const historyPort = makeHistoryPort({
      clear: vi.fn(() => req.promise),
    });
    render(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" historyPort={historyPort} />
        <FeedbackRegion id="history" />
      </FeedbackProvider>,
    );
    await screen.findByText("video.mp4");
    const page = document.querySelector<HTMLElement>(".mp-history-page") ?? document.body;
    fireEvent.contextMenu(page, { clientX: 40, clientY: 40 });
    const clearMenuItem = await screen.findByRole("menuitem", { name: zhCN.history.clearAll });
    fireEvent.click(clearMenuItem);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      expect(btn!.disabled).toBe(false);
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(screen.queryByText("video.mp4")).toBeNull();
      },
      fail: async () => {
        await act(async () => { req.reject({ code: "storage_failed" }); });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("video.mp4")).toBeTruthy();
      },
    });
  });

  it("lc128_history_delete_dialog_steps_aside", async () => {
    const req = deferred<{ entries: HistoryEntry[]; historyClearEpoch: number }>();
    const historyPort = makeHistoryPort({
      deleteEntries: vi.fn(() => req.promise),
    });
    render(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" historyPort={historyPort} />
        <FeedbackRegion id="history" />
      </FeedbackProvider>,
    );
    await screen.findByText("video.mp4");
    const removeBtn = screen.getByRole("button", { name: `${zhCN.history.removeFromHistory} video.mp4` });
    fireEvent.click(removeBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(screen.queryByText("video.mp4")).toBeNull();
      },
      fail: async () => {
        await act(async () => { req.reject({ code: "storage_failed" }); });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("video.mp4")).toBeTruthy();
      },
    });
  });

  it("lc128_organize_dialog_steps_aside", async () => {
    const startReq = deferred<{ runId: string }>();
    const plan = makeOrganizePlan();
    const port = {
      organizeStatus: vi.fn(async () => ({
        seq: 1,
        run: null,
        counts: { total: 0, done: 0, moved: 0, skipped: 0, failed: 0 },
        issues: [],
        issuesTotal: 0,
        undo: { total: 0, done: 0, failed: 0 },
        canUndo: false,
        currentName: null,
      })),
      onOrganizeProgress: vi.fn(async () => () => undefined),
      organizePlan: vi.fn(async () => plan),
      organizePlanPage: vi.fn(async () => ({ rows: [], nextCursor: null })),
      organizeStart: vi.fn(() => startReq.promise),
      organizeStop: vi.fn(async () => undefined),
      organizeResume: vi.fn(async () => ({ runId: "run-1" })),
      organizeUndo: vi.fn(async () => ({ runId: "undo-1" })),
    } as unknown as LibraryPort;
    function OwnerHarness() {
      const model = useOrganize(port, "s1", {
        listDirectory: vi.fn(async () => ({ items: [], nextCursor: null })),
        resolveFolder: vi.fn(async (id: string) => ({ name: id, path: `/${id}` })),
      });
      return (
        <>
          <button
            type="button"
            onClick={() => {
              void model.confirmSources([{ id: "src-1", name: "Inbox" }]);
              model.confirmDestination({ id: "dest-1", name: "Library" });
            }}
          >
            prepare
          </button>
          <OrganizeDialog model={model} />
        </>
      );
    }
    render(<OwnerHarness />);
    fireEvent.click(screen.getByText("prepare"));
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      expect(btn!.disabled).toBe(false);
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      fail: async () => {
        await act(async () => { startReq.reject({ code: "storage_failed" }); });
      },
      expectAfterFailure: () => {
        expect(document.querySelector("dialog[open], [role='dialog']")).not.toBeNull();
      },
    });
  });

  it("lc128_shares_revoke_steps_aside", async () => {
    const revokeReq = deferred<{ results: BatchItemResult[] }>();
    const share = makeShare("sh1", "Test Share");
    const port: SharePort = {
      list: vi.fn(async () => ({ items: [share], nextCursor: null, counts: { all: 1, active: 1, expired: 0 } })),
      copyLink: vi.fn(async () => ({ copied: true })),
      issueConfirmation: vi.fn(async () => ({ confirmationToken: "tok-revoke", shareIds: ["sh1"] })),
      revoke: vi.fn(() => revokeReq.promise),
      reconcile: vi.fn(async () => ({ status: "unresolved" as const, results: [] })),
    };
    render(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} onSessionChanged={vi.fn()} />
      </FeedbackProvider>,
    );
    const row = await screen.findByText("Test Share");
    fireEvent.click(row.closest("tr")!);
    const revokeHeaderBtn = screen.getAllByRole("button", { name: "取消分享" })[0]!;
    fireEvent.click(revokeHeaderBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      fail: async () => {
        await act(async () => {
          revokeReq.reject(new Error("network"));
        });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("Test Share")).toBeTruthy();
      },
    });
  });

  it("lc128_name_dialog_steps_aside", async () => {
    const createReq = deferred<{ status: "created"; entry: DriveEntry } | { status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => createReq.promise),
    } as unknown as DrivePort;
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>new-folder</button>
          <div data-testid="row-count">{state.items.length}</div>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("new-folder"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Photos" } });
    const confirmBtn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!;
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(screen.getByTestId("row-count").textContent).toBe("1");
      },
      fail: async () => {
        await act(async () => {
          createReq.resolve({ status: "name_conflict", suggestedName: "Photos (1)" });
        });
      },
      expectAfterFailure: () => {
        expect(screen.getByTestId("row-count").textContent).toBe("0");
        expect(screen.getByText(zhCN.files.nameTakenFolder)).toBeTruthy();
        expect(screen.getByText(zhCN.files.useSuggestedName("Photos (1)"))).toBeTruthy();
      },
    });
  });

  it("lc128_collection_delete_dialog_steps_aside", async () => {
    const deleteReq = deferred<DeletedCollectionSnapshot>();
    const port = makeCollectionsPort({
      deletePreview: vi.fn(async () => ({ descendants: 1, distinctItems: 3 })),
      delete: vi.fn(() => deleteReq.promise),
    });
    function Harness() {
      const [error, setError] = useState("");
      const deletion = useCollectionDeletion({
        hostedInLibrary: true,
        port,
        sessionId: "s1",
        tree: [sampleCollectionNode("c1", "片单A")],
        activeId: "c1",
        setActiveId: vi.fn(),
        refreshTree: vi.fn(async () => undefined),
        setSelected: vi.fn(),
        setError,
        onPublishFeedback: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => { void deletion.deleteCollection("c1").catch(() => undefined); }}>del</button>
          {deletion.deletePrompt ? (
            <CollectionDeleteDialog
              hostedInLibrary
              name={deletion.deletePrompt.node.name}
              preview={deletion.deletePrompt.preview}
              onCancel={() => deletion.setDeletePrompt(null)}
              onConfirm={() => { void deletion.confirmCollectionDelete(); }}
            />
          ) : null}
          {error ? <div data-testid="err">{error}</div> : null}
        </>
      );
    }
    render(<Harness />);
    fireEvent.click(screen.getByText("del"));
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      fail: async () => {
        await act(async () => { deleteReq.reject(new Error("db error")); });
      },
      expectAfterFailure: () => {
        expect(screen.getByTestId("err").textContent).toBeTruthy();
      },
    });
  });

  it("lc128_collection_move_dialog_steps_aside", async () => {
    const moveReq = deferred<void>();
    const onError = vi.fn();
    render(
      <CollectionTree
        hostedInLibrary
        tree={[sampleCollectionNode("c1", "片单A"), sampleCollectionNode("c2", "片单B")]}
        activeId="c1"
        expanded={[]}
        createRootRequest={0}
        onSelect={vi.fn()}
        onExpanded={vi.fn()}
        onCreate={vi.fn(async (name) => sampleCollectionNode("c-new", name))}
        onRename={vi.fn(async () => undefined)}
        onDelete={vi.fn(async () => undefined)}
        onMove={vi.fn(() => moveReq.promise)}
        onError={onError}
        onMembershipDrop={vi.fn(async () => undefined)}
      />,
    );
    const treeItem = screen.getByRole("treeitem", { name: /片单A/ });
    fireEvent.contextMenu(treeItem, { clientX: 20, clientY: 20 });
    const moveMenuItem = await screen.findByRole("menuitem", { name: zhCN.collections.moveTitle });
    fireEvent.click(moveMenuItem);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      fail: async () => {
        await act(async () => { moveReq.reject(new Error("move failed")); });
      },
      expectAfterFailure: () => {
        expect(onError).toHaveBeenCalledWith(zhCN.collections.moveFailedRetry);
      },
    });
  });

  it("lc128_collection_trash_dialog_steps_aside", async () => {
    const trashReq = deferred<{ outcome: string; entryId?: string }[]>();
    const moveToTrash = vi.fn(() => trashReq.promise);
    const port = makeCollectionsPort();
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    const trashBtn = await screen.findByRole("button", { name: zhCN.files.moveToTrash });
    fireEvent.click(trashBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(screen.queryByText("Keep.mp4")).toBeNull();
      },
      fail: async () => {
        await act(async () => { trashReq.reject(new Error("trash failed")); });
      },
      expectAfterFailure: () => {
        expect(screen.getByText("Keep.mp4")).toBeTruthy();
        expect(screen.getByText(zhCN.collections.trashFailed)).toBeTruthy();
      },
    });
  });
});

describe("LC-128 focused edge cases", () => {
  it("lc128_cleanup_double_press_runs_once", async () => {
    const req = deferred<{ entryId: string; name: string; outcome: "succeeded" }[]>();
    const moveToTrash = vi.fn(() => req.promise);
    const port = makeDuplicatesPort({
      moveToTrash,
      verify: vi.fn(async ({ entryIds }: { entryIds: string[] }) => entryIds.map((entryId) => ({
        entryId,
        exists: true,
        trashed: false,
        unverified: false,
        contentHash: "h-d2",
        sizeBytes: 1024,
      }))),
    });
    const group = sampleDuplicateGroup("d2");
    function Harness() {
      const state = useDuplicateCleanup(port, "s1", vi.fn());
      return (
        <button type="button" onClick={() => {
          void state.cleanup([group], new Set(["d2-keep"]), ["d2-drop"]);
          void state.cleanup([group], new Set(["d2-keep"]), ["d2-drop"]);
        }}>run-twice</button>
      );
    }
    render(<Harness />);
    fireEvent.click(screen.getByText("run-twice"));
    await waitFor(() => {
      expect(moveToTrash).toHaveBeenCalledTimes(1);
    });
    await act(async () => { req.resolve([{ entryId: "d2-drop", name: "d2-drop.bin", outcome: "succeeded" }]); });
  });

  it("lc128_name_dialog_two_creates_at_once", async () => {
    const req1 = deferred<{ status: "created"; entry: DriveEntry }>();
    const req2 = deferred<{ status: "created"; entry: DriveEntry }>();
    let call = 0;
    const createFolder = vi.fn(() => (++call === 1 ? req1.promise : req2.promise));
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder,
    } as unknown as DrivePort;
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <button type="button" onClick={() => { void nameDlg.submitName("One"); }}>submit-1</button>
          <button type="button" onClick={() => { void nameDlg.submitName("Two"); }}>submit-2</button>
          <div data-testid="rows">{state.items.map((item) => item.name).join(",")}</div>
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open"));
    fireEvent.click(screen.getByText("submit-1"));
    fireEvent.click(screen.getByText("open"));
    fireEvent.click(screen.getByText("submit-2"));
    expect(createFolder).toHaveBeenCalledTimes(2);
    expect(screen.getByTestId("rows").textContent).toContain("One");
    expect(screen.getByTestId("rows").textContent).toContain("Two");
    await act(async () => {
      req1.resolve({ status: "created", entry: { id: "id-1", name: "One", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false } });
      req2.resolve({ status: "created", entry: { id: "id-2", name: "Two", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false } });
    });
  });

  it("lc128_name_dialog_conflict_after_folder_change_notifies", async () => {
    const req = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => req.promise),
    } as unknown as DrivePort;
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <button type="button" onClick={() => updateFiles((prev) => ({ ...prev, parentId: "f2" }))}>leave-folder</button>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Taken" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("leave-folder"));
    await act(async () => {
      req.resolve({ status: "name_conflict", suggestedName: "Taken (1)" });
    });
    expect(screen.getByText(zhCN.files.nameCreateFailedNotice("Taken", zhCN.files.nameTakenFolder))).toBeTruthy();
    expect(document.querySelector("dialog[open], [role='dialog']")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: zhCN.files.viewAction }));
    await waitFor(() => {
      expect(document.querySelector("dialog[open], [role='dialog']")).not.toBeNull();
    });
    expect(screen.getByText(zhCN.files.useSuggestedName("Taken (1)"))).toBeTruthy();
  });

  it("lc128_name_dialog_conflict_when_page_inactive_notifies", async () => {
    const req = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => req.promise),
    } as unknown as DrivePort;
    function Harness() {
      const [active, setActive] = useState(true);
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        active,
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <button type="button" onClick={() => setActive(false)}>leave-page</button>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Away" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("leave-page"));
    await act(async () => {
      req.resolve({ status: "name_conflict", suggestedName: "Away (1)" });
    });
    expect(document.querySelector("dialog[open], [role='dialog']")).toBeNull();
    expect(screen.getByText(zhCN.files.nameCreateFailedNotice("Away", zhCN.files.nameTakenFolder))).toBeTruthy();
    expect(screen.getByRole("button", { name: zhCN.files.viewAction })).toBeTruthy();
  });

  it("lc128_name_dialog_conflict_when_other_dialog_open_notifies", async () => {
    const req = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => req.promise),
    } as unknown as DrivePort;
    function Harness() {
      const [otherOpen, setOtherOpen] = useState(false);
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <button type="button" onClick={() => setOtherOpen(true)}>open-other</button>
          {otherOpen ? <div role="dialog" aria-label="other-dialog">other</div> : null}
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Blocked" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("open-other"));
    await act(async () => {
      req.resolve({ status: "name_conflict", suggestedName: "Blocked (1)" });
    });
    expect(screen.getByText(zhCN.files.nameCreateFailedNotice("Blocked", zhCN.files.nameTakenFolder))).toBeTruthy();
    expect(screen.queryByText(zhCN.files.useSuggestedName("Blocked (1)"))).toBeNull();
  });

  it.each(["s1", "s2"])("lc128_name_dialog_conflict_when_unmounted_notifies_without_view, signed in then: %s", async (later) => {
    const sessionIdRef = { current: "s1" };
    const req = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => req.promise),
    } as unknown as DrivePort;
    const mountedRef = { current: true };
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
        </>
      );
    }
    function Shell() {
      const [shown, setShown] = useState(true);
      return (
        <FeedbackProvider>
          <ActiveSessionProvider sessionIdRef={sessionIdRef}>
          <button type="button" onClick={() => { mountedRef.current = false; setShown(false); }}>unmount-owner</button>
          {shown ? <Harness /> : null}
          <FeedbackRegion id="app" />
          </ActiveSessionProvider>
        </FeedbackProvider>
      );
    }
    render(<Shell />);
    fireEvent.click(screen.getByText("open"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Gone" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("unmount-owner"));
    sessionIdRef.current = later;
    await act(async () => {
      req.resolve({ status: "name_conflict", suggestedName: "Gone (1)" });
    });
    // Another account never reads what was refused to this one.
    expect(screen.queryAllByText(zhCN.files.nameCreateFailedNotice("Gone", zhCN.files.nameTakenFolder))).toHaveLength(later === "s1" ? 1 : 0);
    expect(screen.queryByRole("button", { name: zhCN.files.viewAction })).toBeNull();
  });

  it("lc128_collection_trash_partial_restores_failed", async () => {
    const req = deferred<{ outcome: string; entryId?: string }[]>();
    const moveToTrash = vi.fn(() => req.promise);
    const port = makeCollectionsPort();
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash }}
          onPublishFeedback={vi.fn()}
        />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    const trashBtn = await screen.findByRole("button", { name: zhCN.files.moveToTrash });
    fireEvent.click(trashBtn);
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(confirmBtn);
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("Keep.mp4")).toBeNull();
    expect(moveToTrash).toHaveBeenCalledTimes(1);
    await act(async () => {
      req.resolve([{ entryId: "e1", outcome: "failed" }]);
    });
    await waitFor(() => {
      expect(screen.getByText("Keep.mp4")).toBeTruthy();
    });
  });

  it("lc128_collection_trash_overlapping_batches_first_fails_second_succeeds", async () => {
    const req1 = deferred<{ outcome: string; entryId?: string }[]>();
    const req2 = deferred<{ outcome: string; entryId?: string }[]>();
    let call = 0;
    const moveToTrash = vi.fn(() => (++call === 1 ? req1.promise : req2.promise));
    const listItems = vi.fn(async () => {
      if (call >= 2) {
        return [{ entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Keep.mp4") }];
      }
      return [
        { entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Keep.mp4") },
        { entryId: "e2", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e2", "Gone.mp4") },
      ];
    });
    const port = makeCollectionsPort({ listItems });
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");

    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("Keep.mp4")).toBeNull();

    fireEvent.click(screen.getByText("Gone.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Gone.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("Gone.mp4")).toBeNull();
    expect(moveToTrash).toHaveBeenCalledTimes(2);

    await act(async () => { req1.reject(new Error("first failed")); });
    await waitFor(() => {
      expect(screen.getByText("Keep.mp4")).toBeTruthy();
      expect(screen.queryByText("Gone.mp4")).toBeNull();
    });
    await act(async () => { req2.resolve([{ entryId: "e2", outcome: "succeeded" }]); });
    await waitFor(() => {
      expect(screen.getByText("Keep.mp4")).toBeTruthy();
      expect(screen.queryByText("Gone.mp4")).toBeNull();
    });
  });

  it("lc128_collection_trash_failure_after_leaving_collection_notifies", async () => {
    const req = deferred<{ outcome: string; entryId?: string }[]>();
    const port = makeCollectionsPort();
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => req.promise) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtns = await waitFor(() => {
      const nodes = document.querySelectorAll<HTMLButtonElement>(".mp-collection-tree-name");
      expect(nodes.length).toBeGreaterThanOrEqual(2);
      return nodes;
    });
    fireEvent.click(treeBtns[0]!);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    fireEvent.click(treeBtns[1]!);
    await act(async () => { req.reject(new Error("trash failed")); });
    await waitFor(() => {
      expect(screen.getByText(zhCN.collections.trashFailedCount(1, zhCN.collections.trashFailed))).toBeTruthy();
    });
  });

  it("lc128_collection_trash_failure_when_page_inactive_notifies", async () => {
    const req = deferred<{ outcome: string; entryId?: string }[]>();
    const port = makeCollectionsPort();
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    const { rerender } = render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          active
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => req.promise) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    rerender(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          active={false}
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => req.promise) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => { req.reject(new Error("trash failed")); });
    await waitFor(() => {
      expect(screen.getByText(zhCN.collections.trashFailedCount(1, zhCN.collections.trashFailed))).toBeTruthy();
    });
  });

  it("lc128_collection_trash_refresh_failure_after_success_not_reported_as_move_failure", async () => {
    const req = deferred<{ outcome: string; entryId?: string }[]>();
    let moved = false;
    const port = makeCollectionsPort({
      listItems: vi.fn(async () => {
        if (moved) throw new Error("refresh failed");
        return [{ entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Keep.mp4") }];
      }),
    });
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, "Keep.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => { moved = true; return req.promise; }) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    await act(async () => { req.resolve([{ entryId: "e1", outcome: "succeeded" }]); });
    await waitFor(() => {
      expect(screen.queryByText(zhCN.collections.trashFailed)).toBeNull();
      expect(screen.queryByText(zhCN.collections.trashPartialFailed)).toBeNull();
    });
  });

  it("lc128_bubble_overlapping_batches_first_fails_second_succeeds", async () => {
    const req1 = deferred<void>();
    const req2 = deferred<void>();
    let call = 0;
    const removeRecords = vi.fn(() => (++call === 1 ? req1.promise : req2.promise));
    const onError = vi.fn();
    render(
      <FloatingBubble
        sessionId="s1"
        summary={makeBubbleSummary([{ id: "t1", name: "first.bin" }, { id: "t2", name: "second.bin" }])}
        transferPort={{ removeRecords }}
        onOpenCreate={vi.fn()}
        onOpenFull={vi.fn()}
        onOpenFailed={vi.fn()}
        onError={onError}
      />,
    );
    const ball = screen.getByRole("button", { name: zhCN.bubble.ariaLabel(2) });
    fireEvent.pointerEnter(ball.closest(".mp-bubble-anchor")!, { pointerType: "mouse" });
    await screen.findByText("first.bin");

    fireEvent.click(screen.getByRole("button", { name: zhCN.bubble.removeItem("first.bin") }));
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("first.bin")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: zhCN.bubble.removeItem("second.bin") }));
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("second.bin")).toBeNull();
    expect(removeRecords).toHaveBeenCalledTimes(2);

    await act(async () => { req1.reject(new Error("boom")); });
    await waitFor(() => {
      expect(screen.getByText("first.bin")).toBeTruthy();
      expect(screen.queryByText("second.bin")).toBeNull();
    });
    await act(async () => { req2.resolve(); });
    await waitFor(() => {
      expect(screen.getByText("first.bin")).toBeTruthy();
      expect(screen.queryByText("second.bin")).toBeNull();
    });
  });

  it("lc128_shares_revoke_overlapping_batches_first_fails_second_succeeds", async () => {
    const req1 = deferred<{ results: BatchItemResult[] }>();
    const req2 = deferred<{ results: BatchItemResult[] }>();
    let revokeCall = 0;
    let issueCall = 0;
    const share1 = makeShare("sh1", "Share One");
    const share2 = makeShare("sh2", "Share Two");
    const port: SharePort = {
      list: vi.fn(async () => ({ items: [share1, share2], nextCursor: null, counts: { all: 2, active: 2, expired: 0 } })),
      copyLink: vi.fn(async () => ({ copied: true })),
      issueConfirmation: vi.fn(async ({ shareIds }) => ({ confirmationToken: `tok-${++issueCall}`, shareIds })),
      revoke: vi.fn(() => (++revokeCall === 1 ? req1.promise : req2.promise)),
      reconcile: vi.fn(async () => ({ status: "unresolved" as const, results: [] })),
    };
    render(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} onSessionChanged={vi.fn()} />
        <FeedbackRegion id="shares" />
      </FeedbackProvider>,
    );
    await screen.findByText("Share One");

    fireEvent.click(screen.getByText("Share One").closest("tr")!);
    fireEvent.click(screen.getAllByRole("button", { name: "取消分享" })[0]!);
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("Share One")).toBeNull();

    fireEvent.click(screen.getByText("Share Two").closest("tr")!);
    fireEvent.click(screen.getAllByRole("button", { name: "取消分享" })[0]!);
    fireEvent.click(await waitForConfirmButton());
    expect(document.querySelector("dialog[open]")).toBeNull();
    expect(screen.queryByText("Share Two")).toBeNull();
    expect(port.revoke).toHaveBeenCalledTimes(2);

    await act(async () => { req1.reject(new Error("fail one")); });
    await waitFor(() => {
      expect(screen.getByText("Share One")).toBeTruthy();
      expect(screen.queryByText("Share Two")).toBeNull();
    });
    await act(async () => { req2.resolve({ results: [{ entryId: "sh2", name: "Share Two", outcome: "succeeded" }] }); });
    await waitFor(() => {
      expect(screen.getByText("Share One")).toBeTruthy();
      expect(screen.queryByText("Share Two")).toBeNull();
    });
  });

  it("lc128_collection_trash_keeps_moved_hidden_until_refresh_ends", async () => {
    const trashReq = deferred<{ outcome: string; entryId?: string }[]>();
    const refreshReq = deferred<{ entryId: string; addedAtMs: number; entry: DriveEntry }[]>();
    let moved = false;
    let postMoveRefreshCalls = 0;
    const port = makeCollectionsPort({
      listItems: vi.fn(() => {
        if (moved) {
          postMoveRefreshCalls += 1;
          return refreshReq.promise;
        }
        return Promise.resolve([
          { entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Keep.mp4") },
          { entryId: "e2", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e2", "Gone.mp4") },
        ]);
      }),
    });
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, entryId === "e1" ? "Keep.mp4" : "Gone.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => { moved = true; return trashReq.promise; }) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Keep.mp4");
    fireEvent.click(screen.getByText("Keep.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Keep.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    expect(screen.queryByText("Keep.mp4")).toBeNull();

    // Move finishes while refreshItems is still hanging: item must stay hidden.
    await act(async () => { trashReq.resolve([{ entryId: "e1", outcome: "succeeded" }]); });
    await waitFor(() => { expect(postMoveRefreshCalls).toBeGreaterThanOrEqual(1); });
    expect(screen.queryByText("Keep.mp4")).toBeNull();

    await act(async () => {
      refreshReq.resolve([{ entryId: "e2", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e2", "Gone.mp4") }]);
    });
    await waitFor(() => {
      expect(screen.queryByText("Keep.mp4")).toBeNull();
      expect(screen.getByText("Gone.mp4")).toBeTruthy();
    });
  });

  it("lc128_collection_trash_last_item_updates_head_tree_empty_and_selection", async () => {
    const trashReq = deferred<{ outcome: string; entryId?: string }[]>();
    const port = makeCollectionsPort({
      listTree: vi.fn(async () => [{ ...sampleCollectionNode("c1", "片单A"), itemCount: 1, directItemCount: 1 }]),
      listItems: vi.fn(async () => [
        { entryId: "e1", addedAtMs: 1_700_000_000_000, entry: makeDriveEntry("e1", "Only.mp4") },
      ]),
    });
    const drivePort = {
      getEntry: vi.fn(async ({ entryId }: { entryId: string }) => ({
        ...makeDriveEntry(entryId, "Only.mp4"),
        locationPath: [],
      })),
    };
    render(
      <FeedbackProvider>
        <CollectionsPage
          hostedInLibrary
          port={port}
          sessionId="s1"
          drivePort={drivePort}
          trashPort={{ moveToTrash: vi.fn(() => trashReq.promise) }}
          onPublishFeedback={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const treeBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>(".mp-collection-tree-name");
      expect(btn).not.toBeNull();
      return btn!;
    });
    fireEvent.click(treeBtn);
    await screen.findByText("Only.mp4");
    fireEvent.click(screen.getByText("Only.mp4").closest("[role='option'], tr, .mp-file-row") ?? screen.getByText("Only.mp4"));
    fireEvent.click(await screen.findByRole("button", { name: zhCN.files.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());

    expect(screen.queryByText("Only.mp4")).toBeNull();
    expect(document.querySelector(".mp-cinema-meta")?.textContent).toBe("0 项");
    expect(document.querySelector(".mp-collection-count")).toBeNull();
    expect(screen.getByText("这个片单还是空的")).toBeTruthy();
    expect(document.querySelector(".mp-selection-bar")?.getAttribute("data-open")).toBe("false");
  });

  it("lc128_name_dialog_create_from_other_folder_does_not_add_row_here", async () => {
    const req1 = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const req2 = deferred<{ status: "created"; entry: DriveEntry }>();
    let call = 0;
    const announce = vi.fn();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      createFolder: vi.fn(() => (++call === 1 ? req1.promise : req2.promise)),
    } as unknown as DrivePort;
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1" }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce,
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("create")}>open</button>
          <button type="button" onClick={() => updateFiles((prev) => ({ ...prev, parentId: "f2", items: [] }))}>leave-folder</button>
          <div data-testid="rows">{state.items.map((item) => item.name).join(",")}</div>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "create"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open"));
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "Taken" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("leave-folder"));
    await act(async () => {
      req1.resolve({ status: "name_conflict", suggestedName: "Taken (1)" });
    });
    fireEvent.click(screen.getByRole("button", { name: zhCN.files.viewAction }));
    await waitFor(() => {
      expect(document.querySelector("dialog[open], [role='dialog']")).not.toBeNull();
    });
    fireEvent.change(screen.getByLabelText(zhCN.files.folderNameLabel), { target: { value: "NewInF1" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);

    // Must not appear in f2 while pending.
    expect(screen.getByTestId("rows").textContent).toBe("");
    await act(async () => {
      req2.resolve({
        status: "created",
        entry: { id: "id-new", name: "NewInF1", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false },
      });
    });
    expect(screen.getByTestId("rows").textContent).toBe("");
    expect(announce).toHaveBeenCalledWith("已新建「NewInF1」");
  });

  it("lc128_name_dialog_refused_rename_notice_uses_original_name", async () => {
    const req = deferred<{ status: "name_conflict"; suggestedName: string | null }>();
    const drivePort = {
      listDirectory: vi.fn(async () => ({ entries: [], nextCursor: null })),
      renameEntry: vi.fn(() => req.promise),
    } as unknown as DrivePort;
    const oldEntry = makeDriveEntry("e1", "OldName.mp4");
    function Harness() {
      const [state, setState] = useState<FilesState>(() => ({ ...createInitialFilesState("s1"), parentId: "f1", items: [oldEntry] }));
      const stateRef = useRef(state);
      stateRef.current = state;
      const mountedRef = useRef(true);
      const updateFiles = (updater: (prev: FilesState) => FilesState) => {
        setState((prev) => {
          const next = updater(prev);
          stateRef.current = next;
          return next;
        });
      };
      const nameDlg = useNameDialog({
        sessionId: "s1",
        drivePort,
        stateRef,
        mountedRef,
        updateFiles,
        announce: vi.fn(),
        finishBatch: vi.fn(),
        handleWriteError: vi.fn(),
      });
      return (
        <>
          <button type="button" onClick={() => nameDlg.openNameDialog("rename", oldEntry)}>open-rename</button>
          <button type="button" onClick={() => updateFiles((prev) => ({ ...prev, parentId: "f2" }))}>leave-folder</button>
          <NameDialog
            open={nameDlg.nameDialog !== null}
            mode={nameDlg.nameDialog?.mode ?? "rename"}
            initialValue={nameDlg.nameDialog?.initialValue ?? ""}
            draftValue={nameDlg.nameDialog?.draftValue}
            errorText={nameDlg.nameError}
            suggestion={nameDlg.nameSuggestion}
            blocked={nameDlg.nameBlocked}
            onDraftChange={nameDlg.reportNameDraft}
            onClose={() => nameDlg.setNameDialog(null)}
            onSubmit={(val) => { void nameDlg.submitName(val); }}
          />
          <FeedbackRegion id="app" />
        </>
      );
    }
    render(<FeedbackProvider><Harness /></FeedbackProvider>);
    fireEvent.click(screen.getByText("open-rename"));
    fireEvent.change(screen.getByLabelText(zhCN.files.newNameLabel), { target: { value: "TypedName.mp4" } });
    fireEvent.click(document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]")!);
    fireEvent.click(screen.getByText("leave-folder"));
    await act(async () => {
      req.resolve({ status: "name_conflict", suggestedName: "TypedName (1).mp4" });
    });
    expect(screen.getByText(zhCN.files.nameRenameFailedNotice("OldName.mp4", zhCN.files.nameTakenFile))).toBeTruthy();
  });

  it("lc128_shares_revoke_failure_when_inactive_notifies_app_region", async () => {
    const revokeReq = deferred<{ results: BatchItemResult[] }>();
    const share = makeShare("sh1", "Test Share");
    const port: SharePort = {
      list: vi.fn(async () => ({ items: [share], nextCursor: null, counts: { all: 1, active: 1, expired: 0 } })),
      copyLink: vi.fn(async () => ({ copied: true })),
      issueConfirmation: vi.fn(async () => ({ confirmationToken: "tok-revoke", shareIds: ["sh1"] })),
      revoke: vi.fn(() => revokeReq.promise),
      reconcile: vi.fn(async () => ({ status: "unresolved" as const, results: [] })),
    };
    const { rerender } = render(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} active onSessionChanged={vi.fn()} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const row = await screen.findByText("Test Share");
    fireEvent.click(row.closest("tr")!);
    fireEvent.click(screen.getAllByRole("button", { name: "取消分享" })[0]!);
    fireEvent.click(await waitForConfirmButton());
    rerender(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} active={false} onSessionChanged={vi.fn()} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => {
      revokeReq.reject(new Error("network"));
    });
    await waitFor(() => {
      expect(screen.getByText(/1 个分享没有取消：/)).toBeTruthy();
    });
  });

  it("lc128_shares_revoke_invalidated_when_inactive_notifies_app_region", async () => {
    const revokeReq = deferred<{ results: BatchItemResult[] }>();
    const share = makeShare("sh1", "Test Share");
    const port: SharePort = {
      list: vi.fn(async () => ({ items: [share], nextCursor: null, counts: { all: 1, active: 1, expired: 0 } })),
      copyLink: vi.fn(async () => ({ copied: true })),
      issueConfirmation: vi.fn(async () => ({ confirmationToken: "tok-revoke", shareIds: ["sh1"] })),
      revoke: vi.fn(() => revokeReq.promise),
      reconcile: vi.fn(async () => ({ status: "unresolved" as const, results: [] })),
    };
    const { rerender } = render(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} active onSessionChanged={vi.fn()} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    const row = await screen.findByText("Test Share");
    fireEvent.click(row.closest("tr")!);
    fireEvent.click(screen.getAllByRole("button", { name: "取消分享" })[0]!);
    fireEvent.click(await waitForConfirmButton());
    rerender(
      <FeedbackProvider>
        <SharesPage port={port} sessionId="s1" contentRevision={0} active={false} onSessionChanged={vi.fn()} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => {
      revokeReq.reject({ code: "confirmation_invalidated", messageKey: "share.confirmation_invalidated" });
    });
    await waitFor(() => {
      expect(screen.getByText(/1 个分享没有取消：/)).toBeTruthy();
    });
    expect(document.querySelector("dialog[open], [role='dialog']")).toBeNull();
  });

  it("lc128_history_delete_failure_when_inactive_notifies_app_region", async () => {
    const req = deferred<{ entries: HistoryEntry[]; historyClearEpoch: number }>();
    const historyPort = makeHistoryPort({
      deleteEntries: vi.fn(() => req.promise),
    });
    const { rerender } = render(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" active historyPort={historyPort} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await screen.findByText("video.mp4");
    fireEvent.click(screen.getByRole("button", { name: `${zhCN.history.removeFromHistory} video.mp4` }));
    fireEvent.click(await waitForConfirmButton());
    rerender(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" active={false} historyPort={historyPort} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => { req.reject({ code: "storage_failed" }); });
    await waitFor(() => {
      const appRegion = document.querySelector<HTMLElement>('[data-feedback-region="app"]');
      expect(appRegion).not.toBeNull();
      expect(appRegion!.textContent).toContain(zhCN.history.deleteFailedNotice);
    });
  });

  it("lc128_history_clear_invalidated_when_inactive_notifies_app_region", async () => {
    const req = deferred<{ entries: HistoryEntry[]; historyClearEpoch: number }>();
    const historyPort = makeHistoryPort({
      clear: vi.fn(() => req.promise),
    });
    const { rerender } = render(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" active historyPort={historyPort} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await screen.findByText("video.mp4");
    const page = document.querySelector<HTMLElement>(".mp-history-page") ?? document.body;
    fireEvent.contextMenu(page, { clientX: 40, clientY: 40 });
    fireEvent.click(await screen.findByRole("menuitem", { name: zhCN.history.clearAll }));
    const confirmBtn = await waitFor(() => {
      const btn = document.querySelector<HTMLButtonElement>("button[data-dialog-confirm]");
      expect(btn).not.toBeNull();
      expect(btn!.disabled).toBe(false);
      return btn!;
    });
    fireEvent.click(confirmBtn);
    rerender(
      <FeedbackProvider>
        <HistoryPage sessionId="s1" active={false} historyPort={historyPort} />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => { req.reject({ code: "confirmation_invalidated" }); });
    await waitFor(() => {
      const appRegion = document.querySelector<HTMLElement>('[data-feedback-region="app"]');
      expect(appRegion).not.toBeNull();
      expect(appRegion!.textContent).toContain(zhCN.history.clearFailedNotice);
    });
    expect(document.querySelector("dialog[open], [role='dialog']")).toBeNull();
  });

  it("lc128_duplicates_cleanup_failure_when_inactive_notifies_app_region", async () => {
    const req = deferred<{ entryId: string; name: string; outcome: "succeeded" | "failed" | "unknown" }[]>();
    const group = sampleDuplicateGroup("d1");
    const port = makeDuplicatesPort({
      find: vi.fn(async () => ({ ...EMPTY_DUPLICATES, groups: [group] })),
      moveToTrash: vi.fn(() => req.promise),
    });
    const { rerender } = render(
      <FeedbackProvider>
        <DuplicatesView
          port={port}
          drivePort={{}}
          sessionId="s1"
          scope={{ kind: "all" }}
          active
          onBack={vi.fn()}
          onContentRevision={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await screen.findByText("d1-drop.bin");
    fireEvent.click(screen.getByRole("button", { name: zhCN.duplicates.moveToTrash }));
    fireEvent.click(await waitForConfirmButton());
    rerender(
      <FeedbackProvider>
        <DuplicatesView
          port={port}
          drivePort={{}}
          sessionId="s1"
          scope={{ kind: "all" }}
          active={false}
          onBack={vi.fn()}
          onContentRevision={vi.fn()}
        />
        <FeedbackRegion id="app" />
      </FeedbackProvider>,
    );
    await act(async () => {
      req.resolve([{ entryId: "d1-drop", name: "d1-drop.bin", outcome: "failed" }]);
    });
    await waitFor(() => {
      const appRegion = document.querySelector<HTMLElement>('[data-feedback-region="app"]');
      expect(appRegion).not.toBeNull();
      expect(appRegion!.textContent).toContain(zhCN.duplicates.cleanupNotice(0, 0, 1, 0, 0));
    });
  });
});
