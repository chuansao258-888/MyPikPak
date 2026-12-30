import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { App } from "../../src/app";
import type { AppProps } from "../../src/app/App";
import type {
  DropPort,
  UploadCandidate,
  UploadDragEvent,
  UploadDroppedEvent,
  UploadPort,
} from "../../src/features/uploads";
import { port as transferPort } from "./transfer-fixture";

const session1 = { sessionId: "session-1", accountLabel: "Synthetic 1" };
const session2 = { sessionId: "session-2", accountLabel: "Synthetic 2" };

const folderA = {
  id: "folder-a",
  name: "目录A",
  kind: "folder" as const,
  category: "folder" as const,
  sizeBytes: null,
  modifiedAt: "2026-11-20T09:00:00+08:00",
  starred: false,
};

const folderB = {
  id: "folder-b",
  name: "目录B",
  kind: "folder" as const,
  category: "folder" as const,
  sizeBytes: null,
  modifiedAt: "2026-11-20T10:00:00+08:00",
  starred: false,
};

const candidate = (id: string, name: string): UploadCandidate => ({
  sourceGrantId: id,
  kind: "file",
  displayName: name,
  relativeDir: "",
  fileCount: 1,
  totalBytes: 1024,
  emptyDirectoryCount: 0,
});

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function dropHarness() {
  let onDrag: ((event: UploadDragEvent) => void) | null = null;
  let onDropped: ((event: UploadDroppedEvent) => void) | null = null;
  const takeDroppedSources = vi.fn().mockResolvedValue({ cancelled: false, candidates: [] });
  const dropPort: DropPort = {
    subscribeUploadDrag(cb) {
      onDrag = cb;
      return () => {
        onDrag = null;
      };
    },
    subscribeUploadDropped(cb) {
      onDropped = cb;
      return () => {
        onDropped = null;
      };
    },
    takeDroppedSources,
  };
  return {
    dropPort,
    takeDroppedSources,
    dropPhase: (dropToken: string) =>
      act(() => {
        onDrag?.({ phase: "drop", dropToken });
      }),
    answer: (event: UploadDroppedEvent) =>
      act(() => {
        onDropped?.(event);
      }),
  };
}

function mountApp(options: {
  uploadPort?: UploadPort;
  dropPort: DropPort;
  withTrash?: boolean;
}) {
  let publish!: Parameters<NonNullable<AppProps["sessionControl"]>["attach"]>[0];
  const sessionControl = {
    attach: vi.fn((callback: typeof publish) => {
      publish = callback;
      return () => undefined;
    }),
    retryLogout: vi.fn(),
  };
  const view = render(
    <App
      sessionPort={{
        startLogin: vi.fn(),
        submitLoginCode: vi.fn(),
        cancelLogin: vi.fn(),
        logout: vi.fn(),
      }}
      sessionControl={sessionControl}
      windowLabel="workspace"
      uploadPort={options.uploadPort}
      dropPort={options.dropPort}
      canListTrash={options.withTrash}
      trashPort={
        options.withTrash
          ? ({
              list: vi.fn(async () => ({ items: [], nextCursor: null })),
              restore: vi.fn(),
              move: vi.fn(),
              deletePermanently: vi.fn(),
              empty: vi.fn(),
              issueConfirmation: vi.fn(),
              reconcileMutation: vi.fn(),
            } as never)
          : undefined
      }
      drivePort={{
        listDirectory: vi.fn(async (input: { parentId?: string | null }) =>
          input.parentId === "folder-a" || input.parentId === "folder-b"
            ? { items: [], nextCursor: null }
            : { items: [folderA, folderB], nextCursor: null },
        ),
        getEntry: vi.fn(async (input: { entryId: string }) =>
          input.entryId === "folder-b" ? { ...folderB, path: [] } : { ...folderA, path: [] },
        ) as never,
        listFolders: vi.fn(async () => ({ items: [folderA, folderB], nextCursor: null })),
      }}
      transferPort={transferPort()}
    />,
  );
  act(() => publish({ phase: "authenticated", session: session1 }));
  return {
    ...view,
    switchSession: (next: typeof session2) =>
      act(() => publish({ phase: "authenticated", session: next })),
  };
}

