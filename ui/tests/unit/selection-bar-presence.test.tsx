// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ActionTray, Icon, KeepAliveActiveContext, SelectionActionBar } from "../../src/components";
import { getSnapshot, subscribe } from "../../src/components/selectionBarPresence";
import { useAppFeedback } from "../../src/app/hooks/useAppFeedback";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function Bar({ open }: { open: boolean }) {
  return <SelectionActionBar menuLabel="所选项操作" open={open} groups={[]} />;
}

function TwoBars({ first, second }: { first: boolean; second: boolean }) {
  return <><Bar open={first} /><Bar open={second} /></>;
}

it("Q5 the menu of the bar does not come back with the bar after its page was left", () => {
  const bar = (active: boolean) => (
    <KeepAliveActiveContext.Provider value={active}>
      <SelectionActionBar menuLabel="所选项操作" open groups={[[{ id: "trash", icon: <Icon name="trash" />, label: "移到回收站", onSelect: vi.fn() }]]} />
    </KeepAliveActiveContext.Provider>
  );
  const { rerender } = render(bar(true));
  fireEvent.contextMenu(document.querySelector(".mp-selection-bar")!);
  expect(screen.getByRole("menu", { name: "所选项操作" })).toBeInTheDocument();
  rerender(bar(false));
  expect(screen.queryByRole("menu")).toBeNull();
  rerender(bar(true));
  expect(screen.queryByRole("menu")).toBeNull();
});

describe("selectionBarPresence store (FB-06)", () => {
  it("reflects open and close published by SelectionActionBar", () => {
    vi.useFakeTimers();
    vi.setSystemTime(1_000_000);
    const listener = vi.fn();
    const unsubscribe = subscribe(listener);
    const { rerender, unmount } = render(<Bar open />);
    expect(getSnapshot()).toEqual({ open: true, closedAt: 0 });
    expect(listener).toHaveBeenCalledTimes(1);

    vi.setSystemTime(1_000_120);
    rerender(<Bar open={false} />);
    expect(getSnapshot()).toEqual({ open: false, closedAt: 1_000_120 });
    expect(listener).toHaveBeenCalledTimes(2);

    unmount();
    expect(getSnapshot()).toEqual({ open: false, closedAt: 1_000_120 });
    unsubscribe();
  });

  it("counts multiple open bars and closes only when the last one closes", () => {
    vi.useFakeTimers();
    vi.setSystemTime(2_000_000);
    const { rerender, unmount } = render(<TwoBars first second />);
    expect(getSnapshot().open).toBe(true);

    vi.setSystemTime(2_000_040);
    rerender(<TwoBars first={false} second />);
    expect(getSnapshot().open).toBe(true);

    vi.setSystemTime(2_000_090);
    rerender(<TwoBars first={false} second={false} />);
    expect(getSnapshot()).toEqual({ open: false, closedAt: 2_000_090 });
    unmount();
  });

  it("ActionTray reuses the selection tray geometry class and publishes presence", () => {
    vi.useFakeTimers();
    vi.setSystemTime(3_000_000);
    const onSelect = vi.fn();
    const actions = [{ id: "trash", icon: <Icon name="trash" />, label: "移到回收站", tone: "danger" as const, onSelect }];
    const { rerender, unmount } = render(<ActionTray menuLabel="所选项操作" open summary="已标记 1 个" actions={actions} />);
    const tray = document.querySelector(".mp-selection-bar");
    expect(tray).toHaveClass("mp-action-tray", "mp-glass");
    expect(tray).toHaveAttribute("data-open", "true");
    expect(getSnapshot()).toEqual({ open: true, closedAt: 0 });
    fireEvent.click(screen.getByRole("button", { name: "移到回收站" }));
    expect(onSelect).toHaveBeenCalledTimes(1);

    vi.setSystemTime(3_000_050);
    rerender(<ActionTray menuLabel="所选项操作" open={false} summary="已标记 1 个" actions={actions} />);
    expect(getSnapshot()).toEqual({ open: false, closedAt: 3_000_050 });
    expect(tray).toHaveAttribute("data-open", "false");
    unmount();
  });

  it("useAppFeedback does not construct a MutationObserver or query the selection bar DOM", () => {
    const observerSpy = vi.fn();
    vi.stubGlobal("MutationObserver", observerSpy);
    const querySpy = vi.spyOn(document, "querySelector");
    function Harness() {
      useAppFeedback();
      return <Bar open={false} />;
    }
    const { unmount } = render(<Harness />);
    unmount();
    expect(observerSpy).not.toHaveBeenCalled();
    expect(querySpy.mock.calls.flat().map(String)).not.toContain('.mp-selection-bar[data-open="true"]');
  });
});
