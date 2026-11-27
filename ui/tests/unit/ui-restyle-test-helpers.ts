import { vi } from "vitest";

export function rect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    x: left, y: top, left, top, width, height, right: left + width, bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

export function mockPanelAndElements(boxes: () => Record<string, DOMRect>) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const map = boxes();
    if (this.classList.contains("mp-dialog-panel")) return map.panel ?? rect(200, 100, 400, 300);
    if (this.id && map[this.id]) return map[this.id]!;
    return rect(0, 0, 0, 0);
  });
}

export function originTrigger(id: string, box: DOMRect): HTMLButtonElement {
  const element = document.createElement("button");
  element.id = id;
  element.getBoundingClientRect = () => box;
  document.body.append(element);
  return element;
}