function makeEnqueue() {
  return vi.fn(async (input: { requestId: string; sourceGrantIds: string[] }) => ({
    requestId: input.requestId,
    acceptedCount: input.sourceGrantIds.length,
    rejectedCount: 0,
    expandedFileCount: input.sourceGrantIds.length,
    emptyDirectoryCount: 0,
    items: input.sourceGrantIds.map((id) => ({
      candidate: candidate(id, `${id}.bin`),
      uploadId: `u-${id}`,
      errorCode: null,
      emptyDirectory: false,
    })),
  }));
}

it("lc134_a_drop_survives_leaving_the_page", async () => {
  const drop = dropHarness();
  drop.takeDroppedSources.mockResolvedValue({
    cancelled: false,
    candidates: [candidate("g-survive", "文件.bin")],
  });
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
    withTrash: true,
  });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.dropPhase("tok-survive");
  expect(screen.getByText("正在读取拖入的内容…")).toBeVisible();

  // Leave the files page before the host answers `upload_dropped`.
  await userEvent.click(screen.getByRole("button", { name: "回收站" }));
  await screen.findByRole("heading", { name: "回收站" });

  drop.answer({ dropId: "d-survive", dropToken: "tok-survive" });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
  expect(enqueueUpload).toHaveBeenCalledWith(
    expect.objectContaining({
      expectedSessionId: session1.sessionId,
      targetFolderId: null,
      sourceGrantIds: ["g-survive"],
    }),
  );
  view.unmount();
});

it("lc134_the_folder_of_the_drop_is_the_target", async () => {
  const drop = dropHarness();
  drop.takeDroppedSources.mockResolvedValue({
    cancelled: false,
    candidates: [candidate("g-target", "目标.bin")],
  });
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  const user = userEvent.setup();
  await user.dblClick(await screen.findByText("目录A"));
  await screen.findByRole("heading", { name: "目录A" });

  // Drop in 目录A, then navigate to 目录B before `upload_dropped` arrives.
  drop.dropPhase("tok-folder-a");
  await user.click(screen.getAllByRole("button", { name: "全部文件" })[0]!);
  await screen.findByRole("heading", { name: "全部文件" });
  await user.dblClick(await screen.findByText("目录B"));
  await screen.findByRole("heading", { name: "目录B" });

  drop.answer({ dropId: "d-folder-a", dropToken: "tok-folder-a" });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
  expect(enqueueUpload).toHaveBeenCalledWith(
    expect.objectContaining({
      targetFolderId: "folder-a",
      sourceGrantIds: ["g-target"],
    }),
  );
  view.unmount();
});

it("lc134_the_notice_stands_before_the_files_are_read", async () => {
  const drop = dropHarness();
  const pendingTake = createDeferred<{ cancelled: boolean; candidates: UploadCandidate[] }>();
  drop.takeDroppedSources.mockReturnValue(pendingTake.promise);
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });

  // Notice stands in the frame of phase `drop`, before `upload_dropped` even arrives.
  drop.dropPhase("tok-notice");
  expect(screen.getByText("正在读取拖入的内容…")).toBeVisible();
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();

  drop.answer({ dropId: "d-notice", dropToken: "tok-notice" });
  await waitFor(() => expect(drop.takeDroppedSources).toHaveBeenCalledTimes(1));
  expect(screen.getByText("正在读取拖入的内容…")).toBeVisible();

  await act(async () => {
    pendingTake.resolve({ cancelled: false, candidates: [candidate("g-n", "n.bin")] });
  });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
  expect(await screen.findByText("已加入上传队列 1 项", { selector: ".mp-toast *" })).toBeVisible();
  expect(screen.queryByText("正在读取拖入的内容…")).toBeNull();
  view.unmount();
});

