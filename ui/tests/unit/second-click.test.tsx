import { act, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useSelectionBarPresence } from "../../src/components/selectionBarPresence";

function Bar({ open }: { open: boolean }) {
  useSelectionBarPresence(open);
  return null;
}
const awaited = () => document.documentElement.dataset.secondClick;
const move = (movementX: number, movementY = 0) =>
  window.dispatchEvent(Object.assign(new Event("pointermove"), { movementX, movementY }));

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it("UI-54 an opening bar waits for a second click until its time is over", () => {
  const { rerender } = render(<Bar open={false} />);
  expect(awaited()).toBeUndefined();
  rerender(<Bar open />);
  expect(awaited()).toBe("awaited");
  act(() => { vi.advanceTimersByTime(499); });
  expect(awaited()).toBe("awaited");
  act(() => { vi.advanceTimersByTime(1); });
  expect(awaited()).toBeUndefined();
});

it("UI-54 a hand that shakes keeps the wait, a pointer on its way to a button ends it", () => {
  render(<Bar open />);
  move(3); move(-3); move(2, 2);
  expect(awaited()).toBe("awaited");
  move(6);
  expect(awaited()).toBeUndefined();
});

it("UI-54 the wait ends with the bar", () => {
  const { rerender, unmount } = render(<Bar open />);
  rerender(<Bar open={false} />);
  expect(awaited()).toBeUndefined();
  rerender(<Bar open />);
  unmount();
  expect(awaited()).toBeUndefined();
});
