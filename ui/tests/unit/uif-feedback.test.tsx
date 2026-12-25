// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  BatchResultNotice,
  FeedbackProvider,
  FeedbackRegion,
  useFeedback,
  useOptionalFeedback,
  type FeedbackPublishInput,
} from "../../src/components";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

function FeedbackHarness({ inputs }: { inputs: Record<string, FeedbackPublishInput> }) {
  const { publish, announce } = useFeedback();
  return (
    <>
      {Object.entries(inputs).map(([label, input]) => (
        <button key={label} type="button" onClick={() => publish(input)}>{label}</button>
      ))}
      <button type="button" onClick={() => announce("announced")}>announce</button>
      <FeedbackRegion id="app" />
      <FeedbackRegion id="page-a" />
      <FeedbackRegion id="page-b" />
    </>
  );
}

it("UI-70 opening a batch card dismisses the toast already in the slot", () => {
  const onDone = vi.fn();
  const view = (showCard: boolean) => <FeedbackProvider>
    <FeedbackHarness inputs={{ publish: { kind: "success", message: "打包完成", onDone } }} />
    {showCard && <BatchResultNotice results={[{ entryId: "a", name: "空归档夹", outcome: "failed" }]}
      groupSucceededLabel={(n) => `成功 ${n} 项`} groupFailedLabel={(n) => `失败 ${n} 项`}
      groupUnknownLabel={(n) => `结果未知 ${n} 项`} retryFailedLabel="仅重试失败项" reconcileLabel="重新核对"
      closeLabel="关闭" onClose={vi.fn()} />}
  </FeedbackProvider>;
  const { rerender } = render(view(false));
  fireEvent.click(screen.getByRole("button", { name: "publish" }));
  expect(screen.getByText("打包完成")).toBeVisible();
  rerender(view(true));
  expect(screen.queryByText("打包完成")).toBeNull();
  expect(onDone).toHaveBeenCalledOnce();
  expect(screen.getByText("失败 1 项")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "publish" }));
  expect(screen.getByText("打包完成")).toBeVisible();
  expect(screen.getByText("失败 1 项")).toBeVisible();
});

