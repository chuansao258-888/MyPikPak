import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useRef, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { FeedbackProvider, FeedbackRegion } from "../../src/components";
import { useTransferHub } from "../../src/app/hooks/useTransferHub";
import type { AppRoute } from "../../src/app/routes";
import type { DriveEntry } from "../../src/features/files";
import { SettingsModal, useSettings, type SettingsPort } from "../../src/features/settings";
import type { TransferPort } from "../../src/features/transfers";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";

function Harness({ port, onAsk }: { port: SettingsPort; onAsk?: (ask: boolean) => void }) {
  const settings = useSettings({ port, sessionId: "s1", open: true, onAskBeforeDownloadChanged: onAsk });
  return <SettingsModal open port={port} settings={settings} onClose={() => {}} />;
}

const sampleEntry: DriveEntry = {
  id: "f1",
  name: "video.mp4",
  kind: "file",
  category: "video",
  sizeBytes: 1024,
  modifiedAt: "2026-11-25T00:00:00Z",
  starred: false,
};

function createTransferMock(enqueueImpl: TransferPort["enqueueDownload"]): TransferPort {
  return {
    async getSnapshot({ expectedSessionId }) {
      return { sessionId: expectedSessionId, revision: 1, tasks: [] };
    },
    subscribe({ expectedSessionId, onEvent }) {
      onEvent({ kind: "snapshot", sessionId: expectedSessionId, revision: 1, tasks: [] });
      return () => {};
    },
    async prepareDestination() {
      return { destinationGrant: "g1", destinationLabel: "下载" };
    },
    async pickDestination() {
      return { cancelled: true };
    },
    enqueueDownload: enqueueImpl,
    async controlTask() {
      throw new Error("not implemented");
    },
    async removeRecords() {
      throw new Error("not implemented");
    },
    async reveal() {
      throw new Error("not implemented");
    },
  };
}

