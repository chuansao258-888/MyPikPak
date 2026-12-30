import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components/feedback";
import { useUploadFlow } from "../../src/app/hooks/useUploadFlow";
import { UploadConfirmDialog, UploadConflictDialog, type DropPort, type UploadAdmission, type UploadCandidate, type UploadPort } from "../../src/features/uploads";
import type { DrivePort } from "../../src/features/files";
import type { AppRoute } from "../../src/app/routes";
import { zhCN } from "../../src/locales/zh-CN";
import { expectStepsAside } from "./helpers/stepsAside";

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function candidate(id: string, name: string): UploadCandidate {
  return {
    sourceGrantId: id,
    displayName: name,
    kind: "file",
    relativeDir: "",
    fileCount: 1,
    totalBytes: 1024,
    emptyDirectoryCount: 0,
    scanning: false,
  };
}

function makeDrivePort(existingNames: string[] = []): DrivePort {
  return {
    listDirectory: vi.fn().mockResolvedValue({
      items: existingNames.map((name, i) => ({
        id: `e${i}`,
        name,
        kind: "file",
        parentId: null,
        size: 10,
      })),
      nextCursor: null,
    }),
  } as unknown as DrivePort;
}

function Harness({
  uploadPort,
  dropPort,
  drivePort,
  activePage = "files",
  publishFeedback,
  withdrawFeedback,
  showSegment,
  openSegment,
  sessionId = "s1",
  onApi,
}: {
  uploadPort: UploadPort;
  dropPort?: DropPort;
  drivePort: DrivePort;
  activePage?: AppRoute;
  publishFeedback?: (message: string, icon?: "check" | "info" | "alert", action?: { label: string; onClick: () => void }) => number;
  withdrawFeedback?: (key: number) => void;
  showSegment?: ReturnType<typeof vi.fn>;
  openSegment?: ReturnType<typeof vi.fn>;
  sessionId?: string;
  onApi?: (api: ReturnType<typeof useUploadFlow>) => void;
}) {
  const activeSessionIdRef = { current: sessionId as string | null };
  const api = useUploadFlow({
    sessionId,
    activeSessionIdRef,
    uploadPort,
    dropPort,
    drivePort,
    activePage,
    currentFilesFolderId: null,
    announceApp: vi.fn(),
    publishFeedback,
    withdrawFeedback,
    openSegment: (openSegment ?? vi.fn()) as unknown as Parameters<typeof useUploadFlow>[0]["openSegment"],
    showSegment: (showSegment ?? vi.fn()) as unknown as Parameters<typeof useUploadFlow>[0]["showSegment"],
    handleSessionChanged: vi.fn(),
    setTransferNotice: vi.fn(),
  });
  onApi?.(api);
  return (
    <>
      <FeedbackRegion id="app" />
      {api.draft ? (
        <UploadConfirmDialog
          candidates={api.draft.candidates}
          target={api.draft.target}
          hidden={api.choosingUploadTarget}
          error={api.uploadError}
          admission={api.uploadAdmission}
          large={api.draft.large}
          onPick={(mode) => void api.pickUpload(mode)}
          onRemove={(id) => {
            api.setUploadDraft({
              ...api.draft!,
              requestId: undefined,
              candidates: api.draft!.candidates.filter((item) => item.sourceGrantId !== id),
            });
            api.setUploadAdmission(null);
          }}
          originElement={null}
          onClose={api.closeUpload}
          onConfirm={api.confirmUpload}
        />
      ) : null}
      {api.uploadConflict ? (
        <UploadConflictDialog
          open
          name={api.uploadConflict.collisions[0]?.displayName ?? ""}
          count={api.uploadConflict.collisions.length}
          onCancel={() => api.resolveUploadConflict("cancel")}
          onKeepBoth={() => api.resolveUploadConflict("keepBoth")}
          onSkip={() => api.resolveUploadConflict("skip")}
        />
      ) : null}
    </>
  );
}

