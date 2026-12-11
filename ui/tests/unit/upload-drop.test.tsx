import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import type {
  DropPort, UploadDragPhase, UploadDroppedEvent,
} from "../../src/features/uploads";
import { port as searchPortFixture } from "./search-helpers";
import { port as transferPort } from "./transfer-fixture";

const session = { sessionId: "session-1", accountLabel: "Synthetic" };

const candidate = (id: string, name: string): UploadCandidate => ({
  sourceGrantId: id, kind: "file", displayName: name, relativeDir: "",
  fileCount: 1, totalBytes: 1024, emptyDirectoryCount: 0,
});

const folderEntry = {
  id: "folder-1", name: "旅行照片", kind: "folder" as const, category: "folder" as const,
  sizeBytes: null, modifiedAt: "2026-11-20T09:00:00+08:00", starred: false,
};

function dropHarness() {
  let onPhase: ((phase: UploadDragPhase) => void) | null = null;
  let onDropped: ((event: UploadDroppedEvent) => void) | null = null;
  const takeDroppedSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [] });
  const dropPort: DropPort = {
    subscribeUploadDrag(cb) { onPhase = cb; return () => { onPhase = null; }; },
    subscribeUploadDropped(cb) { onDropped = cb; return () => { onDropped = null; }; },
    takeDroppedSources,
  };
  return {
    dropPort,
    takeDroppedSources,
    phase: (p: UploadDragPhase) => act(() => { onPhase?.(p); }),
    // Host order (TRF-DD02): the Drop event emits `leave`, then `upload_dropped`.
    dropped: (event: UploadDroppedEvent) => act(() => { onPhase?.("leave"); onDropped?.(event); }),
  };
}

function workspace(options: {
  uploadPort?: UploadPort;
  dropPort?: DropPort;
  withTrash?: boolean;
  withSearch?: boolean;
  withFacets?: boolean;
} = {}) {
  let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const sessionControl = {
    attach: vi.fn((callback: typeof publish) => { publish = callback; return () => undefined; }),
    retryLogout: vi.fn(),
  };
  const view = render(<App
    sessionPort={{ startLogin: vi.fn(), submitLoginCode: vi.fn(), cancelLogin: vi.fn(), logout: vi.fn() }}
    sessionControl={sessionControl} windowLabel="workspace"
    uploadPort={options.uploadPort}
    dropPort={options.dropPort}
    canListTrash={options.withTrash}
    trashPort={options.withTrash ? {
      list: vi.fn(async () => ({ items: [], nextCursor: null })),
      restore: vi.fn(),
      move: vi.fn(),
      deletePermanently: vi.fn(),
      empty: vi.fn(),
      issueConfirmation: vi.fn(),
      reconcileMutation: vi.fn(),
    } as never : undefined}
    searchPort={options.withSearch ? searchPortFixture() : undefined}
    drivePort={{
      listDirectory: vi.fn(async (input: { parentId?: string | null }) =>
        input.parentId === "folder-1"
          ? { items: [], nextCursor: null }
          : { items: [folderEntry], nextCursor: null }),
      listFacet: options.withFacets ? vi.fn(async () => ({ items: [], nextCursor: null })) : undefined,
      getEntry: vi.fn(async () => ({ ...folderEntry, path: [] })) as never,
      listFolders: vi.fn(async () => ({ items: [], nextCursor: null })),
    }}
    transferPort={transferPort()} />);
  act(() => publish({ phase: "authenticated", session }));
  return view;
}

it("drop overlay shows on native drag-over and hides on leave", async () => {
  const drop = dropHarness();
  const view = workspace({ dropPort: drop.dropPort });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.phase("over");
  await waitFor(() => expect(document.querySelector(".mp-drop-overlay")).not.toBeNull());
  expect(screen.getByText("松开以上传到「全部文件」")).toBeVisible();
  expect(screen.getByText("文件夹会连同里面的文件一起上传")).toBeVisible();
  drop.phase("leave");
  await waitFor(() => expect(document.querySelector(".mp-drop-overlay")).toBeNull());
  view.unmount();
});

