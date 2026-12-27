// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import {
  computeFolderTotal,
  EMPTY_UPLOAD_PACE,
  folderRowId,
  TransfersPage,
  type TransferTask,
  type UploadFolderJob,
  type UploadFolders,
} from "../../src/features/transfers";
import { port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

const UI_ROOT = path.resolve(import.meta.dirname, "../..");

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
    filesDone: 1,
    bytesDone: 100,
    filesFailed: 0,
    filesSkipped: 0,
    speedBps: 0,
    sending: false,
    createdAtMs: 1_766_700_000_000,
    completedAtMs: null,
  };
}

function mountUploads(tasks: TransferTask[], jobs: UploadFolderJob[] = []) {
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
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
  return { transferPort, folderJobsPort };
}

const rows = () => screen.getAllByRole("option") as HTMLElement[];
const rowIds = (items: HTMLElement[]) => items.map((row) => row.dataset.taskId);
const selectedRowIds = () => rowIds(rows().filter((row) => row.getAttribute("aria-selected") === "true"));

it("trf_r4_shift_selects_from_folder_to_file", async () => {
  mountUploads(
    [uploadTask("task-1", "报告.pdf"), uploadTask("task-2", "影片.mkv")],
    [folderJob()],
  );
  await waitFor(() => expect(rows()).toHaveLength(3));

  const [folder, , lastFile] = rows() as [HTMLElement, HTMLElement, HTMLElement];
  expect(folder.dataset.taskId).toBe(folderRowId("folder-1"));
  fireEvent.click(folder);
  expect(selectedRowIds()).toEqual([folder.dataset.taskId]);

  fireEvent.click(lastFile, { shiftKey: true });
  expect(selectedRowIds()).toEqual(rowIds([folder, rows()[1]!, lastFile]));
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
});

it("trf_r4_ctrl_adds_and_moves_the_anchor", async () => {
  mountUploads([
    uploadTask("task-1", "第一项.bin"),
    uploadTask("task-2", "第二项.bin"),
    uploadTask("task-3", "第三项.bin"),
  ]);
  await waitFor(() => expect(rows()).toHaveLength(3));

  const [first, second, third] = rows() as [HTMLElement, HTMLElement, HTMLElement];
  fireEvent.click(first);
  fireEvent.click(third, { ctrlKey: true });
  expect(selectedRowIds()).toEqual(rowIds([first, third]));

  fireEvent.click(second, { shiftKey: true });
  expect(selectedRowIds()).toEqual(rowIds([second, third]));
});

it("trf_r4_shift_on_the_circle", async () => {
  mountUploads(
    [uploadTask("task-1", "第一项.bin"), uploadTask("task-2", "第二项.bin")],
    [folderJob("folder-1", "相册文件夹")],
  );
  await waitFor(() => expect(rows()).toHaveLength(3));

  const allRows = rows();
  const folder = allRows[0]!;
  fireEvent.click(allRows.at(-1)!);
  fireEvent.click(
    within(folder).getByRole("checkbox", { name: "选择 相册文件夹" }),
    { shiftKey: true },
  );

  expect(selectedRowIds()).toEqual(rowIds(allRows));
  expect(screen.getByLabelText("已选 3 项")).toBeVisible();
});

it("trf_r4_filter_change_forgets_the_anchor", async () => {
  mountUploads([uploadTask("task-1", "未完成文件.bin")], [folderJob()]);
  await waitFor(() => expect(rows()).toHaveLength(2));

  const [folder, file] = rows() as [HTMLElement, HTMLElement];
  fireEvent.click(folder);
  expect(selectedRowIds()).toEqual([folder.dataset.taskId]);

  fireEvent.click(screen.getByRole("button", { name: /^未完成$/ }));
  expect(rows()).toHaveLength(2);
  fireEvent.click(file, { shiftKey: true });

  expect(selectedRowIds()).toEqual([file.dataset.taskId]);
  expect(screen.getByLabelText("已选 1 项")).toBeVisible();
});

it("trf_r4_circles_show_while_selecting", async () => {
  mountUploads([
    uploadTask("task-1", "第一项.bin"),
    uploadTask("task-2", "第二项.bin"),
  ]);
  await waitFor(() => expect(rows()).toHaveLength(2));

  const list = document.querySelector<HTMLElement>(".mp-task-list")!;
  const [first, second] = rows();
  const unchecked = within(second!).getByRole("checkbox");
  expect(list).not.toHaveClass("mp-selecting");
  expect(unchecked).toHaveAttribute("aria-checked", "false");

  fireEvent.click(first!);
  expect(list).toHaveClass("mp-selecting");
  expect(unchecked).toHaveAttribute("aria-checked", "false");

  const css = fs.readFileSync(
    path.join(UI_ROOT, "src/components/styles/components/selection-circle.css"),
    "utf8",
  );
  const rule = css.match(
    /\.mp-selecting :is\(\.mp-task-row, \.mp-cloud-task\) \.mp-select-circle--badge\[aria-checked="false"\] \.mp-select-circle-ring\s*\{([^}]*)\}/,
  );
  expect(rule?.[1]?.trim()).toBe("opacity: 1;");
});
