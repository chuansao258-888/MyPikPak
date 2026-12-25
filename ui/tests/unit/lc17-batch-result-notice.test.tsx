import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { BatchResultNotice, FeedbackProvider } from "../../src/components";
import { FeedbackToastHost, TOAST_VISIBLE_MS } from "../../src/components/Toast";
import { UploadAdmissionNotice } from "../../src/features/uploads";
import { zhCN } from "../../src/locales/zh-CN";

const baseLabels = {
  groupSucceededLabel: zhCN.batchRename.renamedSucceededLabel,
  groupFailedLabel: zhCN.batchRename.failedLabel,
  groupSkippedLabel: zhCN.shell.components.batchSkipped,
  groupUnknownLabel: zhCN.files.batchUnknownLabel,
  retryFailedLabel: zhCN.files.retryFailedLabel,
  reconcileLabel: zhCN.files.reconcileLabel,
  closeLabel: zhCN.files.closeLabel,
};

afterEach(() => {
  vi.useRealTimers();
});

describe("LC-17 BatchResultNotice", () => {
  it("renders the shared Toast with succeeded label and optional undo action when every item succeeded, and auto-closes", () => {
    vi.useFakeTimers();
    const onClose = vi.fn();
    const onUndo = vi.fn();
    const { container } = render(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <BatchResultNotice
          results={[
            { entryId: "1", name: "a.txt", outcome: "succeeded" },
            { entryId: "2", name: "b.txt", outcome: "succeeded" },
          ]}
          {...baseLabels}
          action={{ label: zhCN.files.undoAction, onClick: onUndo }}
          onClose={onClose}
        />
      </FeedbackProvider>,
    );

    expect(container.querySelector(".mp-batch-result")).toBeNull();
    const toast = container.querySelector(".mp-toast");
    expect(toast).not.toBeNull();
    expect(screen.getByText("已重命名 2 项")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: zhCN.files.undoAction })).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(TOAST_VISIBLE_MS + 50);
    });
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onUndo).not.toHaveBeenCalled();
  });

  it("F03 withdraws an unmounted success before a later failure result appears", () => {
    vi.useFakeTimers();
    const expired = vi.fn();
    const laterClose = vi.fn();
    const screenFor = (phase: "success" | "running" | "failure") => (
      <FeedbackProvider>
        {phase === "success" && <BatchResultNotice {...baseLabels}
          results={[{ entryId: "a", name: "A", outcome: "succeeded" }]} onClose={expired} />}
        {phase === "failure" && <BatchResultNotice {...baseLabels}
          results={[{ entryId: "b", name: "B", outcome: "failed" }]} onClose={laterClose} />}
      </FeedbackProvider>
    );
    const view = render(screenFor("success"));
    expect(screen.getByText("已重命名 1 项")).toBeVisible();
    view.rerender(screenFor("running"));
    expect(screen.queryByText("已重命名 1 项")).toBeNull();
    view.rerender(screenFor("failure"));
    act(() => vi.advanceTimersByTime(TOAST_VISIBLE_MS + 50));
    expect(screen.getByText("B")).toBeVisible();
    expect(expired).not.toHaveBeenCalled();
    expect(laterClose).not.toHaveBeenCalled();
  });

  it("triggers undo action and closes when the toast action is clicked", () => {
    const onClose = vi.fn();
    const onUndo = vi.fn();
    render(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <BatchResultNotice
          results={[{ entryId: "1", name: "a.txt", outcome: "succeeded" }]}
          {...baseLabels}
          action={{ label: zhCN.files.undoAction, onClick: onUndo }}
          onClose={onClose}
        />
      </FeedbackProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: zhCN.files.undoAction }));
    expect(onUndo).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("F03 replacing a success result with another binds undo and close to the newer result only", () => {
    const firstClose = vi.fn();
    const firstUndo = vi.fn();
    const secondClose = vi.fn();
    const secondUndo = vi.fn();
    const view = render(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <BatchResultNotice key="batch-1" {...baseLabels}
          results={[{ entryId: "a", name: "A", outcome: "succeeded" }]}
          action={{ label: zhCN.files.undoAction, onClick: firstUndo }} onClose={firstClose} />
      </FeedbackProvider>,
    );
    view.rerender(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <BatchResultNotice key="batch-2" {...baseLabels}
          results={[{ entryId: "b", name: "B", outcome: "succeeded" }, { entryId: "c", name: "C", outcome: "succeeded" }]}
          action={{ label: zhCN.files.undoAction, onClick: secondUndo }} onClose={secondClose} />
      </FeedbackProvider>,
    );
    expect(screen.getByText("已重命名 2 项")).toBeVisible();
    fireEvent.click(screen.getByRole("button", { name: zhCN.files.undoAction }));
    expect(firstUndo).not.toHaveBeenCalled();
    expect(firstClose).not.toHaveBeenCalled();
    expect(secondUndo).toHaveBeenCalledTimes(1);
    expect(secondClose).toHaveBeenCalledTimes(1);
  });

  it("keeps the card with one status icon per group and no second outer icon when any item failed, skipped, or is unknown", () => {
    const { container } = render(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <BatchResultNotice
          results={[
            { entryId: "1", name: "ok.txt", outcome: "succeeded" },
            { entryId: "2", name: "bad.txt", outcome: "failed" },
            { entryId: "3", name: "skip.txt", outcome: "skipped" },
            { entryId: "4", name: "unk.txt", outcome: "unknown" },
          ]}
          {...baseLabels}
          onClose={vi.fn()}
        />
      </FeedbackProvider>,
    );

    expect(container.querySelector(".mp-toast")).toBeNull();
    const card = container.querySelector(".mp-batch-result");
    expect(card).not.toBeNull();
    expect(card!.querySelector(".mp-notice-icon")).toBeNull();
    const groups = card!.querySelectorAll(".mp-batch-group");
    expect(groups).toHaveLength(4);
    for (const group of groups) {
      expect(group.querySelectorAll("h3 svg")).toHaveLength(1);
    }
  });

  it("keeps UploadAdmissionNotice as an inline card with one icon per group when an item is rejected", () => {
    const { container } = render(
      <FeedbackProvider dismissLabel={zhCN.common.close}>
        <UploadAdmissionNotice
          result={{
            requestId: "req-1",
            expandedFileCount: 2,
            emptyDirectoryCount: 0,
            acceptedCount: 1,
            rejectedCount: 1,
            items: [
              {
                uploadId: "u1",
                errorCode: null,
                emptyDirectory: false,
                candidate: {
                  sourceGrantId: "g1",
                  kind: "file",
                  displayName: "a.txt",
                  relativeDir: "",
                  fileCount: 1,
                  emptyDirectoryCount: 0,
                  totalBytes: 10,
                },
              },
              {
                uploadId: null,
                errorCode: "invalid_name",
                emptyDirectory: false,
                candidate: {
                  sourceGrantId: "g2",
                  kind: "file",
                  displayName: "b.txt",
                  relativeDir: "",
                  fileCount: 1,
                  emptyDirectoryCount: 0,
                  totalBytes: 10,
                },
              },
            ],
          }}
          onClose={vi.fn()}
        />
      </FeedbackProvider>,
    );

    expect(container.querySelector(".mp-toast")).toBeNull();
    const card = container.querySelector(".mp-batch-result");
    expect(card).not.toBeNull();
    expect(card!.querySelector(".mp-notice-icon")).toBeNull();
    expect(card!.querySelectorAll(".mp-batch-group h3 svg")).toHaveLength(2);
  });

  it("F8 a card in a hidden kept page leaves the toast of the visible page, and a visible card dismisses it", () => {
    const onDone = vi.fn();
    const toast = { key: 1, message: "打包完成" };
    const card = (key: string) => <BatchResultNotice key={key} {...baseLabels}
      results={[{ entryId: "a", name: "A", outcome: "failed" }]} onClose={vi.fn()} />;
    const view = render(<div><FeedbackToastHost item={toast} onDone={onDone} /></div>);
    expect(screen.getByText("打包完成")).toBeVisible();
    view.rerender(<div>
      <FeedbackToastHost item={toast} onDone={onDone} />
      <div className="mp-files-keepalive" style={{ display: "none" }} inert={true}>{card("hidden")}</div>
    </div>);
    expect(screen.getByText("打包完成")).toBeVisible();
    expect(onDone).not.toHaveBeenCalled();
    view.rerender(<div>
      <FeedbackToastHost item={toast} onDone={onDone} />
      <div className="mp-files-keepalive">{card("visible")}</div>
    </div>);
    expect(onDone).toHaveBeenCalledOnce();
  });

  it("F8 unmounting a card during its exit cancels the exit and never calls onClose", async () => {
    const onClose = vi.fn();
    const view = render(
      <BatchResultNotice {...baseLabels}
        results={[{ entryId: "a", name: "A", outcome: "failed" }]} onClose={onClose} />,
    );
    const card = view.container.querySelector<HTMLElement>(".mp-batch-result")!;
    let rejectExit!: (reason?: unknown) => void;
    let resolveExit!: () => void;
    const finished = new Promise<void>((resolve, reject) => { resolveExit = resolve; rejectExit = reject; });
    const cancel = vi.fn(() => rejectExit(new Error("cancelled")));
    Object.defineProperty(card, "animate", { value: vi.fn(() => ({ finished, cancel })) });
    fireEvent.click(within(card).getByRole("button", { name: "关闭" }));
    expect(cancel).not.toHaveBeenCalled();
    view.unmount();
    expect(cancel).toHaveBeenCalledOnce();
    resolveExit();
    await Promise.resolve();
    await Promise.resolve();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("F9 an exit that ended right before the unmount does not close the next card", async () => {
    const onClose = vi.fn();
    const view = render(<BatchResultNotice key="first" {...baseLabels}
      results={[{ entryId: "a", name: "A", outcome: "failed" }]} onClose={onClose} />);
    const card = view.container.querySelector<HTMLElement>(".mp-batch-result")!;
    let resolveExit!: () => void;
    const finished = new Promise<void>((resolve) => { resolveExit = resolve; });
    Object.defineProperty(card, "animate", { value: vi.fn(() => ({ finished, cancel: vi.fn() })) });
    fireEvent.click(within(card).getByRole("button", { name: "关闭" }));
    resolveExit();
    view.rerender(<BatchResultNotice key="second" {...baseLabels}
      results={[{ entryId: "b", name: "B", outcome: "failed" }]} onClose={onClose} />);
    await Promise.resolve();
    await Promise.resolve();
    expect(onClose).not.toHaveBeenCalled();
  });
});