it("drop overlay stays hidden on the trash, search and recent pages", async () => {
  const drop = dropHarness();
  const view = workspace({
    dropPort: drop.dropPort, withTrash: true, withSearch: true, withFacets: true,
  });
  await screen.findByRole("heading", { name: "全部文件" });
  // Trash page.
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "回收站" }));
  await screen.findByRole("heading", { name: "回收站" });
  drop.phase("over");
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  drop.dropped({ dropId: "late" });
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();
  // Recent facet page.
  await userEvent.click(screen.getByRole("button", { name: "最近添加" }));
  await waitFor(() => expect(drop.takeDroppedSources).not.toHaveBeenCalled());
  drop.phase("over");
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  // Search results page.
  const field = screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await userEvent.type(field, "海边{Enter}");
  await waitFor(() => expect(drop.takeDroppedSources).not.toHaveBeenCalled());
  drop.phase("over");
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  view.unmount();
});

it("internal HTML5 row drags never show the overlay (UPL-PR-9)", async () => {
  const drop = dropHarness();
  const view = workspace({ dropPort: drop.dropPort });
  await screen.findByRole("heading", { name: "全部文件" });
  const row = await screen.findByText("旅行照片");
  const rowElement = row.closest('[role="option"], tr, li, [data-entry-id]') ?? (row as HTMLElement);
  fireEvent.dragStart(rowElement, { dataTransfer: { setData: vi.fn() } });
  fireEvent.dragOver(rowElement, { dataTransfer: { setData: vi.fn() } });
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  view.unmount();
});

it("native drop enqueues straight into the current folder and toasts", async () => {
  const drop = dropHarness();
  drop.takeDroppedSources.mockResolvedValue({
    cancelled: false,
    candidates: [candidate("g1", "拖入A.pdf"), candidate("g2", "拖入B.pdf"), candidate("g3", "拖入C.pdf")],
  });
  const enqueueUpload = vi.fn().mockResolvedValue({
    requestId: "r1", acceptedCount: 3, rejectedCount: 0, expandedFileCount: 3, emptyDirectoryCount: 0,
    items: [candidate("g1", "拖入A.pdf"), candidate("g2", "拖入B.pdf"), candidate("g3", "拖入C.pdf")]
      .map((item) => ({ candidate: item, uploadId: `u-${item.sourceGrantId}`, errorCode: null, emptyDirectory: false })),
  });
  const view = workspace({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });
  await userEvent.dblClick(await screen.findByText("旅行照片"));
  await waitFor(() => expect(screen.getByRole("heading", { name: "旅行照片" })).toBeVisible());
  drop.phase("over");
  await waitFor(() => expect(document.querySelector(".mp-drop-overlay")).not.toBeNull());
  expect(screen.getByText("松开以上传到「旅行照片」")).toBeVisible();
  drop.dropped({ dropId: "d1" });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  expect(drop.takeDroppedSources).toHaveBeenCalledWith({ expectedSessionId: session.sessionId, dropId: "d1" });
  expect(enqueueUpload).toHaveBeenCalledWith({
    expectedSessionId: session.sessionId,
    requestId: expect.any(String),
    targetFolderId: "folder-1",
    sourceGrantIds: ["g1", "g2", "g3"],
  });
  const toast = await screen.findByRole("status");
  expect(toast).toHaveTextContent("已添加 3 个上传");
  expect(within(toast).getByRole("button", { name: "查看" })).toBeVisible();
  view.unmount();
});

it("over-limit drop error falls back to the upload error state without enqueueing", async () => {
  const drop = dropHarness();
  const enqueueUpload = vi.fn();
  const view = workspace({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.dropped({
    dropId: "",
    error: { code: "upload_limit_exceeded", messageKey: "upload.limit_exceeded", retry: "none" },
  });
  expect(await screen.findByText("所选文件或目录超出本次上传上限。")).toBeVisible();
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();
  expect(enqueueUpload).not.toHaveBeenCalled();
  view.unmount();
});

it("enqueue failure opens the upload error state", async () => {
  const drop = dropHarness();
  drop.takeDroppedSources.mockResolvedValue({
    cancelled: false, candidates: [candidate("g1", "拖入A.pdf")],
  });
  const enqueueUpload = vi.fn().mockRejectedValue(
    { code: "upload_limit_exceeded", messageKey: "upload.limit_exceeded", retry: "none" },
  );
  const view = workspace({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.dropped({ dropId: "d2" });
  expect(await screen.findByText("所选文件或目录超出本次上传上限。")).toBeVisible();
  expect(document.querySelector(".mp-drop-overlay")).toBeNull();
  view.unmount();
});
