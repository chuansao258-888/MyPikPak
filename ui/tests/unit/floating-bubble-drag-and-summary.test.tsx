import { act, fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import { FloatingBubble } from "../../src/features/floating-bubble";
import type { QueueSectionSummary, QueueSummary } from "../../src/domain/queues";

const sessionId = "session-1";

const section = (overrides: Partial<QueueSectionSummary> = {}): QueueSectionSummary => ({
  activeCount: 0, completedCount: 0, failedCount: 0, recent: [], ...overrides,
});

function summary(overrides: Partial<QueueSummary> = {}): QueueSummary {
  return {
    sessionId,
    cloud: section({
      activeCount: 2, completedCount: 4, failedCount: 1, unresolvedCount: 1,
      transferredBytes: 512, totalBytes: 2048,
      recent: [{ taskId: "c1", name: "纪录片.mkv", state: "running", source: "cloud" }],
    }),
    upload: section({
      activeCount: 1, completedCount: 2, failedCount: 1,
      recent: [{ taskId: "u1", name: "会议记录.pdf", state: "queued", source: "upload" }],
    }),
    download: section({ activeCount: 0, completedCount: 5, failedCount: 2 }),
    ...overrides,
  };
}

function renderBubble(value: QueueSummary | null = summary()) {
  const onOpenCreate = vi.fn();
  const onOpenFull = vi.fn();
  const onOpenFailed = vi.fn();
  const view = render(
    <FloatingBubble sessionId={sessionId} summary={value}
      onOpenCreate={onOpenCreate} onOpenFull={onOpenFull} onOpenFailed={onOpenFailed} />,
  );
  return { view, onOpenCreate, onOpenFull, onOpenFailed };
}

const ball = () => screen.getByRole("button", { name: /云下载，\d+ 个活动任务/ });
const anchor = () => ball().closest(".mp-bubble-anchor") as HTMLElement;

function drag(pointerId: number, from: [number, number], to: [number, number]) {
  fireEvent.pointerDown(ball(), { button: 0, pointerId, clientX: from[0], clientY: from[1] });
  fireEvent.pointerMove(ball(), { pointerId, clientX: to[0], clientY: to[1] });
  fireEvent.pointerUp(ball(), { pointerId, clientX: to[0], clientY: to[1] });
}

it("summarizes the three queues, opens full pages and the aggregated failure jump from the panel", async () => {
  const { onOpenFull, onOpenFailed } = renderBubble();
  const user = userEvent.setup();
  expect(ball()).toHaveAccessibleName("云下载，3 个活动任务");
  expect(ball()).toHaveAttribute("data-badge", "true");
  act(() => { ball().focus(); });
  let panel = await screen.findByRole("region", { name: "传输摘要" });
  // UI-65: an action that opens a page closes the panel; the next hover opens it again.
  const hoverAgain = () => {
    expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
    fireEvent.pointerEnter(anchor());
    panel = screen.getByRole("region", { name: "传输摘要" });
  };
  // BUB-3-01: download has no active work, upload has one, so opening selects 上传.
  expect(within(panel).getByRole("tab", { name: "上传" })).toHaveAttribute("aria-selected", "true");
  expect(within(panel).getByText("1 个进行中")).toBeVisible();
  expect(within(panel).getByText("会议记录.pdf")).toBeVisible();
  const uploadTab = within(panel).getByRole("tab", { name: "上传" });
  uploadTab.focus();
  fireEvent.keyDown(uploadTab, { key: "ArrowRight" });
  expect(within(panel).getByRole("tab", { name: "云端" })).toHaveAttribute("aria-selected", "true");
  expect(within(panel).getByText("2 个进行中")).toBeVisible();
  expect(within(panel).getByText("512 B / 2.0 KB")).toBeVisible();
  expect(within(panel).getByText("1 项待确认")).toBeVisible();
  expect(within(panel).getByText("纪录片.mkv")).toBeVisible();
  await user.click(within(panel).getByRole("tab", { name: "完成" }));
  // BUB-3-02: no static 已完成 rows; one aggregated alert covers all queues.
  expect(panel.querySelectorAll(".mp-bubble-completed-row")).toHaveLength(0);
  const alert = within(panel).getByRole("button", { name: /4 项任务失败/ });
  fireEvent.click(alert);
  expect(onOpenFailed).toHaveBeenCalledWith("download");
  hoverAgain();
  await user.click(within(panel).getByRole("tab", { name: "云端" }));
  await user.click(within(panel).getByRole("button", { name: "完整传输" }));
  expect(onOpenFull).toHaveBeenCalledWith("cloud");
  hoverAgain();
  await user.click(within(panel).getByRole("button", { name: "收起" }));
  expect(screen.queryByRole("region", { name: "传输摘要" })).toBeNull();
  expect(ball()).toHaveFocus();
});

it("click under 5px opens the create dialog while deeper moves drag and clamp per axis", async () => {
  const { onOpenCreate } = renderBubble(summary({
    cloud: section(), upload: section({ activeCount: 0 }), download: section(),
  }));
  const user = userEvent.setup();
  expect(ball()).toHaveAccessibleName("云下载，0 个活动任务");
  expect(ball()).toHaveAttribute("data-ball-x", "932");
  expect(anchor().style.right).toBe("28px");
  expect(anchor().style.bottom).toBe("12px");
  // FB-06 user 2026-12-19 (PR-18): settled data-dragged drives the 104 px toast lift.
  expect(anchor()).toHaveAttribute("data-dragged", "false");
  fireEvent.pointerDown(ball(), { button: 0, pointerId: 1, clientX: 500, clientY: 500 });
  fireEvent.pointerUp(ball(), { pointerId: 1, clientX: 503, clientY: 502 });
  expect(onOpenCreate).toHaveBeenCalledTimes(1);
  drag(2, [500, 500], [560, 500]);
  expect(onOpenCreate).toHaveBeenCalledTimes(1);
  expect(ball()).toHaveAttribute("data-ball-x", "960");
  expect(anchor().style.right).toBe("0px");
  expect(anchor()).toHaveAttribute("data-dragged", "true");
  drag(3, [500, 500], [500, 300]);
  expect(anchor().style.bottom).toBe("212px");
  expect(anchor()).toHaveAttribute("data-dragged", "true");
  fireEvent.pointerDown(ball(), { button: 0, pointerId: 4, clientX: 300, clientY: 300 });
  fireEvent.pointerMove(ball(), { pointerId: 4, clientX: 400, clientY: 300 });
  fireEvent.pointerCancel(ball(), { pointerId: 4, clientX: 400, clientY: 300 });
  expect(onOpenCreate).toHaveBeenCalledTimes(1);
  expect(anchor().style.right).toBe("0px");
  expect(anchor().style.bottom).toBe("212px");
  drag(5, [500, 500], [-2000, 2500]);
  expect(anchor().style.right).toBe("952px");
  expect(ball()).toHaveAttribute("data-ball-x", "8");
  expect(anchor().style.bottom).toBe("0px");
  act(() => { ball().focus(); });
  fireEvent.keyDown(ball(), { key: "ArrowRight" });
  expect(anchor().style.right).toBe("936px");
  fireEvent.keyDown(ball(), { key: "ArrowUp", shiftKey: true });
  expect(anchor().style.bottom).toBe("48px");
  await user.keyboard("{Enter}");
  expect(onOpenCreate).toHaveBeenCalledTimes(2);
  await user.keyboard(" ");
  expect(onOpenCreate).toHaveBeenCalledTimes(3);
});

it("reclamps on resize, drops stale session summaries and restores on pointercancel", async () => {
  const { view } = renderBubble(summary({
    cloud: section(), upload: section({ activeCount: 0 }), download: section(),
  }));
  drag(9, [500, 500], [2000, 3000]);
  expect(ball()).toHaveAttribute("data-ball-x", "960");
  act(() => {
    window.innerWidth = 980;
    window.innerHeight = 700;
    window.dispatchEvent(new Event("resize"));
  });
  expect(ball()).toHaveAttribute("data-ball-x", "916");
  expect(anchor().style.right).toBe("0px");
  fireEvent.pointerDown(ball(), { button: 0, pointerId: 10, clientX: 400, clientY: 400 });
  fireEvent.pointerMove(ball(), { pointerId: 10, clientX: 500, clientY: 400 });
  fireEvent.pointerCancel(ball(), { pointerId: 10, clientX: 500, clientY: 400 });
  expect(ball()).toHaveAttribute("data-ball-x", "916");
  view.rerender(
    <FloatingBubble sessionId={sessionId} summary={{ ...summary(), sessionId: "session-2" }}
      onOpenCreate={vi.fn()} onOpenFull={vi.fn()} onOpenFailed={vi.fn()} />,
  );
  expect(ball()).toHaveAccessibleName("云下载，0 个活动任务");
  expect(ball()).toHaveAttribute("data-badge", "false");
  act(() => {
    window.innerWidth = 1024;
    window.innerHeight = 768;
    window.dispatchEvent(new Event("resize"));
  });
});

it("clears data-dragged when the ball is moved back to the default corner", () => {
  renderBubble(summary({ cloud: section(), upload: section({ activeCount: 0 }), download: section() }));
  expect(anchor()).toHaveAttribute("data-dragged", "false");
  drag(1, [500, 500], [560, 500]);
  expect(anchor().style.right).toBe("0px");
  expect(anchor()).toHaveAttribute("data-dragged", "true");
  // current insets right 8, bottom 20; moving dx -28 returns right 36 and bottom 20.
  drag(2, [560, 500], [532, 500]);
  expect(anchor().style.right).toBe("28px");
  expect(anchor().style.bottom).toBe("12px");
  expect(anchor()).toHaveAttribute("data-dragged", "false");
});