it("lc134_two_drops_keep_their_targets", async () => {
  const drop = dropHarness();
  const takeA = createDeferred<{ cancelled: boolean; candidates: UploadCandidate[] }>();
  const takeB = createDeferred<{ cancelled: boolean; candidates: UploadCandidate[] }>();
  drop.takeDroppedSources.mockImplementation(({ dropId }: { dropId: string }) =>
    dropId === "d-a" ? takeA.promise : takeB.promise,
  );
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  const user = userEvent.setup();
  await user.dblClick(await screen.findByText("目录A"));
  await screen.findByRole("heading", { name: "目录A" });
  drop.dropPhase("tok-a");

  await user.click(screen.getAllByRole("button", { name: "全部文件" })[0]!);
  await screen.findByRole("heading", { name: "全部文件" });
  await user.dblClick(await screen.findByText("目录B"));
  await screen.findByRole("heading", { name: "目录B" });
  drop.dropPhase("tok-b");

  // Answers arrive out of order: B first, then A.
  drop.answer({ dropId: "d-b", dropToken: "tok-b" });
  drop.answer({ dropId: "d-a", dropToken: "tok-a" });
  await waitFor(() => expect(drop.takeDroppedSources).toHaveBeenCalledTimes(1));
  expect(drop.takeDroppedSources).toHaveBeenLastCalledWith({
    expectedSessionId: session1.sessionId,
    dropId: "d-b",
  });

  // Resolve B -> B starts, then queued A is taken and started automatically (FIFO, no refusal).
  await act(async () => {
    takeB.resolve({ cancelled: false, candidates: [candidate("g-b", "b.bin")] });
  });
  await waitFor(() => expect(drop.takeDroppedSources).toHaveBeenCalledTimes(2));
  expect(drop.takeDroppedSources).toHaveBeenLastCalledWith({
    expectedSessionId: session1.sessionId,
    dropId: "d-a",
  });
  await act(async () => {
    takeA.resolve({ cancelled: false, candidates: [candidate("g-a", "a.bin")] });
  });
  await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(2));
  expect(enqueueUpload.mock.calls[0]?.[0]).toMatchObject({
    targetFolderId: "folder-b",
    sourceGrantIds: ["g-b"],
  });
  expect(enqueueUpload.mock.calls[1]?.[0]).toMatchObject({
    targetFolderId: "folder-a",
    sourceGrantIds: ["g-a"],
  });
  view.unmount();
});

it("lc134_an_empty_drop_takes_its_notice_away", async () => {
  const drop = dropHarness();
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.dropPhase("tok-empty");
  expect(screen.getByText("正在读取拖入的内容…")).toBeVisible();

  drop.answer({ dropId: "", dropToken: "tok-empty" });
  await waitFor(() => expect(screen.queryByText("正在读取拖入的内容…")).toBeNull());
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();
  expect(enqueueUpload).not.toHaveBeenCalled();
  view.unmount();
});

it("lc134_a_new_session_forgets_drops", async () => {
  const drop = dropHarness();
  const enqueueUpload = makeEnqueue();
  const view = mountApp({
    dropPort: drop.dropPort,
    uploadPort: { pickUploadSources: vi.fn(), enqueueUpload },
  });
  await screen.findByRole("heading", { name: "全部文件" });
  drop.dropPhase("tok-old-session");
  expect(screen.getByText("正在读取拖入的内容…")).toBeVisible();

  view.switchSession(session2);
  await waitFor(() => expect(screen.queryByText("正在读取拖入的内容…")).toBeNull());

  drop.answer({ dropId: "d-old-session", dropToken: "tok-old-session" });
  expect(drop.takeDroppedSources).not.toHaveBeenCalled();
  expect(enqueueUpload).not.toHaveBeenCalled();
  view.unmount();
});
