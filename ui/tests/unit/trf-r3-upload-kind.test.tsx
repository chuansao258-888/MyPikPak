// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import {
  computeFolderTotal,
  effectiveUploadKind,
  EMPTY_UPLOAD_PACE,
  folderRowId,
  TransfersPage,
  type TransferEvent,
  type TransferTask,
  type UploadFolderJob,
  type UploadFolders,
} from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

function uploadTask(transferId: string, name: string, state: TransferTask["state"] = "running"): TransferTask {
  return { ...task(state), transferId, sourceEntryId: `source-${transferId}`, queueKind: "upload", name };
}

function folderJob(
  jobId = "folder-1",
  name = "相册文件夹",
  state: UploadFolderJob["state"] = "running",
): UploadFolderJob {
  return {
    jobId,
    position: 0,
    name,
    targetFolderId: "target-folder",
    targetLabel: "云盘/相册",
    state,
    reason: null,
    filesTotal: 2,
    bytesTotal: 200,
    filesDone: state === "done" ? 2 : 1,
    bytesDone: state === "done" ? 200 : 100,
    filesFailed: 0,
    filesSkipped: 0,
    speedBps: 0,
    sending: false,
    createdAtMs: 1_766_700_000_000,
    completedAtMs: state === "done" ? 1_766_700_010_000 : null,
  };
}

function mountUploads(tasks: TransferTask[], jobs: UploadFolderJob[] = []) {
  const transferPort = port();
  let emitEvent!: (event: TransferEvent) => void;
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    emitEvent = onEvent;
    onEvent({ kind: "snapshot", ...snapshot(0, ...tasks) });
    return vi.fn();
  });
  const folders: UploadFolders = {
    revision: 0,
    jobs,
    pace: EMPTY_UPLOAD_PACE,
    total: computeFolderTotal(jobs),
  };
  const folderJobsPort = {
    getUploadFolders: vi.fn(async () => folders),
    controlUploadFolders: vi.fn(async () => folders),
    listUploadFolderFailures: vi.fn(async () => ({ items: [], nextCursor: null })),
  };
  render(
    <TransfersPage
      sessionId="session-1"
      transferPort={transferPort}
      folderJobsPort={folderJobsPort}
      queueKind="upload"
      canUpload
      onBackToFiles={vi.fn()}
      onSessionChanged={vi.fn()}
    />,
  );
  return { transferPort, folderJobsPort, emitEvent };
}

const rows = () => screen.getAllByRole("option") as HTMLElement[];
const rowIds = (items: HTMLElement[]) => items.map((row) => row.dataset.taskId);
const selectedRowIds = () => rowIds(rows().filter((row) => row.getAttribute("aria-selected") === "true"));
const kindGroup = () => screen.queryByRole("group", { name: "按上传类型筛选" });

it("trf_r3_chips_only_when_both_kinds_exist", async () => {
  expect(effectiveUploadKind("folders", 1, 1)).toBe("folders");
  expect(effectiveUploadKind("files", 0, 1)).toBeNull();
  expect(effectiveUploadKind("folders", 1, 0)).toBeNull();
  expect(effectiveUploadKind(null, 1, 1)).toBeNull();

  mountUploads([], [folderJob()]);
  await waitFor(() => expect(rows()).toHaveLength(1));
  expect(kindGroup()).toBeNull();
  cleanup();

  mountUploads([uploadTask("task-1", "报告.pdf")]);
  await waitFor(() => expect(rows()).toHaveLength(1));
  expect(kindGroup()).toBeNull();
  cleanup();

  mountUploads([uploadTask("task-1", "报告.pdf"), uploadTask("task-2", "影片.mkv")], [folderJob()]);
  await waitFor(() => expect(rows()).toHaveLength(3));
  const group = kindGroup()!;
  expect(within(group).getByRole("button", { name: "文件夹 1" })).toHaveAttribute("aria-pressed", "false");
  expect(within(group).getByRole("button", { name: "单独文件 2" })).toHaveAttribute("aria-pressed", "false");
});

it("trf_r3_kind_combines_with_the_state_filter", async () => {
  mountUploads(
    [
      uploadTask("task-running", "上传中.bin"),
      uploadTask("task-complete", "已完成.bin", "completed"),
    ],
    [folderJob("folder-running", "进行中文件夹"), folderJob("folder-complete", "已完成文件夹", "done")],
  );
  await waitFor(() => expect(rows()).toHaveLength(4));
  expect(within(kindGroup()!).getByRole("button", { name: "文件夹 2" })).toBeVisible();
  expect(within(kindGroup()!).getByRole("button", { name: "单独文件 2" })).toBeVisible();

  fireEvent.click(screen.getByRole("button", { name: /^已完成$/ }));
  await waitFor(() => expect(rows()).toHaveLength(2));
  const group = kindGroup()!;
  expect(within(group).getByRole("button", { name: "文件夹 1" })).toBeVisible();
  expect(within(group).getByRole("button", { name: "单独文件 1" })).toBeVisible();

  fireEvent.click(within(group).getByRole("button", { name: "文件夹 1" }));
  expect(rowIds(rows())).toEqual([folderRowId("folder-complete")]);
  expect(within(kindGroup()!).getByRole("button", { name: "文件夹 1" })).toHaveAttribute("aria-pressed", "true");
});

