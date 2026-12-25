import { render } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useRef } from "react";
import {
  useFloatingPlacement,
  type FloatingPlacementResult,
  type UseFloatingPlacementOptions,
} from "../../src/components/floating";

function rect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    left,
    top,
    width,
    height,
    right: left + width,
    bottom: top + height,
    x: left,
    y: top,
    toJSON: () => ({}),
  } as DOMRect;
}

function setViewport(width: number, height: number) {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: width });
  Object.defineProperty(window, "innerHeight", { configurable: true, value: height });
}

function PlacementHarness({
  options,
  onResult,
}: {
  options: Omit<UseFloatingPlacementOptions, "floatingRef">;
  onResult: (result: FloatingPlacementResult) => void;
}) {
  const floatingRef = useRef<HTMLDivElement>(null);
  const result = useFloatingPlacement({ ...options, floatingRef });
  onResult(result);
  return <div ref={floatingRef} data-rect="floating" data-testid="floating" style={result.style} />;
}

function mockRects(rects: { anchor?: DOMRect; floating: DOMRect; container?: DOMRect }) {
  return vi.spyOn(HTMLDivElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLDivElement) {
    const role = this.dataset.rect;
    if (role === "anchor" && rects.anchor) return rects.anchor;
    if (role === "container" && rects.container) return rects.container;
    return rects.floating;
  });
}

function renderPlacement(options: Omit<UseFloatingPlacementOptions, "floatingRef">) {
  let latest: FloatingPlacementResult | null = null;
  render(<PlacementHarness options={options} onResult={(result) => { latest = result; }} />);
  if (!latest) throw new Error("placement did not render");
  return latest as FloatingPlacementResult;
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("useFloatingPlacement (R18 / UIF-05)", () => {
  it("floating_point_anchor_clamps_to_viewport", () => {
    setViewport(1024, 768);
    mockRects({ floating: rect(0, 0, 220, 180) });
    const result = renderPlacement({
      point: { x: 950, y: 500 },
      placement: "bottom-start",
      margin: 8,
    });
    expect(result.side).toBe("bottom");
    expect(result.style.left).toBe(1024 - 8 - 220);
    expect(result.style.top).toBe(500);
    expect(result.measured).toBe(true);
  });

  it("floating_side_flip_for_submenu", () => {
    setViewport(1440, 700);
    const anchor = document.createElement("div");
    anchor.dataset.rect = "anchor";
    const spy = mockRects({ floating: rect(0, 0, 220, 120) });
    spy.mockImplementation(function (this: HTMLDivElement) {
      if (this.dataset.rect === "anchor") return rect(1100, 140, 200, 32);
      return rect(0, 0, 220, 120);
    });
    const flipped = renderPlacement({
      anchor,
      placement: "right-start",
      offset: 4,
      margin: 8,
    });
    expect(flipped.side).toBe("left");
    expect(flipped.style.left).toBe(1100 - 4 - 220);
    expect(flipped.style.top).toBe(140);
    expect(flipped.style.transformOrigin).toBe("top right");

    spy.mockImplementation(function (this: HTMLDivElement) {
      if (this.dataset.rect === "anchor") return rect(100, 140, 200, 32);
      return rect(0, 0, 220, 120);
    });
    const unflipped = renderPlacement({
      anchor,
      placement: "right-start",
      offset: 4,
      margin: 8,
    });
    expect(unflipped.side).toBe("right");
    expect(unflipped.style.left).toBe(100 + 200 + 4);
  });

  it("floating_container_relative_strategy", () => {
    setViewport(1440, 900);
    const anchor = document.createElement("div");
    anchor.dataset.rect = "anchor";
    const container = document.createElement("div");
    container.dataset.rect = "container";
    vi.spyOn(HTMLDivElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLDivElement) {
      if (this.dataset.rect === "anchor") return rect(200, 150, 80, 30);
      if (this.dataset.rect === "container") return rect(120, 80, 600, 400);
      return rect(0, 0, 100, 60);
    });
    const result = renderPlacement({
      anchor,
      container,
      strategy: "absolute",
      placement: "bottom-start",
      offset: 6,
      margin: 8,
    });
    expect(result.style.position).toBe("absolute");
    expect(result.style.left).toBe(200 - 120);
    expect(result.style.top).toBe(150 + 30 + 6 - 80);
  });

  it("LC-43 a point-anchored menu stays inside the window above, below or shifted along the edge", () => {
    const viewports: Array<[number, number]> = [[1440, 900], [980, 720], [800, 700]];
    const heights = [220, 420, 600];
    for (const [width, height] of viewports) {
      setViewport(width, height);
      for (const menuHeight of heights) {
        for (let x = 0; x <= width; x += 80) {
          for (let y = 0; y <= height; y += 60) {
            mockRects({ floating: rect(0, 0, 220, menuHeight) });
            const result = renderPlacement({ point: { x, y }, placement: "bottom-start", margin: 8 });
            const left = Number(result.style.left ?? 0);
            const top = result.style.top !== undefined
              ? Number(result.style.top)
              : height - Number(result.style.bottom ?? 0) - menuHeight;
            expect(left, `left at ${x},${y} (${width}x${height}, h=${menuHeight})`).toBeGreaterThanOrEqual(8);
            expect(left + 220, `right at ${x},${y} (${width}x${height}, h=${menuHeight})`).toBeLessThanOrEqual(width - 8);
            expect(top, `top at ${x},${y} (${width}x${height}, h=${menuHeight})`).toBeGreaterThanOrEqual(8);
            expect(top + menuHeight, `bottom at ${x},${y} (${width}x${height}, h=${menuHeight})`).toBeLessThanOrEqual(height - 8);
          }
        }
      }
    }
  });

  it("floating_measures_at_most_twice_per_open", () => {
    setViewport(1024, 768);
    const anchor = document.createElement("div");
    anchor.dataset.rect = "anchor";
    const spy = mockRects({ anchor: rect(100, 120, 80, 32), floating: rect(0, 0, 220, 120) });
    const options = { anchor, placement: "bottom-start" as const, offset: 6, margin: 8 };
    const first = render(<PlacementHarness options={options} onResult={() => undefined} />);
    expect(spy).toHaveBeenCalledTimes(2);
    first.unmount();
    spy.mockClear();
    render(<PlacementHarness options={options} onResult={() => undefined} />);
    expect(spy).toHaveBeenCalledTimes(2);
  });
});