describe("Settings transfer, download and notifications sections", () => {
  it("lc105_two_choices_in_the_settings", async () => {
    const port = createSyntheticSettingsPort();
    const update = vi.spyOn(port, "update");
    render(<Harness port={port} />);
    fireEvent.click(await screen.findByRole("button", { name: "传输" }));
    expect(screen.getByText("同时传输")).toBeInTheDocument();
    expect(screen.getByText("最多 10 个。文件多而小的时候，数字大一些更快。")).toBeInTheDocument();
    expect(screen.getByText("最多 5 个。")).toBeInTheDocument();
    const upload = screen.getByRole("combobox", { name: "同时上传数" });
    const download = screen.getByRole("combobox", { name: "同时下载数" });
    expect(upload).toHaveTextContent("5 个");
    expect(download).toHaveTextContent("5 个");
    fireEvent.click(upload);
    expect(screen.getAllByRole("option")).toHaveLength(10);
    fireEvent.click(screen.getByRole("option", { name: "10 个" }));
    await waitFor(() => expect(upload).toHaveTextContent("10 个"));
    expect(update).toHaveBeenCalledWith(expect.objectContaining({ key: "transfer.max_concurrent_uploads" }));
    fireEvent.click(download);
    expect(screen.getAllByRole("option")).toHaveLength(5);
    fireEvent.click(screen.getByRole("option", { name: "4 个" }));
    await waitFor(() => expect(download).toHaveTextContent("4 个"));
    expect(update).toHaveBeenCalledWith(expect.objectContaining({ key: "transfer.max_concurrent" }));
  });

  it("lc105_a_refused_choice_goes_back", async () => {
    const port = createSyntheticSettingsPort();
    let refuse!: (value: { status: "storage_failed" }) => void;
    vi.spyOn(port, "update").mockImplementation(() => new Promise((resolve) => { refuse = resolve; }));
    render(<Harness port={port} />);
    fireEvent.click(await screen.findByRole("button", { name: "传输" }));
    const upload = screen.getByRole("combobox", { name: "同时上传数" });
    fireEvent.click(upload);
    fireEvent.click(screen.getByRole("option", { name: "10 个" }));
    expect(upload).toHaveTextContent("10 个");
    await act(async () => refuse({ status: "storage_failed" }));
    await waitFor(() => expect(upload).toHaveTextContent("5 个"));
    expect(screen.getByText("保存失败，已恢复原设置。")).toBeInTheDocument();
  });

  it("validates rate limit bounds and updates askBeforeDownload", async () => {
    const onAsk = vi.fn();
    const port = createSyntheticSettingsPort("default");
    render(<Harness port={port} onAsk={onAsk} />);
    fireEvent.click(await screen.findByRole("button", { name: "下载到 PC" }));

    const input = await screen.findByRole("textbox", { name: "全局下载限速" });
    fireEvent.change(input, { target: { value: "2000000" } });
    fireEvent.click(screen.getByRole("button", { name: "应用" }));
    expect(screen.getByText("请输入 0 到 1,048,576 之间的整数。")).toBeInTheDocument();

    fireEvent.change(input, { target: { value: "4096" } });
    fireEvent.click(screen.getByRole("button", { name: "应用" }));
    await waitFor(() => expect(input).not.toBeDisabled());
    expect(screen.queryByText("已保存")).toBeNull();

    const askToggle = screen.getByRole("switch", { name: "下载前询问保存位置" });
    fireEvent.click(askToggle);
    await waitFor(() => expect(onAsk).toHaveBeenLastCalledWith(false));
  });

  it("shows persistent permission notice, cache size (M7B-U-10), and confirms cache clear", async () => {
    const port = createSyntheticSettingsPort("os-denied");
    render(<Harness port={port} />);
    fireEvent.click(await screen.findByRole("button", { name: "通知" }));

    expect(await screen.findByText(/系统通知权限未开启/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "关于" }));
    expect(await screen.findByText(/当前缓存占用：12\.0 MB/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "清理缓存" }));
    expect(await screen.findByRole("dialog", { name: "确认清理索引缓存？" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "确认清理" }));
    await waitFor(() => expect(screen.getByText(/已清理本地索引缓存/)).toBeInTheDocument());
  });

  it("shows 计算中… when cacheBytes is null and keeps clear button usable (PERF-R5c)", async () => {
    const base = createSyntheticSettingsPort("default");
    const port: SettingsPort = {
      ...base,
      async get(input) {
        const snap = await base.get(input);
        return { ...snap, summary: { ...snap.summary, cacheBytes: null } };
      },
    };
    render(<Harness port={port} />);
    fireEvent.click(await screen.findByRole("button", { name: "关于" }));

    expect(await screen.findByText(/当前缓存占用：计算中…/)).toBeInTheDocument();
    const clearBtn = screen.getByRole("button", { name: "清理缓存" });
    expect(clearBtn).toBeEnabled();
    fireEvent.click(clearBtn);
    expect(await screen.findByRole("dialog", { name: "确认清理索引缓存？" })).toBeInTheDocument();
  });

  it("M7B-U-12: unknown and definite enqueue failures stay in the transfer hub without reopening confirmation", async () => {
    const seenRequestIds: string[] = [];
    const onEnqueuedNotice = vi.fn();
    const unknownPort = createTransferMock(async ({ requestId }) => {
      seenRequestIds.push(requestId);
      throw { code: "outcome_unknown", messageKey: "transfers.outcome_unknown", retry: "reconcile" };
    });

    function HubHarness({ transferPort, entry = sampleEntry }: { transferPort: TransferPort; entry?: DriveEntry }) {
      const ref = useRef<string | null>("s1");
      const [page, setPage] = useState<AppRoute>("files");
      const [, setRev] = useState(0);
      const hub = useTransferHub({
        sessionId: "s1",
        activeSessionIdRef: ref,
        transferPort,
        canDownload: true,
        canUpload: false,
        canListCloud: false,
        cloudSnapshot: null,
        askBeforeDownload: false,
        openSegment: () => setPage("transfers"),
        setContentRevision: setRev,
        onEnqueuedNotice,
      });
      const row = hub.transferRows.find((task) => task.sourceEntryId === entry.id);
      return (
        <div>
          <span data-testid="page">{page}</span>
          <span data-testid="notice">{hub.transferNotice ?? ""}</span>
          <span data-testid="has-dialog">{String(Boolean(hub.downloadRequest))}</span>
          <span data-testid={`row-${entry.id}`} data-pending-kind={row?.pendingKind}>{row?.error?.code}</span>
          <FeedbackRegion id="app" />
          <button type="button" onClick={() => hub.handleDownload([entry])}>dl</button>
        </div>
      );
    }

    const { rerender } = render(
      <FeedbackProvider dismissLabel="关闭">
        <HubHarness transferPort={unknownPort} />
      </FeedbackProvider>,
    );
    await act(async () => {
      fireEvent.click(screen.getByText("dl"));
    });
    const unknownRow = screen.getByTestId("row-f1");
    await waitFor(() => expect(unknownRow).toHaveAttribute("data-pending-kind", "notAdded"), { timeout: 1_000 });
    expect(unknownRow).toHaveTextContent("outcome_unknown");
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(screen.getByRole("alert")).toHaveClass("mp-inline-notice", "mp-inline-notice--error");
    expect(screen.getByTestId("notice")).toBeEmptyDOMElement();
    expect(screen.getByTestId("page")).toHaveTextContent("files");
    expect(screen.getByTestId("has-dialog")).toHaveTextContent("false");

    const failPort = createTransferMock(async ({ requestId }) => {
      seenRequestIds.push(requestId);
      throw { code: "network_failed", messageKey: "transfers.enqueue_failed", retry: "manual" };
    });
    rerender(
      <FeedbackProvider dismissLabel="关闭">
        <HubHarness transferPort={failPort} entry={{ ...sampleEntry, id: "sample-entry-2" }} />
      </FeedbackProvider>,
    );
    await act(async () => {
      fireEvent.click(screen.getByText("dl"));
    });
    const failedRow = screen.getByTestId("row-sample-entry-2");
    await waitFor(() => expect(failedRow).toHaveAttribute("data-pending-kind", "notAdded"), { timeout: 1_000 });
    expect(failedRow).toHaveTextContent("network_failed");
    expect(screen.getAllByRole("alert")).toHaveLength(2);
    expect(screen.getByTestId("notice")).toBeEmptyDOMElement();
    expect(screen.getByTestId("page")).toHaveTextContent("files");
    expect(screen.getByTestId("has-dialog")).toHaveTextContent("false");
    expect(seenRequestIds).toHaveLength(2);
    expect(seenRequestIds[1]).not.toBe(seenRequestIds[0]);
  });

  it("M7B-I-01: askBeforeDownload=false opens dialog when fellBack=true and enqueues directly when fellBack=false", async () => {
    let fellBack = true;
    const onEnqueued = vi.fn();
    const onEnqueuedNotice = vi.fn<(message: string, icon?: "check" | "alert", action?: { label: string; onClick: () => void }) => void>();
    const enqueueSpy = vi.fn<TransferPort["enqueueDownload"]>(async ({ expectedSessionId }) => ({
      acceptedTransferIds: ["t1"],
      snapshot: { sessionId: expectedSessionId, revision: 2, tasks: [] },
      partialFailures: [],
    }));
    const port: TransferPort = {
      ...createTransferMock(enqueueSpy),
      async prepareDestination() {
        return { destinationGrant: "g-fb", destinationLabel: "系统下载", fellBack };
      },
    };

    function HubHarness() {
      const ref = useRef<string | null>("s1");
      const [page, setPage] = useState<AppRoute>("files");
      const [, setRev] = useState(0);
      const hub = useTransferHub({
        sessionId: "s1",
        activeSessionIdRef: ref,
        transferPort: port,
        canDownload: true,
        canUpload: false,
        canListCloud: false,
        cloudSnapshot: null,
        askBeforeDownload: false,
        openSegment: () => setPage("transfers"),
        setContentRevision: setRev,
        onEnqueuedNotice,
      });
      return (
        <div>
          <span data-testid="page">{page}</span>
          <span data-testid="has-dialog">{String(Boolean(hub.downloadRequest))}</span>
          <button type="button" onClick={() => hub.handleDownload([sampleEntry], onEnqueued)}>dl</button>
        </div>
      );
    }

    render(<HubHarness />);
    await act(async () => {
      fireEvent.click(screen.getByText("dl"));
    });
    await waitFor(() => expect(screen.getByTestId("has-dialog")).toHaveTextContent("true"));
    expect(enqueueSpy).not.toHaveBeenCalled();
    expect(onEnqueued).not.toHaveBeenCalled();

    fellBack = false;
    await act(async () => {
      fireEvent.click(screen.getByText("dl"));
    });
    await waitFor(() => expect(enqueueSpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(onEnqueued).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId("page")).toHaveTextContent("files");
    await waitFor(() => expect(onEnqueuedNotice).toHaveBeenCalled());
    const action = onEnqueuedNotice.mock.lastCall?.[2];
    expect(action?.label).toBe("查看");
    act(() => action!.onClick());
    expect(screen.getByTestId("page")).toHaveTextContent("transfers");
  });
});
