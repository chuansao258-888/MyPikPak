import { readFileSync } from "node:fs";
import path from "node:path";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type { UploadCandidate, UploadPort } from "../../src/features/uploads";
import type {
  DropPort, UploadDragEvent, UploadDragPhase, UploadDroppedEvent,
} from "../../src/features/uploads";
import { port as searchPortFixture } from "./search-helpers";
import { port as transferPort } from "./transfer-fixture";

const session = { sessionId: "session-1", accountLabel: "Synthetic" };

// UPL-R2: the ring must never blur or glass over the files; assert the shipped rule itself.
const DROP_CSS = readFileSync(
  path.join(import.meta.dirname, "../../src/features/uploads/upload-drop.css"), "utf8",
);
function ringRule(): string {
  const start = DROP_CSS.indexOf(".mp-drop-ring {");
  expect(start).toBeGreaterThanOrEqual(0);
  return DROP_CSS.slice(start, DROP_CSS.indexOf("}", start));
}

const candidate = (id: string, name: string): UploadCandidate => ({
  sourceGrantId: id, kind: "file", displayName: name, relativeDir: "",
  fileCount: 1, totalBytes: 1024, emptyDirectoryCount: 0,
});

const folderEntry = {
  id: "folder-1", name: "旅行照片", kind: "folder" as const, category: "folder" as const,
  sizeBytes: null, modifiedAt: "2026-11-20T09:00:00+08:00", starred: false,
};

function dropHarness() {
  let onDrag: ((event: UploadDragEvent) => void) | null = null;
  let onDropped: ((event: UploadDroppedEvent) => void) | null = null;
  let seq = 0;
  const takeDroppedSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [] });
  const dropPort: DropPort = {
    subscribeUploadDrag(cb) { onDrag = cb; return () => { onDrag = null; }; },
    subscribeUploadDropped(cb) { onDropped = cb; return () => { onDropped = null; }; },
    takeDroppedSources,
  };
  return {
    dropPort,
    takeDroppedSources,
    phase: (p: UploadDragPhase, dropToken?: string) => act(() => { onDrag?.(dropToken ? { phase: p, dropToken } : { phase: p }); }),
    // Host order (TRF-DD02/LC-134): emit `drop` with its token, then `upload_dropped`.
    dropped: (event: Omit<UploadDroppedEvent, "dropToken"> & { dropToken?: string }) => act(() => {
      const dropToken = event.dropToken ?? `tok-${++seq}`;
      onDrag?.({ phase: "drop", dropToken });
      onDropped?.({ ...event, dropToken });
    }),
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

it("drop ring and capsule show on native drag-over and hide on leave (UPL-R2)", async () => {
  const drop = dropHarness();
  const view = workspace({ dropPort: drop.dropPort });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.phase("over");
  await waitFor(() => expect(document.querySelector(".mp-drop-ring")).not.toBeNull());
  const ring = document.querySelector(".mp-drop-ring") as HTMLElement;
  expect(ring.closest(".mp-scroll-wrap")).not.toBeNull();
  expect(ring.getAttribute("aria-hidden")).toBe("true");
  const pill = screen.getByRole("status");
  expect(pill).toHaveClass("mp-drop-pill");
  expect(pill).toHaveTextContent("松开以上传到「全部文件」");
  // TRF-DD04: the files stay visible — the ring rule carries no blur/glass over the content.
  expect(ringRule()).not.toMatch(/backdrop-filter|surface-glass/);
  expect(screen.getByText("旅行照片")).toBeVisible();
  drop.phase("leave");
  await waitFor(() => expect(document.querySelector(".mp-drop-ring")).toBeNull());
  expect(document.querySelector(".mp-drop-pill")).toBeNull();
  view.unmount();
});

it("drop overlay stays hidden on the trash, search and recent pages", async () => {
  const drop = dropHarness();
  const view = workspace({
    dropPort: drop.dropPort, withTrash: true, withSearch: true, withFacets: true,
  });
  await screen.findByRole("heading", { name: "全部文件" });
  const hidden = () => {
    expect(document.querySelector(".mp-drop-ring")).toBeNull();
    expect(document.querySelector(".mp-drop-pill")).toBeNull();
  };
  // Trash page.
  const user = userEvent.setup();
  await user.click(screen.getByRole("button", { name: "回收站" }));
  await screen.findByRole("heading", { name: "回收站" });
  drop.phase("over");
  hidden();
  drop.dropped({ dropId: "late" });
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();
  // Recent facet page.
  await userEvent.click(screen.getByRole("button", { name: "最近添加" }));
  await waitFor(() => expect(drop.takeDroppedSources).not.toHaveBeenCalled());
  drop.phase("over");
  hidden();
  // Search results page.
  const field = screen.getByRole("textbox", { name: "搜索云盘文件、文件夹" });
  await userEvent.type(field, "海边{Enter}");
  await waitFor(() => expect(drop.takeDroppedSources).not.toHaveBeenCalled());
  drop.phase("over");
  hidden();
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
  expect(document.querySelector(".mp-drop-ring")).toBeNull();
  expect(document.querySelector(".mp-drop-pill")).toBeNull();
  view.unmount();
});

it("native drop enqueues straight into the current folder and toasts in the capsule spot", async () => {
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
  await waitFor(() => expect(document.querySelector(".mp-drop-ring")).not.toBeNull());
  expect(screen.getByRole("status")).toHaveTextContent("松开以上传到「旅行照片」");
  drop.dropped({ dropId: "d1" });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
  // UPL-R2: the capsule is gone once the drop lands; the toast replaces it at the same spot.
  expect(document.querySelector(".mp-drop-ring")).toBeNull();
  expect(document.querySelector(".mp-drop-pill")).toBeNull();
  expect(drop.takeDroppedSources).toHaveBeenCalledWith({ expectedSessionId: session.sessionId, dropId: "d1" });
  expect(enqueueUpload).toHaveBeenCalledWith({
    expectedSessionId: session.sessionId,
    requestId: expect.any(String),
    targetFolderId: "folder-1",
    sourceGrantIds: ["g1", "g2", "g3"],
  });
  const toast = (await screen.findByText("已加入上传队列 3 项", { selector: ".mp-toast *" })).closest<HTMLElement>(".mp-toast")!;
  expect(toast).toHaveClass("mp-toast");
  expect(toast).toHaveTextContent("已加入上传队列 3 项");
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

it("enqueue failure names the file and the reason in a notice that stays", async () => {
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
  expect(await screen.findByText("「拖入A.pdf」没有加入上传：所选文件或目录超出本次上传上限。")).toBeVisible();
  expect(document.querySelector(".mp-drop-ring")).toBeNull();
  expect(document.querySelector(".mp-drop-pill")).toBeNull();
  view.unmount();
});
