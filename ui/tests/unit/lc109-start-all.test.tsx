// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  EMPTY_UPLOAD_PACE,
  TransfersPage,
  computeFolderTotal,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolders,
} from "../../src/features/transfers";
import { deferred, port, snapshot } from "./transfer-fixture";

afterEach(cleanup);

function makeJob(
  partial: Partial<UploadFolderJob> & Pick<UploadFolderJob, "jobId" | "position" | "name" | "state">,
): UploadFolderJob {
  return {
    targetFolderId: "target",
    targetLabel: "云盘",
    reason: null,
    filesTotal: 80,
    bytesTotal: 80 * 1_024,
    filesDone: 0,
    bytesDone: 0,
    filesFailed: 0,
    filesSkipped: 0,
    speedBps: 0,
    sending: false,
    createdAtMs: 1_766_700_000_000 + partial.position,
    completedAtMs: null,
    ...partial,
  };
}

function folders(jobs: UploadFolderJob[]): UploadFolders {
  return {
    revision: 0,
    jobs,
    pace: EMPTY_UPLOAD_PACE,
    total: computeFolderTotal(jobs),
  };
}

function mount(jobs: UploadFolderJob[], control?: UploadFolderJobsPort["controlUploadFolders"]) {
  const initial = folders(jobs);
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0) });
    return vi.fn();
  });
  const folderPort: UploadFolderJobsPort = {
    getUploadFolders: vi.fn().mockResolvedValue(initial),
    controlUploadFolders: control ?? vi.fn().mockResolvedValue(initial),
    listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
  };
  render(
    <TransfersPage
      sessionId="session-1"
      transferPort={transferPort}
      folderJobsPort={folderPort}
      queueKind="upload"
      canUpload
      onBackToFiles={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  return folderPort;
}

describe("LC-109 全部开始", () => {
  it("lc109_start_all_stands_beside_pause_all_while_one_folder_is_paused", async () => {
    mount([
      makeJob({ jobId: "paused", position: 0, name: "已暂停目录", state: "paused" }),
      makeJob({ jobId: "waiting", position: 1, name: "等待目录", state: "waiting" }),
    ]);
    const summary = await screen.findByRole("region", { name: "上传总览" });
    const pause = within(summary).getByRole("button", { name: "全部暂停" });
    const start = within(summary).getByRole("button", { name: "全部开始" });

    expect(pause).toBeEnabled();
    expect(start).toBeEnabled();
    expect(pause.compareDocumentPosition(start) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("lc109_start_all_is_disabled_when_nothing_is_paused", async () => {
    mount([
      makeJob({ jobId: "running", position: 0, name: "运行目录", state: "running" }),
      makeJob({ jobId: "waiting", position: 1, name: "等待目录", state: "waiting" }),
    ]);
    const summary = await screen.findByRole("region", { name: "上传总览" });

    expect(within(summary).getByRole("button", { name: "全部暂停" })).toBeEnabled();
    expect(within(summary).getByRole("button", { name: "全部开始" })).toBeDisabled();
  });

  it("lc109_start_all_resumes_every_paused_folder_at_once", async () => {
    const pending = deferred<UploadFolders>();
    const jobs = [
      makeJob({ jobId: "one", position: 0, name: "目录一", state: "paused" }),
      makeJob({ jobId: "two", position: 1, name: "目录二", state: "paused" }),
    ];
    const folderPort = mount(jobs, vi.fn().mockReturnValue(pending.promise));
    const summary = await screen.findByRole("region", { name: "上传总览" });

    fireEvent.click(within(summary).getByRole("button", { name: "全部开始" }));

    expect(folderPort.controlUploadFolders).toHaveBeenCalledOnce();
    expect(folderPort.controlUploadFolders).toHaveBeenCalledWith({
      expectedSessionId: "session-1",
      jobIds: [],
      action: "resume",
    });
    expect(document.querySelector('[data-task-id="folder:one"]')).toHaveAttribute("data-state", "queued");
    expect(document.querySelector('[data-task-id="folder:two"]')).toHaveAttribute("data-state", "queued");

    await act(async () => {
      pending.reject({ code: "storage_failed", messageKey: "transfer.storage_failed", retry: "manual" });
    });
    await waitFor(() => {
      expect(document.querySelector('[data-task-id="folder:one"]')).toHaveAttribute("data-state", "paused");
      expect(document.querySelector('[data-task-id="folder:two"]')).toHaveAttribute("data-state", "paused");
    });
  });
});
