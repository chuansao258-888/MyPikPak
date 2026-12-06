import { cleanup, fireEvent, render } from "@testing-library/react";
import { createElement, useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { NavIndicator, useNavIndicator } from "../../src/components/NavIndicator";
import { INDICATOR_DURATION_MS, SPRING_INDICATOR_EASING } from "../../src/components/motion";

const offsetTopDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetTop");
const offsetHeightDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
const animateDescriptor = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "animate");

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  delete document.documentElement.dataset.reducedMotion;
  if (offsetTopDescriptor) Object.defineProperty(HTMLElement.prototype, "offsetTop", offsetTopDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "offsetTop");
  if (offsetHeightDescriptor) Object.defineProperty(HTMLElement.prototype, "offsetHeight", offsetHeightDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "offsetHeight");
  if (animateDescriptor) Object.defineProperty(HTMLElement.prototype, "animate", animateDescriptor);
  else Reflect.deleteProperty(HTMLElement.prototype, "animate");
});

function installNavMocks() {
  const observers: TestResizeObserver[] = [];
  class TestResizeObserver {
    constructor(private readonly callback: ResizeObserverCallback) { observers.push(this); }
    observe = vi.fn();
    unobserve = vi.fn();
    disconnect = vi.fn();
    trigger() { this.callback([], this as unknown as ResizeObserver); }
  }
  vi.stubGlobal("ResizeObserver", TestResizeObserver);

  const animations: Animation[] = [];
  const animate = vi.fn<HTMLElement["animate"]>().mockImplementation(() => {
    const animation = {
      playState: "running",
      pending: false,
      cancel: vi.fn(),
      commitStyles: vi.fn(),
      onfinish: null as (() => void) | null,
      oncancel: null as (() => void) | null,
    } as unknown as Animation;
    animations.push(animation);
    return animation;
  });
  Object.defineProperty(HTMLElement.prototype, "animate", { configurable: true, value: animate });

  Object.defineProperty(HTMLElement.prototype, "offsetTop", {
    configurable: true,
    get() { return Number(this.getAttribute("data-top") ?? 0); },
  });
  Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
    configurable: true,
    get() { return Number(this.getAttribute("data-height") ?? 0); },
  });
  return { observers, animations, animate };
}

function Harness({ tops = [10, 50] }: { tops?: number[] }) {
  const [active, setActive] = useState("first");
  const { listRef, indicatorRef } = useNavIndicator({ activeKey: active, itemCount: 2 });
  return createElement("nav", { ref: listRef },
    createElement("button", {
      "aria-current": active === "first" ? "page" : undefined,
      "data-top": tops[0],
      "data-height": 24,
      onClick: () => setActive("first"),
    }, "第一项"),
    createElement("button", {
      "aria-current": active === "second" ? "page" : undefined,
      "data-top": tops[1],
      "data-height": 28,
      onClick: () => setActive("second"),
    }, "第二项"),
    createElement(NavIndicator, { indicatorRef }),
  );
}

it("MO-FIX-1 keeps the 300 ms switch animation through the observer's initial callback", () => {
  const { observers, animations, animate } = installNavMocks();
  const view = render(createElement(Harness));
  const plate = view.container.querySelector<HTMLElement>(".mp-nav-indicator")!;

  fireEvent.click(view.getByRole("button", { name: "第二项" }));
  expect(animate).toHaveBeenCalledWith(
    [{ transform: "translateY(10px)" }, { transform: "translateY(50px)" }],
    { duration: INDICATOR_DURATION_MS, easing: SPRING_INDICATOR_EASING, fill: "both" },
  );
  expect(observers).toHaveLength(1);
  observers.at(-1)!.trigger();
  expect(animations[0]!.cancel).not.toHaveBeenCalled();
  expect(animations[0]!.playState).toBe("running");
  expect(plate.style.transform).toBe("translateY(50px)");
});

it("MO-FIX-1 follows a resize and aligns to the new position after a running animation", () => {
  const { observers, animations } = installNavMocks();
  const view = render(createElement(Harness));
  const plate = view.container.querySelector<HTMLElement>(".mp-nav-indicator")!;
  observers.at(-1)!.trigger(); // Initial observation is ignored.

  fireEvent.click(view.getByRole("button", { name: "第二项" }));
  view.rerender(createElement(Harness, { tops: [10, 72] }));
  observers.at(-1)!.trigger();
  expect(animations[0]!.cancel).not.toHaveBeenCalled();
  expect(plate.style.height).toBe("28px");

  (animations[0] as unknown as { onfinish: (() => void) | null }).onfinish?.();
  expect(plate.style.transform).toBe("translateY(72px)");
});

it("MO-FIX-1 skips indicator animation with reduced motion", () => {
  const { animate } = installNavMocks();
  document.documentElement.dataset.reducedMotion = "true";
  const view = render(createElement(Harness));
  const plate = view.container.querySelector<HTMLElement>(".mp-nav-indicator")!;

  fireEvent.click(view.getByRole("button", { name: "第二项" }));

  expect(animate).not.toHaveBeenCalled();
  expect(plate.style.transform).toBe("translateY(50px)");
});
