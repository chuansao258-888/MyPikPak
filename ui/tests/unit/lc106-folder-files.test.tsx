// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useFolderFilesView } from "../../src/app/hooks/useFolderFilesView";
import {
  EMPTY_UPLOAD_PACE,
  TransfersPage,
  computeFolderTotal,
  type UploadFolderFilesPage,
  type UploadFolderJob,
  type UploadFolderJobsPort,
  type UploadFolders,
} from "../../src/features/transfers";
import type { TransferEvent } from "../../src/features/transfers";
import { deferred, port, snapshot } from "./transfer-fixture";

afterEach(cleanup);

function makeJob(
  partial: Partial<UploadFolderJob> & Pick<UploadFolderJob, "jobId" | "position" | "name" | "state">,
): UploadFolderJob {
  return {
    targetFolderId: "target",
    targetLabel: "云盘/套图",
    reason: null,
    filesTotal: 100,
    bytesTotal: 100 * 1024,
    filesDone: 10,
    bytesDone: 10 * 1024,
    filesFailed: 0,
    filesSkipped: 0,
    speedBps: 1024,
    sending: partial.state === "running",
    createdAtMs: 1_766_700_000_000 + partial.position,
    completedAtMs: null,
    ...partial,
  };
}

function makeFolders(jobs: UploadFolderJob[]): UploadFolders {
  return {
    revision: 0,
    jobs,
    pace: EMPTY_UPLOAD_PACE,
    total: computeFolderTotal(jobs),
  };
}

function makeFilesPage(partial: Partial<UploadFolderFilesPage> = {}): UploadFolderFilesPage {
  return {
    sourceReadable: true,
    total: 2,
    counts: { sending: 1, waiting: 1, done: 10, failed: 0 },
    items: [
      { path: "RAW/img_0001.jpg", sizeBytes: 2048, state: "sending", bytesDone: 1024, speedBps: 512, reason: null },
      { path: "img_0002.jpg", sizeBytes: 1024, state: "waiting", bytesDone: 0, speedBps: 0, reason: null },
    ],
    ...partial,
  };
}

function createPorts(
  jobs: UploadFolderJob[],
  listUploadFolderFiles: UploadFolderJobsPort["listUploadFolderFiles"],
) {
  const transferPort = port();
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0) });
    return vi.fn();
  });
  const initial = makeFolders(jobs);
  const folderPort: UploadFolderJobsPort = {
    getUploadFolders: vi.fn().mockResolvedValue(initial),
    controlUploadFolders: vi.fn().mockResolvedValue(initial),
    listUploadFolderFailures: vi.fn().mockResolvedValue({ items: [], nextCursor: null }),
    listUploadFolderFiles,
  };
  return { transferPort, folderPort };
}

function ScrolledHost({
  sessionId = "session-1",
  transferPort,
  folderPort,
  mounted = true,
  onRender,
}: {
  sessionId?: string;
  transferPort: ReturnType<typeof port>;
  folderPort: UploadFolderJobsPort;
  mounted?: boolean;
  onRender?: () => void;
}) {
  const folderFilesView = useFolderFilesView(sessionId);
  onRender?.();
  return (
    <div className="mp-content-scroll" data-testid="scroller">
      {mounted ? (
        <TransfersPage
          sessionId={sessionId}
          transferPort={transferPort}
          folderJobsPort={folderPort}
          queueKind="upload"
          canUpload
          folderFilesView={folderFilesView.view}
          folderFilesScrollRef={folderFilesView.scrollRef}
          onFolderFilesViewChange={folderFilesView.setView}
          onBackToFiles={vi.fn()}
          onSessionChanged={vi.fn()}
        />
      ) : (
        <div>other page</div>
      )}
    </div>
  );
}

