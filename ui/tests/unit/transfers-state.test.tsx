import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TransfersPage, type TransferEvent } from "../../src/features/transfers";
import { deferred, port, snapshot, task } from "./transfer-fixture";

afterEach(cleanup);

it("renders the two empty states and returns focus to the content heading on entry", () => {
  const back = vi.fn();
  render(<TransfersPage sessionId="session-1" transferPort={port()} onBackToFiles={back} onSessionChanged={vi.fn()} />);
  expect(screen.getByRole("heading", { name: "传输" })).toHaveFocus();
  expect(screen.getByText("暂无未完成下载")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "回到云盘" }));
  expect(back).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: /^已完成$/ }));
  expect(screen.getByText("暂无已完成的下载")).toBeVisible();
  expect(screen.queryByRole("button", { name: "回到云盘" })).toBeNull();
});

it("prevents repeated pause, updates the projection, and hides provider actions when gated", async () => {
  const transferPort = port();
  let receive!: (event: TransferEvent) => void;
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    receive = onEvent;
    receive({ kind: "snapshot", ...snapshot(0, task()) });
    return vi.fn();
  });
  const pending = deferred<Awaited<ReturnType<typeof transferPort.controlTask>>>();
  vi.mocked(transferPort.controlTask).mockReturnValueOnce(pending.promise);
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} canDownload={false}
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: /^全选$/ }));
  expect(screen.getByRole("option")).toHaveAttribute("aria-selected", "true");
  const pause = screen.getByRole("button", { name: "暂停 fixture.bin" });
  fireEvent.click(pause);
  // TOP-R2b: selecting never removes a page-level button; 全部暂停 stays visible.
  expect(screen.getByRole("button", { name: "全部暂停" })).toBeTruthy();
  fireEvent.click(pause);
  expect(transferPort.controlTask).toHaveBeenCalledTimes(1);
  await act(async () => pending.resolve({ snapshot: snapshot(1, task("pausing")), skippedCount: 1 }));
  expect(pause).toBeDisabled();
  expect(screen.getByText(/已跳过 1 项/)).toBeVisible();
  act(() => receive({ kind: "delta", sessionId: "session-1", revision: 2, update: { type: "task", task: task("paused") } }));
  expect(screen.getByText(/已暂停/)).toBeVisible();
  expect(screen.queryByRole("button", { name: /继续/ })).toBeNull();
});

it("ux_04_r2_transfers_selection_actions_are_in_the_single_and_multi_context_menu", async () => {
  const transferPort = port();
  const second = { ...task(), transferId: "task-2", name: "second.bin" };
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    onEvent({ kind: "snapshot", ...snapshot(0, task(), second) });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  const [firstRow, secondRow] = await screen.findAllByRole("option");
  fireEvent.click(firstRow!);
  const bar = document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!;
  fireEvent.contextMenu(firstRow!);
  const singleMenu = await screen.findByRole("menu", { name: "传输操作" });
  const singleActions = Array.from(bar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  expect(within(singleMenu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(expect.arrayContaining(singleActions));
  fireEvent.keyDown(singleMenu, { key: "Escape" });
  fireEvent.click(secondRow!, { ctrlKey: true });
  fireEvent.contextMenu(firstRow!);
  const multiMenu = await screen.findByRole("menu", { name: "传输操作" });
  const multiActions = Array.from(bar.querySelectorAll("button")).map((button) => button.getAttribute("aria-label") ?? button.title);
  expect(within(multiMenu).getAllByRole("menuitem").map((item) => item.textContent?.trim())).toEqual(expect.arrayContaining(multiActions));
});

it("LC-31(a) displays 正在校验 without speed while hashing and switches to 上传中 once hashing completes", () => {
  const transferPort = port();
  let receive!: (event: TransferEvent) => void;
  vi.mocked(transferPort.subscribe).mockImplementation(({ onEvent }) => {
    receive = onEvent;
    receive({
      kind: "snapshot",
      ...snapshot(0, {
        ...task("running"),
        queueKind: "upload",
        hashing: true,
        transferredBytes: 43,
        totalBytes: 100,
        speedBytesPerSec: 2048,
      }),
    });
    return vi.fn();
  });
  render(<TransfersPage sessionId="session-1" transferPort={transferPort} queueKind="upload" initialFilter="active"
    onBackToFiles={vi.fn()} onSessionChanged={vi.fn()} />);
  expect(screen.getByText("正在校验 43%")).toBeVisible();
  expect(screen.queryByText(/\/s/)).toBeNull();

  act(() => {
    receive({
      kind: "delta",
      sessionId: "session-1",
      revision: 1,
      update: {
        type: "task",
        task: {
          ...task("running"),
          queueKind: "upload",
          hashing: false,
          transferredBytes: 10,
          totalBytes: 100,
          speedBytesPerSec: 1024,
        },
      },
    });
  });
  expect(screen.getByText(/^上传中 10%/)).toBeVisible();
  expect(screen.getAllByText("1.0 KB/s")).toHaveLength(2);
});
