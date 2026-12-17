import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { BatchResultNotice } from "../../src/components/BatchResultNotice";
import { DatePickerPopover } from "../../src/components/DatePickerPopover";
import { zhCN } from "../../src/locales/zh-CN";
import { FilterChips } from "../../src/components/FilterChips";
import { Select } from "../../src/components/Select";
import { closeNativeDialogAnimated, openNativeDialogAnimated } from "../../src/components/motion";

type FakeAnimation = Animation & { onfinish: (() => void) | null };
const originalAnimate = HTMLElement.prototype.animate;

function installAnimate(commitStyles = vi.fn()) {
  const calls: Array<{ keyframes: Keyframe[]; options: KeyframeAnimationOptions; animation: FakeAnimation }> = [];
  const animate = vi.fn((keyframes: Keyframe[] | PropertyIndexedKeyframes | null, options?: number | KeyframeAnimationOptions) => {
    const animation = {
      playState: "running", pending: false, commitStyles, cancel: vi.fn(),
      finished: new Promise<Animation>(() => undefined), onfinish: null,
    } as unknown as FakeAnimation;
    calls.push({ keyframes: keyframes as Keyframe[], options: options as KeyframeAnimationOptions, animation });
    return animation;
  });
  HTMLElement.prototype.animate = animate;
  return { animate, calls };
}

afterEach(() => {
  HTMLElement.prototype.animate = originalAnimate;
  cleanup();
});

it("UI-R55 native dialog close leaves the modal layer and restores focus before its exit finishes", async () => {
  let resolveExit!: (animation: Animation) => void;
  const exit = new Promise<Animation>((resolve) => { resolveExit = resolve; });
  const dialog = document.createElement("dialog");
  const trigger = document.createElement("button");
  document.body.append(trigger, dialog);
  const events: string[] = [];
  const close = vi.fn(() => { events.push("close"); dialog.removeAttribute("open"); });
  const show = vi.fn(() => { events.push("show"); dialog.setAttribute("open", ""); });
  const animate = vi.fn(() => {
    events.push("animate");
    return { finished: exit } as Animation;
  });
  Object.assign(dialog, { close, show, animate });
  const onFinish = vi.fn();

  closeNativeDialogAnimated(dialog, trigger, onFinish);

  expect(events).toEqual(["close", "show", "animate"]);
  expect(close).toHaveBeenCalledBefore(animate);
  expect(dialog.inert).toBe(true);
  expect(dialog.style.pointerEvents).toBe("none");
  expect(document.activeElement).toBe(trigger);
  expect(onFinish).not.toHaveBeenCalled();

  resolveExit({} as Animation);
  await Promise.resolve();
  expect(onFinish).toHaveBeenCalledOnce();
  expect(dialog).not.toHaveAttribute("open");
});

it("UI-R51 reopening a native dialog cancels its exit without allowing a late finish to close it", async () => {
  vi.useFakeTimers();
  let resolveExit!: (animation: Animation) => void;
  const exit = new Promise<Animation>((resolve) => { resolveExit = resolve; });
  const dialog = document.createElement("dialog");
  const trigger = document.createElement("button");
  const closeButton = document.createElement("button");
  dialog.append(closeButton);
  document.body.append(trigger, dialog);
  const close = vi.fn(() => { dialog.removeAttribute("open"); });
  const showModal = vi.fn(() => { dialog.setAttribute("open", ""); });
  const animate = vi.fn(() => ({ cancel: vi.fn(), commitStyles: vi.fn(), finished: exit } as unknown as Animation));
  Object.assign(dialog, { close, showModal, animate });
  const onFinish = vi.fn();

  closeNativeDialogAnimated(dialog, trigger, onFinish);
  expect(dialog.inert).toBe(true);

  expect(openNativeDialogAnimated(dialog, closeButton)).toBe(true);
  expect(dialog.inert).toBe(false);
  expect(dialog.style.pointerEvents).toBe("");
  expect(document.activeElement).toBe(closeButton);

  resolveExit({} as Animation);
  await vi.advanceTimersByTimeAsync(200);
  expect(onFinish).not.toHaveBeenCalled();
  expect(dialog).toHaveAttribute("open");
  vi.useRealTimers();
});

it("UI-R55 Select animates its first portal open after its rect is available", () => {
  const { calls } = installAnimate();
  render(<Select id="round7-select" value="one" onChange={vi.fn()}>
    <option value="one">一</option><option value="two">二</option>
  </Select>);
  fireEvent.click(screen.getByRole("combobox"));
  expect(screen.getByRole("listbox")).toBeVisible();
  expect(calls.some((call) => call.options.duration === 140)).toBe(true);
});

it("UI-R55 date picker uses M-07 enter and exit motion", () => {
  const { calls } = installAnimate();
  const onClose = vi.fn();
  render(<DatePickerPopover labels={zhCN.shell.components.datePicker} firstDay={20_000} lastDay={20_030} value={null} onPick={vi.fn()} onClose={onClose} presets={null} />);
  expect(calls[0]?.options.duration).toBe(140);
  fireEvent.keyDown(document.querySelector(".mp-share-calendar-shell")!, { key: "Escape" });
  expect(calls.at(-1)?.options.duration).toBe(100);
  expect(onClose).not.toHaveBeenCalled();
});

it("UI-R55 BatchResultNotice enters with the M-08 toast family", () => {
  const { calls } = installAnimate();
  render(<BatchResultNotice results={[{ entryId: "one", name: "one", outcome: "succeeded" }]}
    groupSucceededLabel={(count) => `${count} succeeded`} groupFailedLabel={() => "failed"}
    groupUnknownLabel={() => "unknown"} retryFailedLabel="retry" reconcileLabel="reconcile" closeLabel="close" onClose={vi.fn()} />);
  expect(calls[0]?.options.duration).toBe(220);
  expect(calls[0]?.keyframes).toEqual([
    { opacity: 0, transform: "translateY(8px)" }, { opacity: 1, transform: "translateY(0)" },
  ]);
});

it("UI-R55 FilterChips tolerates commitStyles failures and clears finished plate animations", () => {
  const commitStyles = vi.fn(() => { throw new Error("unsupported"); });
  const { calls } = installAnimate(commitStyles);
  const originalOffsetLeft = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetLeft");
  const originalOffsetWidth = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetWidth");
  Object.defineProperty(HTMLElement.prototype, "offsetLeft", {
    configurable: true,
    get() { return this.textContent === "二" ? 60 : 0; },
  });
  Object.defineProperty(HTMLElement.prototype, "offsetWidth", { configurable: true, get() { return 52; } });
  const { rerender } = render(<FilterChips ariaLabel="filters">
    <button className="mp-filter-chip" aria-pressed="true">一</button>
    <button className="mp-filter-chip" aria-pressed="false">二</button>
  </FilterChips>);
  expect(() => rerender(<FilterChips ariaLabel="filters">
    <button className="mp-filter-chip" aria-pressed="false">一</button>
    <button className="mp-filter-chip" aria-pressed="true">二</button>
  </FilterChips>)).not.toThrow();
  const animation = calls[0]?.animation;
  expect(animation).toBeDefined();
  animation?.onfinish?.();
  expect(commitStyles).toHaveBeenCalled();
  expect(animation?.cancel).toHaveBeenCalled();
  if (originalOffsetLeft) Object.defineProperty(HTMLElement.prototype, "offsetLeft", originalOffsetLeft);
  if (originalOffsetWidth) Object.defineProperty(HTMLElement.prototype, "offsetWidth", originalOffsetWidth);
});