describe("UIF R17 feedback entry point", () => {
  it("feedback_error_renders_inline_never_toast", () => {
    vi.useFakeTimers();
    const onDone = vi.fn();
    render(
      <FeedbackProvider>
        <FeedbackHarness inputs={{
          fail: { kind: "error", tone: "error", message: "保存失败", onDone },
          successErrorTone: { kind: "success", tone: "error", message: "仍然失败", onDone },
        }} />
      </FeedbackProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "fail" }));
    expect(screen.getByRole("alert")).toHaveTextContent("保存失败");
    expect(screen.getByRole("alert").closest(".mp-inline-notice")).not.toBeNull();
    expect(document.querySelector(".mp-toast")).toBeNull();
    expect(onDone).not.toHaveBeenCalled();

    act(() => { vi.advanceTimersByTime(5000); });
    expect(screen.getByText("保存失败")).toBeInTheDocument();
    expect(document.querySelector(".mp-toast")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "successErrorTone" }));
    expect(screen.getByText("仍然失败")).toBeInTheDocument();
    expect(document.querySelector(".mp-toast")).toBeNull();
  });

  it("feedback_undo_replacement_clears_old", () => {
    vi.useFakeTimers();
    const oldUndo = vi.fn();
    const newDone = vi.fn();
    render(
      <FeedbackProvider>
        <FeedbackHarness inputs={{
          move: {
            kind: "success",
            tone: "success",
            message: "已移动到 归档",
            action: { label: "撤销", onClick: oldUndo },
            onDone: oldUndo,
          },
          trash: { kind: "success", tone: "success", message: "已移到回收站 1 项", onDone: newDone },
        }} />
      </FeedbackProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "move" }));
    expect(screen.getByText("已移动到 归档")).toBeInTheDocument();
    expect(document.querySelectorAll(".mp-toast")).toHaveLength(1);
    expect(screen.getByRole("button", { name: "撤销" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "trash" }));
    expect(oldUndo).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("已移动到 归档")).toBeNull();
    expect(screen.queryByRole("button", { name: "撤销" })).toBeNull();
    expect(screen.getByText("已移到回收站 1 项")).toBeInTheDocument();
    expect(document.querySelectorAll(".mp-toast")).toHaveLength(1);
    expect(newDone).not.toHaveBeenCalled();
  });

  it("feedback_renewal_keeps_one_toast_and_refreshes_action", () => {
    vi.useFakeTimers();
    const firstDone = vi.fn();
    const secondDone = vi.fn();
    render(
      <FeedbackProvider>
        <FeedbackHarness inputs={{
          first: { kind: "success", tone: "success", message: "复制完成", onDone: firstDone },
          second: { kind: "success", tone: "success", message: "复制完成", onDone: secondDone },
        }} />
      </FeedbackProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "first" }));
    const toast = document.querySelector(".mp-toast");
    expect(toast).not.toBeNull();
    act(() => { vi.advanceTimersByTime(3000); });
    fireEvent.click(screen.getByRole("button", { name: "second" }));
    expect(document.querySelector(".mp-toast")).toBe(toast);
    expect(document.querySelectorAll(".mp-toast")).toHaveLength(1);
    expect(firstDone).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(3999); });
    expect(secondDone).not.toHaveBeenCalled();
    act(() => { vi.advanceTimersByTime(1); });
    expect(secondDone).toHaveBeenCalledTimes(1);
  });

  it("feedback_regions_per_root", () => {
    const read = (rel: string) => fs.readFileSync(path.resolve(process.cwd(), "src", rel), "utf8");
    const roots = [
      ["app/App.tsx", "app"],
      ["app/LoginApp.tsx", "login"],
      ["app/ClipPopupApp.tsx", "clip-popup"],
    ] as const;
    for (const [file, id] of roots) {
      const source = read(file);
      expect(source, file).toContain("<FeedbackProvider");
      expect(source, file).toContain(`<FeedbackRegion id="${id}"`);
    }
    expect(new Set(roots.map(([, id]) => id)).size).toBe(3);
  });

  it("feedback_state_renders_only_in_named_region", () => {
    render(
      <FeedbackProvider>
        <FeedbackHarness inputs={{
          pageA: {
            kind: "state",
            tone: "info",
            message: "页面 A 状态",
            region: "page-a",
            replaceKey: "load",
          },
          pageA2: {
            kind: "state",
            tone: "warning",
            message: "页面 A 新状态",
            region: "page-a",
            replaceKey: "load",
          },
          pageB: { kind: "partial", tone: "warning", message: "部分完成", region: "page-b", replaceKey: "batch" },
        }} />
      </FeedbackProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "pageA" }));
    const regionA = document.querySelector<HTMLElement>('[data-feedback-region="page-a"]');
    expect(regionA).not.toBeNull();
    expect(regionA).toHaveTextContent("页面 A 状态");
    expect(document.querySelector('[data-feedback-region="page-b"]')).toBeNull();
    expect(document.querySelector(".mp-toast")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "pageA2" }));
    expect(regionA).toHaveTextContent("页面 A 新状态");
    expect(regionA).not.toHaveTextContent("页面 A 状态");

    fireEvent.click(screen.getByRole("button", { name: "pageB" }));
    expect(document.querySelector('[data-feedback-region="page-b"]')).toHaveTextContent("部分完成");
  });
});

describe("useOptionalFeedback", () => {
  function Probe() {
    const feedback = useOptionalFeedback();
    return <span data-testid="probe">{feedback ? "provider" : "none"}</span>;
  }

  it("feedback_optional_returns_null_without_provider", () => {
    render(<Probe />);
    expect(screen.getByTestId("probe")).toHaveTextContent("none");
  });

  it("feedback_optional_returns_actions_inside_provider", () => {
    render(<FeedbackProvider><Probe /></FeedbackProvider>);
    expect(screen.getByTestId("probe")).toHaveTextContent("provider");
  });
});