describe("LC-125 R1 upload steps aside", () => {
  it("lc125_upload_steps_aside", async () => {
    const enqueueDef = deferred<UploadAdmission>();
    const enqueueUpload = vi.fn().mockReturnValue(enqueueDef.promise);
    const publishFeedback = vi.fn().mockReturnValue(1);
    const withdrawFeedback = vi.fn();
    let api!: ReturnType<typeof useUploadFlow>;
    const uploadPort: UploadPort = {
      pickUploadSources: vi.fn(),
      enqueueUpload,
    } as unknown as UploadPort;

    render(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          drivePort={makeDrivePort()}
          publishFeedback={publishFeedback}
          withdrawFeedback={withdrawFeedback}
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: "folder-a", name: "Folder A" },
        candidates: [candidate("g1", "video.mp4")],
      });
    });

    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    const confirmBtn = screen.getByText(zhCN.uploads.start(1)).closest("button")!;

    let firstRequestId = "";
    await expectStepsAside({
      confirm: () => fireEvent.click(confirmBtn),
      expectSteppedAside: () => {
        expect(publishFeedback).toHaveBeenCalledWith(zhCN.uploads.startingNotice, "info");
      },
      fail: async () => {
        await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
        firstRequestId = enqueueUpload.mock.calls[0]?.[0].requestId;
        enqueueDef.reject({ code: "network_error" });
      },
      expectAfterFailure: () => {
        expect(withdrawFeedback).toHaveBeenCalledWith(1);
        expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy();
      },
    });

    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    expect(screen.getByText("video.mp4")).toBeTruthy();
    expect(screen.getByText(zhCN.uploads.targetPath("Folder A"))).toBeTruthy();
    expect(api.draft?.requestId).toBe(firstRequestId);
  });

  it("lc125_upload_drop_and_second_upload_meanwhile", async () => {
    const firstDef = deferred<UploadAdmission>();
    const secondDef = deferred<UploadAdmission>();
    const enqueueUpload = vi.fn()
      .mockReturnValueOnce(firstDef.promise)
      .mockReturnValueOnce(secondDef.promise);
    const dropPort: DropPort = {
      subscribeUploadDrag: vi.fn(() => () => undefined),
      subscribeUploadDropped: vi.fn(() => () => undefined),
      takeDroppedSources: vi.fn().mockResolvedValue({ cancelled: false, candidates: [candidate("g-drop", "dropped.mp4")] }),
    };
    const uploadPort: UploadPort = {
      pickUploadSources: vi.fn(),
      enqueueUpload,
    } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    render(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          dropPort={dropPort}
          drivePort={makeDrivePort()}
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    act(() => {
      api.applyFolderScan({ grantId: "g1", files: 1, bytes: 100, done: true });
      api.applyFolderScan({ grantId: "g-drop", files: 1, bytes: 200, done: true });
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "first.mp4")],
      });
    });

    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));

    // Drop happens while the first upload is still waiting for an answer.
    await act(async () => {
      await api.dropUpload({ dropId: "d1", dropToken: "tok-d1" }, { id: null, name: zhCN.uploads.root });
    });
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(2));
    expect(enqueueUpload.mock.calls[0]?.[0].sourceGrantIds).toEqual(["g1"]);
    expect(enqueueUpload.mock.calls[1]?.[0].sourceGrantIds).toEqual(["g-drop"]);

    // Completing the first upload succeeds cleanly.
    await act(async () => {
      firstDef.resolve({
        requestId: enqueueUpload.mock.calls[0]?.[0].requestId,
        acceptedCount: 1,
        rejectedCount: 0,
        expandedFileCount: 1,
        emptyDirectoryCount: 0,
        items: [],
      });
    });
    await act(async () => {
      secondDef.resolve({
        requestId: enqueueUpload.mock.calls[1]?.[0].requestId,
        acceptedCount: 1,
        rejectedCount: 0,
        expandedFileCount: 1,
        emptyDirectoryCount: 0,
        items: [],
      });
    });
    expect(enqueueUpload).toHaveBeenCalledTimes(2);
  });

  it("lc125_upload_partial_accepted_drops_accepted_grants", async () => {
    const firstDef = deferred<UploadAdmission>();
    const enqueueUpload = vi.fn().mockReturnValueOnce(firstDef.promise).mockResolvedValueOnce({
      requestId: "r2",
      acceptedCount: 1,
      rejectedCount: 0,
      items: [],
    });
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    render(
      <FeedbackProvider>
        <Harness uploadPort={uploadPort} drivePort={makeDrivePort()} onApi={(next) => { api = next; }} />
      </FeedbackProvider>,
    );

    const g1 = candidate("g1", "ok.mp4");
    const g2 = candidate("g2", "bad.mp4");
    act(() => {
      api.setUploadDraft({ sessionId: "s1", target: { id: null, name: zhCN.uploads.root }, candidates: [g1, g2] });
    });

    fireEvent.click(screen.getByText(zhCN.uploads.start(2)).closest("button")!);
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
    const firstReqId = enqueueUpload.mock.calls[0]?.[0].requestId;

    await act(async () => {
      firstDef.resolve({
        requestId: firstReqId,
        acceptedCount: 1,
        rejectedCount: 1,
        expandedFileCount: 2,
        emptyDirectoryCount: 0,
        items: [
          { candidate: g1, uploadId: "u1", errorCode: null, emptyDirectory: false },
          { candidate: g2, uploadId: null, errorCode: "source_missing", emptyDirectory: false },
        ],
      });
    });

    await waitFor(() => expect(screen.getByText(zhCN.uploads.partialNotice(1, 1))).toBeTruthy());
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    expect(screen.queryByText("ok.mp4")).toBeNull();
    expect(screen.getAllByText(/bad\.mp4/).length).toBeGreaterThan(0);
    expect(api.draft?.requestId).not.toBe(firstReqId);

    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(2));
    expect(enqueueUpload.mock.calls[1]?.[0].sourceGrantIds).toEqual(["g2"]);
  });

  it("counts_the_folders_next_to_the_files_in_the_notice", async () => {
    const enqueueUpload = vi.fn().mockResolvedValue({
      requestId: "r1",
      acceptedCount: 1,
      rejectedCount: 0,
      expandedFileCount: 521,
      emptyDirectoryCount: 0,
      items: [],
      folders: [{
        jobId: "j1", position: 1, name: "套图", targetFolderId: null, targetLabel: "云盘", state: "running", reason: null,
        filesTotal: 520, bytesTotal: 2048, filesDone: 0, bytesDone: 0, filesFailed: 0, filesSkipped: 0,
        sending: false, speedBps: 0, createdAtMs: 1, completedAtMs: null,
      }],
    });
    const publishFeedback = vi.fn().mockReturnValue(1);
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;
    render(
      <FeedbackProvider>
        <Harness uploadPort={uploadPort} drivePort={makeDrivePort()} publishFeedback={publishFeedback} onApi={(next) => { api = next; }} />
      </FeedbackProvider>,
    );
    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "报告.bin"), { ...candidate("g2", "套图"), kind: "directory", fileCount: 520 }],
      });
    });
    fireEvent.click(document.querySelector<HTMLButtonElement>("[data-dialog-confirm]")!);
    await waitFor(() => expect(publishFeedback.mock.calls.map(([message]) => message)).toContain(zhCN.uploads.acceptedAnnouncement(2)));
  });

  it("lc125_upload_page_changed_meanwhile", async () => {
    const enqueueDef = deferred<UploadAdmission>();
    const enqueueUpload = vi.fn().mockReturnValue(enqueueDef.promise);
    const showSegment = vi.fn();
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    const { rerender } = render(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          drivePort={makeDrivePort()}
          activePage="files"
          showSegment={showSegment}
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "a.mp4")],
      });
    });

    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));

    // User switches to another page before enqueue answers.
    rerender(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          drivePort={makeDrivePort()}
          activePage="library"
          showSegment={showSegment}
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    await act(async () => {
      enqueueDef.resolve({
        requestId: enqueueUpload.mock.calls[0]?.[0].requestId,
        acceptedCount: 1,
        rejectedCount: 0,
        expandedFileCount: 1,
        emptyDirectoryCount: 0,
        items: [],
      });
    });

    expect(showSegment).not.toHaveBeenCalled();
  });

  it("lc125_upload_taken_name_on_same_and_other_page", async () => {
    const listDef = deferred<{ items: { id: string; name: string; kind: string; parentId: null; size: number }[]; nextCursor: null }>();
    const drivePort = { listDirectory: vi.fn().mockReturnValue(listDef.promise) } as unknown as DrivePort;
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    const { rerender } = render(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          drivePort={drivePort}
          activePage="files"
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "dup.mp4")],
      });
    });

    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    expect(screen.queryByRole("dialog")).toBeNull();

    // User leaves the page before collision check returns.
    rerender(
      <FeedbackProvider>
        <Harness
          uploadPort={uploadPort}
          drivePort={drivePort}
          activePage="library"
          onApi={(next) => { api = next; }}
        />
      </FeedbackProvider>,
    );

    await act(async () => {
      listDef.resolve({ items: [{ id: "e1", name: "dup.mp4", kind: "file", parentId: null, size: 10 }], nextCursor: null });
    });

    await waitFor(() => expect(screen.getByText(zhCN.uploads.conflictPendingNotice)).toBeTruthy());
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await waitFor(() => expect(screen.getByRole("dialog")).toBeTruthy());
    expect(screen.getByText(zhCN.uploads.conflict.title("dup.mp4"))).toBeTruthy();

    // Same page: UploadConflictDialog opens directly without a lasting notice.
    fireEvent.click(screen.getByText(zhCN.uploads.conflict.cancel));
    const sameListDef = deferred<{ items: { id: string; name: string; kind: string; parentId: null; size: number }[]; nextCursor: null }>();
    (drivePort.listDirectory as ReturnType<typeof vi.fn>).mockReturnValueOnce(sameListDef.promise);
    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g2", "dup2.mp4")],
      });
    });
    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => {
      sameListDef.resolve({ items: [{ id: "e2", name: "dup2.mp4", kind: "file", parentId: null, size: 10 }], nextCursor: null });
    });
    await waitFor(() => expect(screen.getByText(zhCN.uploads.conflict.title("dup2.mp4"))).toBeTruthy());
    expect(screen.queryByText(zhCN.uploads.conflictPendingNotice)).toBeNull();
  });

  it("lc125_upload_unknown_outcome_keeps_request_id", async () => {
    const enqueueDef = deferred<UploadAdmission>();
    const enqueueUpload = vi.fn().mockReturnValue(enqueueDef.promise);
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    render(
      <FeedbackProvider>
        <Harness uploadPort={uploadPort} drivePort={makeDrivePort()} onApi={(next) => { api = next; }} />
      </FeedbackProvider>,
    );

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "u.mp4")],
      });
    });

    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);
    await waitFor(() => expect(enqueueUpload).toHaveBeenCalledTimes(1));
    const reqId = enqueueUpload.mock.calls[0]?.[0].requestId;

    await act(async () => {
      enqueueDef.reject({ code: "outcome_unknown" });
    });

    await waitFor(() => expect(screen.getByText(zhCN.shell.app.view)).toBeTruthy());
    expect(enqueueUpload).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await waitFor(() => expect(api.draft?.requestId).toBe(reqId));
  });

  it("lc125_ft3_second_conflict_keeps_first_and_never_replaces_open_surface", async () => {
    const list1 = deferred<{ items: { id: string; name: string; kind: string; parentId: null; size: number }[]; nextCursor: null }>();
    const list2 = deferred<{ items: { id: string; name: string; kind: string; parentId: null; size: number }[]; nextCursor: null }>();
    const drivePort = {
      listDirectory: vi.fn().mockReturnValueOnce(list1.promise).mockReturnValueOnce(list2.promise),
    } as unknown as DrivePort;
    const uploadPort: UploadPort = { pickUploadSources: vi.fn(), enqueueUpload: vi.fn() } as unknown as UploadPort;
    let api!: ReturnType<typeof useUploadFlow>;

    render(
      <FeedbackProvider>
        <Harness uploadPort={uploadPort} drivePort={drivePort} activePage="files" onApi={(next) => { api = next; }} />
      </FeedbackProvider>,
    );

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g1", "first-dup.mp4")],
      });
    });
    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);

    act(() => {
      api.setUploadDraft({
        sessionId: "s1",
        target: { id: null, name: zhCN.uploads.root },
        candidates: [candidate("g2", "second-dup.mp4")],
      });
    });
    fireEvent.click(screen.getByText(zhCN.uploads.start(1)).closest("button")!);

    // First conflict opens directly.
    await act(async () => {
      list1.resolve({ items: [{ id: "e1", name: "first-dup.mp4", kind: "file", parentId: null, size: 10 }], nextCursor: null });
    });
    await waitFor(() => expect(screen.getByText(zhCN.uploads.conflict.title("first-dup.mp4"))).toBeVisible());

    // Second conflict must NOT replace the first question; it publishes a lasting notice instead.
    await act(async () => {
      list2.resolve({ items: [{ id: "e2", name: "second-dup.mp4", kind: "file", parentId: null, size: 10 }], nextCursor: null });
    });
    await waitFor(() => expect(screen.getByText(zhCN.uploads.conflictPendingNotice)).toBeVisible());
    expect(screen.getByText(zhCN.uploads.conflict.title("first-dup.mp4"))).toBeVisible();

    // Clicking 查看 while the first conflict dialog is open must NOT replace it or dismiss the notice.
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    expect(screen.getByText(zhCN.uploads.conflict.title("first-dup.mp4"))).toBeVisible();
    expect(screen.getByText(zhCN.uploads.conflictPendingNotice)).toBeVisible();

    // After closing the first question, 查看 opens the second one.
    fireEvent.click(screen.getByText(zhCN.uploads.conflict.cancel));
    fireEvent.click(screen.getByText(zhCN.shell.app.view));
    await waitFor(() => expect(screen.getByText(zhCN.uploads.conflict.title("second-dup.mp4"))).toBeVisible());
  });
});