describe("LC-106 文件夹上传文件列表", () => {
  it("lc106_the_arrow_opens_the_files_of_the_folder", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "春季套图", state: "running" });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const row = await waitFor(() => {
      const el = document.querySelector<HTMLElement>('[data-task-id="folder:j1"]');
      expect(el).not.toBeNull();
      return el!;
    });

    const buttons = within(row).getAllByRole("button");
    const lastButton = buttons[buttons.length - 1]!;
    expect(lastButton).toHaveAttribute("aria-label", "查看文件 春季套图");

    fireEvent.click(lastButton);

    expect(await screen.findByRole("heading", { name: "春季套图" })).toBeInTheDocument();
    expect(await screen.findByText("img_0001.jpg")).toBeInTheDocument();
    expect(screen.getByText(/RAW/)).toBeInTheDocument();
    expect(listFiles).toHaveBeenCalledWith(expect.objectContaining({
      expectedSessionId: "session-1",
      jobId: "j1",
      filter: "all",
      fresh: true,
    }));
  });

  it("lc106_double_click_and_enter_open_too", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "旅拍目录", state: "running" });
    const counting = makeJob({ jobId: "j2", position: 2, name: "统计中目录", state: "counting", filesTotal: null, filesDone: 0 });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job, counting], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const row = await waitFor(() => {
      const el = document.querySelector<HTMLElement>('[data-task-id="folder:j1"]');
      expect(el).not.toBeNull();
      return el!;
    });

    const countingRow = document.querySelector<HTMLElement>('[data-task-id="folder:j2"]')!;
    expect(within(countingRow).queryByRole("button", { name: "查看文件 统计中目录" })).toBeNull();

    fireEvent.doubleClick(row);
    expect(await screen.findByRole("heading", { name: "旅拍目录" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    const rowAgain = await waitFor(() => {
      const el = document.querySelector<HTMLElement>('[data-task-id="folder:j1"]');
      expect(el).not.toBeNull();
      return el!;
    });

    fireEvent.keyDown(rowAgain, { key: "Enter" });
    expect(await screen.findByRole("heading", { name: "旅拍目录" })).toBeInTheDocument();
  });

  it("lc106_a_folder_with_failures_opens_at_failed", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "有失败目录", state: "done", filesDone: 97, filesFailed: 3 });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage({
      total: 3,
      counts: { sending: 0, waiting: 0, done: 97, failed: 3 },
      items: [
        { path: "bad_1.jpg", sizeBytes: 512, state: "failed", bytesDone: 0, speedBps: 0, reason: "source_unreadable" },
      ],
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const arrow = await screen.findByRole("button", { name: "查看文件 有失败目录" });
    fireEvent.click(arrow);

    const failedChip = await screen.findByRole("button", { name: /失败\s*3/ });
    expect(failedChip).toHaveAttribute("aria-pressed", "true");
    await waitFor(() => {
      expect(listFiles).toHaveBeenCalledWith(expect.objectContaining({
        jobId: "j1",
        filter: "failed",
        fresh: true,
      }));
    });
  });

  it("lc106_head_stands_before_the_first_answer", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "未返回目录", state: "running", filesTotal: 50, filesDone: 12 });
    const pending = deferred<UploadFolderFilesPage>();
    const listFiles = vi.fn().mockReturnValue(pending.promise);
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 未返回目录" }));

    expect(screen.getByRole("heading", { name: "未返回目录" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "返回" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "文件夹上传总览" })).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "文件夹上传总览" })).toHaveTextContent("1.0 KB/s · 约剩 2 分");
    expect(screen.getByRole("button", { name: "全部" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /已完成\s*12/ })).toBeInTheDocument();
    expect(listFiles).toHaveBeenCalledWith(expect.objectContaining({ fresh: true }));

    await act(async () => {
      pending.resolve(makeFilesPage());
    });
  });

  it("lc106_only_the_visible_window_is_asked_for", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "超大目录", state: "running", filesTotal: 5000, filesDone: 100 });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage({
      total: 5000,
      counts: { sending: 1, waiting: 4899, done: 100, failed: 0 },
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 超大目录" }));

    await waitFor(() => {
      expect(listFiles).toHaveBeenCalled();
    });
    const firstCall = listFiles.mock.calls[0]![0];
    expect(firstCall.offset).toBe(0);
    expect(firstCall.limit).toBeGreaterThanOrEqual(1);
    expect(firstCall.limit).toBeLessThanOrEqual(200);
    expect(firstCall.fresh).toBe(true);

    fireEvent.click(await screen.findByRole("button", { name: /已完成\s*100/ }));
    await waitFor(() => {
      expect(listFiles.mock.calls.some(([arg]) => arg.filter === "done" && arg.fresh === false)).toBe(true);
    });
  });

  it("lc106_an_older_answer_is_dropped", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "乱序目录", state: "running", filesTotal: 20, filesDone: 5 });
    const first = deferred<UploadFolderFilesPage>();
    const second = deferred<UploadFolderFilesPage>();
    const listFiles = vi.fn()
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 乱序目录" }));
    fireEvent.click(screen.getByRole("button", { name: /已完成\s*5/ }));

    await act(async () => {
      second.resolve(makeFilesPage({
        total: 1,
        counts: { sending: 0, waiting: 15, done: 5, failed: 0 },
        items: [{ path: "new_done.jpg", sizeBytes: 100, state: "done", bytesDone: 100, speedBps: 0, reason: null }],
      }));
    });
    expect(await screen.findByText("new_done.jpg")).toBeInTheDocument();

    await act(async () => {
      first.resolve(makeFilesPage({
        total: 1,
        counts: { sending: 1, waiting: 14, done: 5, failed: 0 },
        items: [{ path: "stale_all.jpg", sizeBytes: 100, state: "sending", bytesDone: 10, speedBps: 10, reason: null }],
      }));
    });
    expect(screen.getByText("new_done.jpg")).toBeInTheDocument();
    expect(screen.queryByText("stale_all.jpg")).toBeNull();
  });

  it("lc106_back_returns_to_the_list_at_its_place", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "滚动目录", state: "running" });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const scroller = screen.getByTestId("scroller");
    const arrow = await screen.findByRole("button", { name: "查看文件 滚动目录" });
    scroller.scrollTop = 320;
    fireEvent.click(arrow);

    expect(await screen.findByRole("heading", { name: "滚动目录" })).toBeInTheDocument();
    scroller.scrollTop = 0;

    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "查看文件 滚动目录" })).toBeInTheDocument();
      expect(scroller.scrollTop).toBe(320);
    });
  });

  it("lc106_another_page_and_back_keeps_folder_chip_and_place", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "保持状态目录", state: "running", filesTotal: 50, filesDone: 10 });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage({
      total: 10,
      counts: { sending: 1, waiting: 39, done: 10, failed: 0 },
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);

    const { rerender } = render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} mounted />);
    const scroller = screen.getByTestId("scroller");

    fireEvent.click(await screen.findByRole("button", { name: "查看文件 保持状态目录" }));
    fireEvent.click(await screen.findByRole("button", { name: /已完成\s*10/ }));

    scroller.scrollTop = 240;
    fireEvent.scroll(scroller);

    // Unmount 传输 (visit another page) and mount it again.
    rerender(<ScrolledHost transferPort={transferPort} folderPort={folderPort} mounted={false} />);
    expect(screen.queryByRole("heading", { name: "保持状态目录" })).toBeNull();
    scroller.scrollTop = 0;

    rerender(<ScrolledHost transferPort={transferPort} folderPort={folderPort} mounted />);
    expect(await screen.findByRole("heading", { name: "保持状态目录" })).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByRole("button", { name: /已完成\s*10/ })).toHaveAttribute("aria-pressed", "true");
      expect(scroller.scrollTop).toBe(240);
    });
  });

  it("lc106_a_change_of_the_folder_reads_the_window_again", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "变化目录", state: "running", filesTotal: 100, filesDone: 10 });
    const updatedJob = makeJob({ jobId: "j1", position: 1, name: "变化目录", state: "running", filesTotal: 100, filesDone: 11, bytesDone: 11 * 1024 });
    let emit: ((event: TransferEvent) => void) | undefined;
    const listFiles = vi.fn()
      .mockResolvedValueOnce(makeFilesPage({
        total: 100,
        counts: { sending: 1, waiting: 89, done: 10, failed: 0 },
        items: [{ path: "first.jpg", sizeBytes: 1024, state: "sending", bytesDone: 512, speedBps: 256, reason: null }],
      }))
      .mockResolvedValueOnce(makeFilesPage({
        total: 100,
        counts: { sending: 1, waiting: 88, done: 11, failed: 0 },
        items: [{ path: "second.jpg", sizeBytes: 1024, state: "sending", bytesDone: 256, speedBps: 512, reason: null }],
      }));
    const { transferPort, folderPort } = createPorts([job], listFiles);
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emit = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 变化目录" }));
    expect(await screen.findByText("first.jpg")).toBeInTheDocument();
    expect(listFiles).toHaveBeenCalledTimes(1);
    expect(listFiles.mock.calls[0]![0]).toMatchObject({ fresh: true });

    await act(async () => {
      emit?.({
        kind: "folders",
        sessionId: "session-1",
        revision: 1,
        changed: [updatedJob],
        removed: [],
        total: computeFolderTotal([updatedJob]),
      });
    });

    expect(await screen.findByText("second.jpg")).toBeInTheDocument();
    expect(listFiles).toHaveBeenCalledTimes(2);
    expect(listFiles.mock.calls[1]![0]).toMatchObject({ fresh: false });
  });

  it("lc106_a_removed_folder_closes_its_page", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "会被移除目录", state: "running", filesTotal: 20, filesDone: 2 });
    let emit: ((event: TransferEvent) => void) | undefined;
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job], listFiles);
    vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
      emit = onEvent;
      onEvent({ kind: "snapshot", ...snapshot(0) });
      return vi.fn();
    });

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 会被移除目录" }));
    expect(await screen.findByRole("heading", { name: "会被移除目录" })).toBeInTheDocument();

    await act(async () => {
      emit?.({
        kind: "folders",
        sessionId: "session-1",
        revision: 1,
        changed: [],
        removed: ["j1"],
        total: computeFolderTotal([]),
      });
    });

    await waitFor(() => {
      expect(screen.queryByRole("heading", { name: "会被移除目录" })).toBeNull();
      expect(screen.getByRole("heading", { name: "传输" })).toBeInTheDocument();
    });
  });

  it("lc106_pause_in_the_page_changes_at_once_and_rolls_back", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "可暂停目录", state: "running", filesTotal: 50, filesDone: 10 });
    const controlPending = deferred<UploadFolders>();
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage({
      total: 50,
      counts: { sending: 1, waiting: 39, done: 10, failed: 0 },
      items: [
        { path: "waiting_file.jpg", sizeBytes: 1024, state: "waiting", bytesDone: 0, speedBps: 0, reason: null },
      ],
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);
    vi.mocked(folderPort.controlUploadFolders).mockReturnValue(controlPending.promise);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 可暂停目录" }));
    expect(await screen.findByText("waiting_file.jpg")).toBeInTheDocument();

    const pauseBtn = screen.getByRole("button", { name: "暂停" });
    fireEvent.click(pauseBtn);

    // Optimistic state updates in the same frame before the backend answers.
    expect(screen.getByRole("button", { name: "继续" })).toBeInTheDocument();
    expect(screen.getByText("已暂停")).toBeInTheDocument();

    // Backend refuses: roll back to running.
    await act(async () => {
      controlPending.reject(new Error("control failed"));
    });

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "暂停" })).toBeInTheDocument();
      expect(screen.getByText("等待中")).toBeInTheDocument();
    });
  });

  it("lc106_back_to_a_list_at_the_top_shows_its_top", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "顶部目录", state: "running" });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const scroller = screen.getByTestId("scroller");
    const arrow = await screen.findByRole("button", { name: "查看文件 顶部目录" });
    scroller.scrollTop = 0;
    fireEvent.click(arrow);

    expect(await screen.findByRole("heading", { name: "顶部目录" })).toBeInTheDocument();
    // Simulate scrolling deep inside the shared scroller while viewing folder files.
    scroller.scrollTop = 960;
    fireEvent.scroll(scroller);

    fireEvent.click(screen.getByRole("button", { name: "返回" }));
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "查看文件 顶部目录" })).toBeInTheDocument();
      expect(scroller.scrollTop).toBe(0);
    });
  });

  it("lc106_a_folder_opened_from_the_middle_starts_at_its_top", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "中部目录", state: "running" });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage());
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const scroller = screen.getByTestId("scroller");
    const arrow = await screen.findByRole("button", { name: "查看文件 中部目录" });
    scroller.scrollTop = 1280;
    fireEvent.click(arrow);

    expect(await screen.findByRole("heading", { name: "中部目录" })).toBeInTheDocument();
    expect(scroller.scrollTop).toBe(0);
  });

  it("lc106_scrolling_renders_nothing_above_the_page", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "零重绘目录", state: "running" });
    const listFiles = vi.fn().mockResolvedValue(makeFilesPage({
      total: 100,
      counts: { sending: 1, waiting: 89, done: 10, failed: 0 },
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);
    const onRender = vi.fn();

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} onRender={onRender} />);
    const scroller = screen.getByTestId("scroller");
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 零重绘目录" }));
    expect(await screen.findByRole("heading", { name: "零重绘目录" })).toBeInTheDocument();

    const rendersBefore = onRender.mock.calls.length;
    for (const top of [120, 240, 360, 480, 600]) {
      scroller.scrollTop = top;
      fireEvent.scroll(scroller);
    }
    expect(onRender.mock.calls.length).toBe(rendersBefore);
  });

  it("lc106_scrolling_asks_in_steps", async () => {
    const job = makeJob({ jobId: "j1", position: 1, name: "步进目录", state: "running", filesTotal: 500, filesDone: 0 });
    const listFiles = vi.fn().mockImplementation(async ({ offset, limit }) => makeFilesPage({
      total: 500,
      counts: { sending: 1, waiting: 499, done: 0, failed: 0 },
      items: Array.from({ length: limit }, (_, idx) => ({
        path: `img_${String(offset + idx + 1).padStart(4, "0")}.jpg`,
        sizeBytes: 1024,
        state: "waiting" as const,
        bytesDone: 0,
        speedBps: 0,
        reason: null,
      })),
    }));
    const { transferPort, folderPort } = createPorts([job], listFiles);

    render(<ScrolledHost transferPort={transferPort} folderPort={folderPort} />);
    const scroller = screen.getByTestId("scroller");
    fireEvent.click(await screen.findByRole("button", { name: "查看文件 步进目录" }));

    await waitFor(() => expect(listFiles).toHaveBeenCalledTimes(1));
    expect(listFiles.mock.calls[0]![0]).toMatchObject({ offset: 0, limit: 40 });

    // Scrolling inside the first step (0..39) asks nothing more.
    for (const top of [300, 600, 1000]) {
      await act(async () => {
        scroller.scrollTop = top;
        fireEvent.scroll(scroller);
        await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
      });
    }
    expect(listFiles).toHaveBeenCalledTimes(1);

    // Crossing into the next step asks with offset rounded down to a multiple of 20.
    await act(async () => {
      scroller.scrollTop = 1300;
      fireEvent.scroll(scroller);
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    await waitFor(() => expect(listFiles).toHaveBeenCalledTimes(2));
    const second = listFiles.mock.calls[1]![0];
    expect(second.offset).toBe(20);
    expect(second.offset % 20).toBe(0);
    expect(second.limit % 20).toBe(0);
    expect(second.limit).toBeGreaterThanOrEqual(40);
    expect(second.limit).toBeLessThanOrEqual(200);

    // Scrolling within the new step asks nothing more.
    await act(async () => {
      scroller.scrollTop = 1600;
      fireEvent.scroll(scroller);
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });
    expect(listFiles).toHaveBeenCalledTimes(2);
  });
});