it("trf_r3_second_click_shows_all", async () => {
  mountUploads(
    [uploadTask("task-1", "报告.pdf"), uploadTask("task-2", "影片.mkv")],
    [folderJob()],
  );
  await waitFor(() => expect(rows()).toHaveLength(3));

  const group = kindGroup()!;
  const folders = within(group).getByRole("button", { name: "文件夹 1" });
  fireEvent.click(folders);
  expect(rowIds(rows())).toEqual([folderRowId("folder-1")]);
  expect(folders).toHaveAttribute("aria-pressed", "true");

  fireEvent.click(folders);
  expect(rows()).toHaveLength(3);
  expect(folders).toHaveAttribute("aria-pressed", "false");
});

it("trf_r3_kind_falls_away_with_its_last_row", async () => {
  const { emitEvent } = mountUploads([uploadTask("task-1", "报告.pdf")], [folderJob()]);
  await waitFor(() => expect(rows()).toHaveLength(2));

  fireEvent.click(within(kindGroup()!).getByRole("button", { name: "单独文件 1" }));
  expect(rowIds(rows())).toEqual(["task-1"]);

  act(() => {
    emitEvent({
      kind: "delta",
      sessionId: "session-1",
      revision: 1,
      update: { type: "removed", transferId: "task-1" },
    });
  });

  expect(kindGroup()).toBeNull();
  expect(rowIds(rows())).toEqual([folderRowId("folder-1")]);
});

it("trf_r3_hidden_rows_leave_the_selection", async () => {
  mountUploads(
    [uploadTask("task-1", "报告.pdf"), uploadTask("task-2", "影片.mkv")],
    [folderJob()],
  );
  await waitFor(() => expect(rows()).toHaveLength(3));

  const [folder, firstFile, secondFile] = rows();
  fireEvent.click(folder!);
  fireEvent.click(firstFile!, { ctrlKey: true });
  expect(selectedRowIds()).toEqual(rowIds([folder!, firstFile!]));
  expect(screen.getByLabelText("已选 2 项")).toBeVisible();

  fireEvent.click(within(kindGroup()!).getByRole("button", { name: "文件夹 1" }));
  expect(selectedRowIds()).toEqual([folder!.dataset.taskId]);
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();

  fireEvent.click(within(kindGroup()!).getByRole("button", { name: "文件夹 1" }));
  expect(selectedRowIds()).toEqual([folder!.dataset.taskId]);
  expect(rows()).toHaveLength(3);

  fireEvent.click(within(kindGroup()!).getByRole("button", { name: "单独文件 2" }));
  expect(selectedRowIds()).toEqual([]);
  expect(screen.queryByLabelText(/^已选/)).toBeNull();

  fireEvent.click(within(kindGroup()!).getByRole("button", { name: "单独文件 2" }));
  expect(selectedRowIds()).toEqual([]);
  expect(rowIds(rows())).toEqual(rowIds([folder!, firstFile!, secondFile!]));
});

it("trf_r3_summary_counts_single_files", async () => {
  const tasks = [
    uploadTask("task-1", "报告.pdf"),
    uploadTask("task-2", "影片.mkv"),
    uploadTask("task-3", "完成.bin", "completed"),
  ];
  mountUploads(tasks, [folderJob()]);
  await waitFor(() => expect(rows()).toHaveLength(4));
  expect(screen.getByText("第 1 / 1 个文件夹 · 1 / 2 个文件 · 3 个单独文件")).toBeVisible();

  fireEvent.click(screen.getByRole("button", { name: /^失败$/ }));
  await waitFor(() => expect(screen.queryAllByRole("option")).toHaveLength(0));
  expect(screen.getByText("第 1 / 1 个文件夹 · 1 / 2 个文件 · 3 个单独文件")).toBeVisible();
  cleanup();

  mountUploads(tasks, [folderJob("folder-done", "已完成文件夹", "done")]);
  await waitFor(() => expect(screen.getByText("已完成 · 1 个文件夹 · 2 个文件 · 3 个单独文件")).toBeVisible());
});
