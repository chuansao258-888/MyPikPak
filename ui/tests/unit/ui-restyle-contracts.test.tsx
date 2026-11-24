import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import userEvent from "@testing-library/user-event";
import { useState, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { AppShell, Dialog, Select, Sidebar, Toast } from "../../src/components";
import { FilterChips } from "../../src/components/FilterChips";
import { INDICATOR_DURATION_MS, SPRING_INDICATOR_EASING, createSpringEasing } from "../../src/components/motion";
import { DriveMenu } from "../../src/features/files/DriveMenu";
import { NameDialog } from "../../src/features/files/NameDialog";
import { selectionBarTop } from "../../src/features/floating-bubble/FloatingBubble";
import { UploadConfirmDialog } from "../../src/features/uploads/dialogs/UploadConfirmDialog";

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  // jsdom starts without Web Animations; remove the per-test stub so later tests keep that invariant.
  delete (HTMLElement.prototype as unknown as Record<string, unknown>).animate;
});

it("UI-R50 chip plate snaps on first render, slides with width on changes, and skips reduced motion", () => {
  const animate = vi.fn(() => ({ cancel: vi.fn() } as unknown as Animation));
  (HTMLElement.prototype as unknown as { animate: typeof animate }).animate = animate;
  const ChipFixture = () => {
    const [selected, setSelected] = useState("all");
    return <FilterChips ariaLabel="筛选类别">
      {(["all", "folder"] as const).map((value, index) => <button key={value} type="button" className="mp-filter-chip"
        aria-pressed={selected === value} ref={(node) => {
          if (!node) return;
          Object.defineProperties(node, { offsetLeft: { value: index * 60 }, offsetWidth: { value: 52 + index * 13 } });
        }} onClick={() => setSelected(value)}>{value}</button>)}
    </FilterChips>;
  };
  render(<ChipFixture />);
  expect(animate).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "folder" }));
  expect(animate).toHaveBeenCalledWith(
    [{ transform: "translateX(0px)", width: "52px" }, { transform: "translateX(60px)", width: "65px" }],
    expect.objectContaining({ duration: INDICATOR_DURATION_MS, easing: SPRING_INDICATOR_EASING }),
  );
  document.documentElement.dataset.reducedMotion = "true";
  fireEvent.click(screen.getByRole("button", { name: "all" }));
  expect(animate).toHaveBeenCalledTimes(1);
  delete document.documentElement.dataset.reducedMotion;
});

it("UI-R51 DriveMenu exits before unmounting and Select exposes expanded chevron state", async () => {
  let finishExit!: () => void;
  const entry = { playState: "finished", pending: false, cancel: vi.fn(), finished: Promise.resolve() } as unknown as Animation;
  let exit!: Animation;
  exit = { playState: "running", cancel: vi.fn(), finished: new Promise<Animation>((resolve) => { finishExit = () => resolve(exit); }) } as unknown as Animation;
  const animate = vi.fn<HTMLElement["animate"]>().mockReturnValueOnce(entry).mockReturnValueOnce(exit);
  (HTMLElement.prototype as unknown as { animate: typeof animate }).animate = animate;
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const closed = vi.fn();
  const MenuFixture = () => {
    const [shown, setShown] = useState(true);
    return shown ? <DriveMenu className="mp-sort-popover" label="排序方式" anchor={anchor} position={{ left: 1, top: 1 }} onClose={(restore) => { closed(restore); setShown(false); }}>
      <button type="button">排序</button>
    </DriveMenu> : null;
  };
  render(<MenuFixture />);
  const menu = screen.getByRole("menu");
  fireEvent.keyDown(menu, { key: "Escape" });
  expect(screen.getByRole("menu")).toBeInTheDocument();
  expect(animate).toHaveBeenLastCalledWith([{ opacity: "1" }, { opacity: 0 }], expect.objectContaining({ duration: 100 }));
  finishExit();
  await waitFor(() => expect(closed).toHaveBeenCalledWith(true));
  expect(screen.queryByRole("menu")).toBeNull();
  anchor.remove();

  delete (HTMLElement.prototype as unknown as Record<string, unknown>).animate;
  render(<Select id="motion-select" value="a" onChange={() => undefined}><option value="a">A</option></Select>);
  const trigger = screen.getByRole("combobox");
  expect(trigger).toHaveAttribute("aria-expanded", "false");
  fireEvent.click(trigger);
  expect(trigger).toHaveAttribute("aria-expanded", "true");
});

it("STI-05 keeps restyle rules with their CSS owners", () => {
  const source = (path: string) => readFileSync(resolve(process.cwd(), path), "utf8");
  const stylesDir = "src/components/styles";
  const surfaces = source(`${stylesDir}/index.css`)
    .split(/\r?\n/)
    .flatMap((line) => line.trim().match(/^@import "\.\/(.+)";$/)?.slice(1) ?? [])
    .map((file) => source(`${stylesDir}/${file}`))
    .join("\n");
  const tokens = source(`${stylesDir}/tokens.css`);

  expect(surfaces).not.toContain("Liquid-glass visual overrides");
  expect(surfaces).not.toContain("Stage D · demo v2 design pass");
  expect(tokens).not.toContain("--surface-menu-bg: rgba(246, 248, 251, 0.88)");
  expect(surfaces.match(/--surface-menu-bg:/g)).toHaveLength(1);
  expect(source("src/features/floating-bubble/floating-bubble.css")).toContain(".mp-bubble-anchor .mp-bubble-ball");
  expect(source("src/features/shares/shares.css")).toContain(".mp-shares-page .mp-share-destructive");
  expect(source("src/features/login/LoginPage.css")).toContain("animation-duration: 4000ms");
});

it("B-1 ignores hidden open selection bars even when they precede the visible bar", () => {
  const hidden = document.createElement("div");
  hidden.className = "mp-selection-bar";
  hidden.dataset.open = "true";
  hidden.getBoundingClientRect = () => new DOMRect(0, 0, 0, 0);
  document.body.append(hidden);
  expect(selectionBarTop()).toBeNull();

  const hiddenFirst = document.createElement("div");
  hiddenFirst.className = "mp-selection-bar";
  hiddenFirst.dataset.open = "true";
  hiddenFirst.getBoundingClientRect = () => new DOMRect(0, 0, 0, 0);
  hidden.after(hiddenFirst);
  expect(selectionBarTop()).toBeNull();

  hiddenFirst.getBoundingClientRect = () => new DOMRect(20, 640, 200, 56);
  expect(selectionBarTop()).toBe(640);

  hidden.remove();
  hiddenFirst.remove();
  expect(selectionBarTop()).toBeNull();
});

it("Toast exposes one action and pauses its four-second lifetime on hover", () => {
  vi.useFakeTimers();
  const done = vi.fn();
  const action = vi.fn();
  render(<Toast message="已移动" action={{ label: "撤销", onClick: action }} onDone={done} />);
  const toast = screen.getByRole("status");
  const actions = within(toast).getAllByRole("button");
  expect(actions).toHaveLength(1);
  expect(actions[0]).toHaveTextContent("撤销");

  fireEvent.mouseEnter(toast);
  vi.advanceTimersByTime(5000);
  expect(done).not.toHaveBeenCalled();
  fireEvent.mouseLeave(toast);
  vi.advanceTimersByTime(3999);
  expect(done).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(done).toHaveBeenCalledTimes(1);

  fireEvent.click(actions[0]!);
  expect(action).toHaveBeenCalledTimes(1);
  expect(done).toHaveBeenCalledTimes(2);
});

it("Toast pauses its four-second lifetime while an action holds focus", () => {
  vi.useFakeTimers();
  const done = vi.fn();
  render(<Toast message="已移动" action={{ label: "撤销", onClick: vi.fn() }} onDone={done} />);
  const toast = screen.getByRole("status");
  const action = within(toast).getByRole("button", { name: "撤销" });
  fireEvent.focusIn(action);
  vi.advanceTimersByTime(4600);
  expect(done).not.toHaveBeenCalled();
  fireEvent.focusOut(action);
  vi.advanceTimersByTime(3999);
  expect(done).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(done).toHaveBeenCalledTimes(1);
});

it("Select is a portal listbox with skip-disabled keyboard travel and a local Escape", () => {
  const changed = vi.fn();
  const close = vi.fn();
  render(
    <Dialog open labelledBy="d" onClose={close}>
      <h2 id="d">D</h2>
      <label htmlFor="s">有效期</label>
      <Select id="s" value="a" onChange={changed}>
        <option value="a">永久有效</option>
        <option value="b" disabled>7天</option>
        <option value="c">14天</option>
        <option value="d">30天</option>
      </Select>
    </Dialog>,
  );
  const trigger = screen.getByRole("combobox", { name: "有效期" });
  fireEvent.click(trigger);
  const list = screen.getByRole("listbox");
  expect(list.parentElement).toBe(document.body);
  expect(screen.getByRole("dialog")).not.toContainElement(list);
  expect(list).toHaveFocus();

  const activeLabel = () => list.querySelector('[data-active="true"]')?.textContent;
  fireEvent.keyDown(list, { key: "ArrowDown" });
  expect(activeLabel()).toBe("14天");
  fireEvent.keyDown(list, { key: "Enter" });
  expect(changed).toHaveBeenCalledExactlyOnceWith("c");
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();

  fireEvent.click(trigger);
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Escape" });
  expect(close).not.toHaveBeenCalled();
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();

  fireEvent.click(trigger);
  const reopened = screen.getByRole("listbox");
  fireEvent.keyDown(reopened, { key: "End" });
  expect(reopened.querySelector('[data-active="true"]')?.textContent).toBe("30天");
  fireEvent.keyDown(reopened, { key: "Home" });
  expect(reopened.querySelector('[data-active="true"]')?.textContent).toBe("永久有效");
  fireEvent.keyDown(reopened, { key: "ArrowUp" });
  expect(reopened.querySelector('[data-active="true"]')?.textContent).toBe("30天");
  fireEvent.click(screen.getByRole("option", { name: "7天" }));
  expect(changed).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();

  fireEvent.click(trigger);
  fireEvent.keyDown(screen.getByRole("listbox"), { key: "Tab" });
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();
  expect(close).not.toHaveBeenCalled();
});

it("Select resets its typeahead buffer after the timeout", () => {
  vi.useFakeTimers();
  render(<Select id="t" value="7" onChange={() => undefined}>
    <option value="7">7天</option>
    <option value="14">14天</option>
    <option value="30">30天</option>
  </Select>);
  fireEvent.click(screen.getByRole("combobox"));
  const list = screen.getByRole("listbox");
  fireEvent.keyDown(list, { key: "1" });
  expect(list.querySelector('[data-active="true"]')?.textContent).toBe("14天");
  vi.advanceTimersByTime(700);
  fireEvent.keyDown(list, { key: "3" });
  expect(list.querySelector('[data-active="true"]')?.textContent).toBe("30天");
});

it("M-04 keeps aria-current on the item while the shared plate stays decorative", () => {
  vi.spyOn(HTMLElement.prototype, "offsetTop", "get").mockImplementation(function (this: HTMLElement) {
    return this.getAttribute("aria-label") === "传输" ? 44 : 0;
  });
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockImplementation(() => 44);
  const entries = (active: "files" | "transfers") => [
    { id: "files", label: "全部文件", icon: "grid" as const, active: active === "files", onSelect: vi.fn() },
    { id: "transfers", label: "传输", icon: "download" as const, active: active === "transfers", badge: 3, onSelect: vi.fn() },
  ];
  const view = render(
    <Sidebar brandName="MyPikPak" brandLogoSrc="mark.png" navAriaLabel="主导航" items={entries("files")}
      badgeDescription={(n) => `${n} 个进行中`} />,
  );
  const nav = screen.getByRole("navigation", { name: "主导航" });
  const files = within(nav).getByRole("button", { name: "全部文件" });
  const transfers = within(nav).getByRole("button", { name: "传输" });
  const indicator = nav.querySelector(".mp-nav-indicator")!;
  expect(files).toHaveAttribute("aria-current", "page");
  expect(transfers).not.toHaveAttribute("aria-current");
  expect(indicator).toHaveAttribute("aria-hidden", "true");
  expect((indicator as HTMLElement).style.transform).toBe("translateY(0px)");
  expect((indicator as HTMLElement).style.height).toBe("44px");
  expect(transfers).toHaveAccessibleDescription("3 个进行中");
  const badge = transfers.querySelector(".mp-nav-badge")!;
  expect(badge).toHaveTextContent("3");
  expect(badge).toHaveAttribute("aria-hidden", "true");

  view.rerender(
    <Sidebar brandName="MyPikPak" brandLogoSrc="mark.png" navAriaLabel="主导航" items={entries("transfers")}
      badgeDescription={(n) => `${n} 个进行中`} />,
  );
  expect(within(nav).getByRole("button", { name: "传输" })).toHaveAttribute("aria-current", "page");
  expect(within(nav).getByRole("button", { name: "全部文件" })).not.toHaveAttribute("aria-current");
  expect((indicator as HTMLElement).style.transform).toBe("translateY(44px)");
});

function rect(left: number, top: number, width: number, height: number): DOMRect {
  return {
    x: left, y: top, left, top, width, height, right: left + width, bottom: top + height,
    toJSON: () => ({}),
  } as DOMRect;
}

function mockPanelAndElements(boxes: () => Record<string, DOMRect>) {
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    const map = boxes();
    if (this.classList.contains("mp-dialog-panel")) return map.panel ?? rect(200, 100, 400, 300);
    if (this.id && map[this.id]) return map[this.id]!;
    return rect(0, 0, 0, 0);
  });
}

function originTrigger(id: string, box: DOMRect): HTMLButtonElement {
  const element = document.createElement("button");
  element.id = id;
  element.getBoundingClientRect = () => box;
  document.body.append(element);
  return element;
}

it("Dialog origin priority: explicit element > explicit null centre > undefined activeElement", () => {
  mockPanelAndElements(() => ({}));
  const first = originTrigger("trigger-a", rect(250, 200, 100, 40));
  const second = originTrigger("trigger-b", rect(600, 400, 40, 40));
  first.focus();

  const explicit = render(
    <Dialog open labelledBy="op-title" originElement={second} onClose={() => undefined}>
      <h2 id="op-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  explicit.rerender(
    <Dialog open={false} labelledBy="op-title" originElement={second} onClose={() => undefined}>
      <h2 id="op-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(second).toHaveFocus();
  explicit.unmount();

  first.focus();
  const centred = render(
    <Dialog open labelledBy="cn-title" originElement={null} onClose={() => undefined}>
      <h2 id="cn-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  centred.rerender(
    <Dialog open={false} labelledBy="cn-title" originElement={null} onClose={() => undefined}>
      <h2 id="cn-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(first).not.toHaveFocus();
  centred.unmount();

  first.focus();
  const inferred = render(
    <Dialog open labelledBy="in-title" onClose={() => undefined}>
      <h2 id="in-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  inferred.rerender(
    <Dialog open={false} labelledBy="in-title" onClose={() => undefined}>
      <h2 id="in-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(first).toHaveFocus();
  inferred.unmount();
  first.remove();
  second.remove();
});

it("Dialog applies explicit, inferred, and null origins to transformOrigin", () => {
  mockPanelAndElements(() => ({ panel: rect(200, 100, 400, 300) }));
  const inferred = originTrigger("origin-inferred-transform", rect(250, 200, 100, 40));
  const explicit = originTrigger("origin-explicit-transform", rect(650, 400, 40, 40));

  inferred.focus();
  const explicitView = render(<Dialog open labelledBy="explicit-transform" originElement={explicit} onClose={() => undefined}>
    <h2 id="explicit-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  // UI-R47: an in-viewport trigger outside the panel keeps its real centre so the
  // dialog grows from that trigger instead of clamping the origin to its edge.
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "470px 320px" });
  explicitView.unmount();

  inferred.focus();
  const inferredView = render(<Dialog open labelledBy="inferred-transform" onClose={() => undefined}>
    <h2 id="inferred-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "100px 120px" });
  inferredView.unmount();

  inferred.focus();
  const nullView = render(<Dialog open labelledBy="null-transform" originElement={null} onClose={() => undefined}>
    <h2 id="null-transform">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(screen.getByRole("dialog")).toHaveStyle({ transformOrigin: "50% 50%" });
  nullView.unmount();
  inferred.remove();
  explicit.remove();
});

it("Dialog fallback skips disabled owners instead of leaving focus on body", () => {
  mockPanelAndElements(() => ({}));
  const disabled = document.createElement("button");
  disabled.dataset.dialogFocusFallback = "";
  disabled.disabled = true;
  document.body.append(disabled);
  const main = document.createElement("main");
  document.body.append(main);
  const origin = originTrigger("disabled-fallback-origin", rect(2000, 200, 40, 40));
  const view = render(<Dialog open labelledBy="disabled-fallback" originElement={origin} onClose={() => undefined}>
    <h2 id="disabled-fallback">标题</h2><button type="button">OK</button>
  </Dialog>);
  view.rerender(<Dialog open={false} labelledBy="disabled-fallback" originElement={origin} onClose={() => undefined}>
    <h2 id="disabled-fallback">标题</h2><button type="button">OK</button>
  </Dialog>);
  expect(main).toHaveFocus();
  expect(document.activeElement).not.toBe(document.body);
  view.unmount();
  origin.remove();
  disabled.remove();
  main.remove();
});

it("Upload target picker receives its visible change trigger as the dialog origin", () => {
  const chooseTarget = vi.fn();
  render(<UploadConfirmDialog
    candidates={[{ sourceGrantId: "source", displayName: "photo.jpg", relativeDir: "", kind: "file", fileCount: 1, emptyDirectoryCount: 0, totalBytes: 1 }]}
    target={{ id: null, name: "根目录" }} chooseTarget={chooseTarget} onPick={vi.fn()} onRemove={vi.fn()}
    onClose={vi.fn()} onConfirm={vi.fn()} busy={false} hidden={false} error={null} admission={null} />);
  const change = screen.getByRole("button", { name: "更改" });
  fireEvent.click(change);
  expect(chooseTarget).toHaveBeenCalledExactlyOnceWith(change);
});

it("Dialog restores fallback for disconnected, hidden, zero-size and offscreen origins", () => {
  mockPanelAndElements(() => ({}));
  const main = document.createElement("main");
  document.body.append(main);
  const assertFallback = (label: string, box: DOMRect, attach = true) => {
    const trigger = document.createElement("button");
    trigger.id = `origin-${label}`;
    trigger.getBoundingClientRect = () => box;
    if (attach) document.body.append(trigger);
    const view = render(
      <Dialog open labelledBy={`fb-${label}`} originElement={trigger} onClose={() => undefined}>
        <h2 id={`fb-${label}`}>标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    view.rerender(
      <Dialog open={false} labelledBy={`fb-${label}`} originElement={trigger} onClose={() => undefined}>
        <h2 id={`fb-${label}`}>标题</h2><button type="button">OK</button>
      </Dialog>,
    );
    expect(main, label).toHaveFocus();
    view.unmount();
    trigger.remove();
  };

  assertFallback("disconnected", rect(250, 200, 100, 40), false);
  const hidden = originTrigger("origin-hidden", rect(250, 200, 100, 40));
  hidden.style.visibility = "hidden";
  const hv = render(
    <Dialog open labelledBy="f-h" originElement={hidden} onClose={() => undefined}>
      <h2 id="f-h">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  hv.rerender(
    <Dialog open={false} labelledBy="f-h" originElement={hidden} onClose={() => undefined}>
      <h2 id="f-h">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(main).toHaveFocus();
  hv.unmount();
  hidden.remove();

  assertFallback("zero", rect(250, 200, 0, 0));
  assertFallback("left", rect(-200, 200, 100, 40));
  assertFallback("right", rect(1100, 200, 100, 40));
  assertFallback("top", rect(250, -100, 100, 40));
  assertFallback("bottom", rect(250, 800, 100, 40));
  main.remove();
});

it("Dialog restores focus to a partially offscreen origin (valid)", () => {
  mockPanelAndElements(() => ({}));
  const trigger = originTrigger("origin-partial", rect(-50, 200, 100, 40));
  const view = render(
    <Dialog open labelledBy="pt-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="pt-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  view.rerender(
    <Dialog open={false} labelledBy="pt-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="pt-title">标题</h2><button type="button">OK</button>
    </Dialog>,
  );
  expect(trigger).toHaveFocus();
  view.unmount();
  trigger.remove();
});

it("Dialog restores focus to a valid origin and falls back to the caller owner otherwise", () => {
  mockPanelAndElements(() => ({}));
  const trigger = originTrigger("origin-focus", rect(250, 200, 100, 40));
  trigger.focus();
  const view = render(
    <Dialog open labelledBy="focus-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.getByRole("button", { name: "确定" })).toHaveFocus();
  view.rerender(
    <Dialog open={false} labelledBy="focus-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(trigger).toHaveFocus();

  const main = document.createElement("main");
  document.body.append(main);
  const stray = document.createElement("button");
  stray.getBoundingClientRect = () => rect(10, 10, 10, 10);
  const second = render(
    <Dialog open labelledBy="focus-title" originElement={stray} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  second.rerender(
    <Dialog open={false} labelledBy="focus-title" originElement={stray} onClose={() => undefined}>
      <h2 id="focus-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(main).toHaveFocus();
  expect(document.activeElement).not.toBe(document.body);
  main.remove();
  trigger.remove();
});

it("Dialog keeps its exit/focus chain under reduced motion", () => {
  mockPanelAndElements(() => ({}));
  document.documentElement.dataset.reducedMotion = "true";
  const trigger = originTrigger("origin-rm", rect(250, 200, 100, 40));
  trigger.focus();
  const view = render(
    <Dialog open labelledBy="rm-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="rm-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  view.rerender(
    <Dialog open={false} labelledBy="rm-title" originElement={trigger} onClose={() => undefined}>
      <h2 id="rm-title">标题</h2>
      <button type="button">确定</button>
    </Dialog>,
  );
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(trigger).toHaveFocus();
  delete document.documentElement.dataset.reducedMotion;
  trigger.remove();
});

it("Select flips above the trigger when below has no room and keeps 120px of list", () => {
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(768);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.classList.contains("mp-select-trigger")) return rect(100, 560, 240, 40);
    return rect(0, 0, 0, 0);
  });
  render(<Select id="flip" value="a" onChange={() => undefined}>
    <option value="a">永久有效</option>
    <option value="b">7天</option>
  </Select>);
  fireEvent.click(screen.getByRole("combobox"));
  const list = screen.getByRole("listbox");
  expect(list.style.bottom).toBe("214px");
  expect(list.style.top).toBe("");
  expect(list.style.maxHeight).toBe("546px");
  fireEvent.keyDown(list, { key: "Escape" });
});

it("Select keeps below placement when there is room", () => {
  vi.spyOn(window, "innerHeight", "get").mockReturnValue(768);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    if (this.classList.contains("mp-select-trigger")) return rect(100, 100, 240, 40);
    return rect(0, 0, 0, 0);
  });
  render(<Select id="below" value="a" onChange={() => undefined}>
    <option value="a">永久有效</option>
    <option value="b">7天</option>
  </Select>);
  fireEvent.click(screen.getByRole("combobox"));
  const list = screen.getByRole("listbox");
  expect(list.style.top).toBe("146px");
  expect(list.style.bottom).toBe("");
  fireEvent.keyDown(list, { key: "Escape" });
});

it("Select closes on scroll or resize and Tab traverses the dialog in both directions", async () => {
  const user = userEvent.setup();
  render(<Dialog open labelledBy="select-traversal" onClose={() => undefined}>
    <h2 id="select-traversal">标题</h2>
    <button type="button">前一个</button>
    <label htmlFor="traversal-select">有效期</label>
    <Select id="traversal-select" value="a" onChange={() => undefined}>
      <option value="a">永久有效</option><option value="b">7天</option>
    </Select>
    <button type="button">后一个</button>
  </Dialog>);
  const trigger = screen.getByRole("combobox", { name: "有效期" });
  await user.click(trigger);
  expect(screen.getByRole("listbox")).toHaveFocus();
  await user.tab();
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(screen.getByRole("button", { name: "后一个" })).toHaveFocus();

  await user.click(trigger);
  await user.tab({ shift: true });
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(screen.getByRole("button", { name: "前一个" })).toHaveFocus();

  await user.click(trigger);
  fireEvent.scroll(window);
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();
  await user.click(trigger);
  fireEvent.resize(window);
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(trigger).toHaveFocus();
});

it("Select cycles through repeated-character matches", () => {
  render(<Select id="repeat" value="7" onChange={() => undefined}>
    <option value="7">7天</option>
    <option value="77">77天</option>
    <option value="14">14天</option>
  </Select>);
  fireEvent.click(screen.getByRole("combobox"));
  const list = screen.getByRole("listbox");
  const active = () => list.querySelector('[data-active="true"]')?.textContent;
  expect(active()).toBe("7天");
  fireEvent.keyDown(list, { key: "7" });
  expect(active()).toBe("77天");
  fireEvent.keyDown(list, { key: "7" });
  expect(active()).toBe("7天");
});

it("M-04 records the analytic and sampled overshoot separately and stays within 3% sampled", () => {
  expect(INDICATOR_DURATION_MS).toBe(300);
  const match = /^linear\((.*)\)$/.exec(SPRING_INDICATOR_EASING);
  expect(match).not.toBeNull();
  const sampledPoints = match![1]!.split(",").map(Number);
  const sampledOvershoot = (Math.max(...sampledPoints) - 1) * 100;

  const stiffness = 360;
  const damping = 32;
  const w0 = Math.sqrt(stiffness);
  const zeta = damping / (2 * w0);
  const wd = w0 * Math.sqrt(1 - zeta * zeta);
  let analyticPeak = 0;
  for (let index = 0; index <= 200000; index += 1) {
    const t = (index / 200000) * 1.5;
    const decay = Math.exp(-zeta * w0 * t);
    const value = 1 - decay * (Math.cos(wd * t) + ((zeta * w0) / wd) * Math.sin(wd * t));
    analyticPeak = Math.max(analyticPeak, value);
  }
  const analyticOvershoot = (analyticPeak - 1) * 100;
  expect(analyticOvershoot).toBeGreaterThan(0.7);
  expect(analyticOvershoot).toBeLessThan(0.74);
  expect(sampledOvershoot).toBeGreaterThan(0.25);
  expect(sampledOvershoot).toBeLessThan(0.35);
  expect(sampledOvershoot).toBeLessThanOrEqual(3);
  expect(createSpringEasing(360, 32)).toBe(SPRING_INDICATOR_EASING);
});

type FakeAnimation = {
  playState: string;
  pending: boolean;
  commitStyles: ReturnType<typeof vi.fn>;
  cancel: ReturnType<typeof vi.fn>;
  finished: Promise<Animation>;
  onfinish: (() => void) | null;
  oncancel: (() => void) | null;
};

function captureAnimations() {
  const calls: { keyframes: Keyframe[]; options: KeyframeAnimationOptions; anim: FakeAnimation }[] = [];
  // jsdom has no Web Animations; install the method so the component takes the animation path.
  if (typeof HTMLElement.prototype.animate !== "function") {
    Object.defineProperty(HTMLElement.prototype, "animate", {
      configurable: true, writable: true, value: () => undefined,
    });
  }
  vi.spyOn(HTMLElement.prototype, "animate").mockImplementation((function (
    _keyframes: Keyframe[] | PropertyIndexedKeyframes | null,
    options?: number | KeyframeAnimationOptions,
  ) {
    const anim: FakeAnimation = {
      playState: "running",
      pending: false,
      commitStyles: vi.fn(),
      cancel: vi.fn(),
      finished: new Promise<Animation>(() => undefined),
      onfinish: null,
      oncancel: null,
    };
    calls.push({
      keyframes: _keyframes as Keyframe[],
      options: (options ?? {}) as KeyframeAnimationOptions,
      anim,
    });
    return anim as unknown as Animation;
  }) as unknown as typeof HTMLElement.prototype.animate);
  return calls;
}

function shell(transitionKey: string, children: ReactNode) {
  return (
    <AppShell wallpaperSrc="wall.png" brandName="MyPikPak" brandLogoSrc="mark.png"
      navAriaLabel="主导航" toolbarAriaLabel="工具栏" navItems={[]} transitionKey={transitionKey}>
      {children}
    </AppShell>
  );
}

it("M-05 commits the in-flight opacity on A→B→C instead of restarting from zero", () => {
  const calls = captureAnimations();
  const view = render(shell("a", <button type="button">A</button>));
  expect(calls).toHaveLength(0);
  view.rerender(shell("b", <button type="button">B</button>));
  expect(calls).toHaveLength(1);
  expect(calls[0]!.keyframes).toEqual([{ opacity: 0 }, { opacity: 1 }]);
  expect(calls[0]!.options.duration).toBe(140);
  view.rerender(shell("c", <h1>页面 C</h1>));
  expect(calls[0]!.anim.commitStyles).toHaveBeenCalledTimes(1);
  expect(calls[0]!.anim.cancel).toHaveBeenCalled();
  expect(calls[1]!.keyframes).toEqual([{ opacity: 1 }]);
  view.rerender(shell("a", <h1>页面 A</h1>));
  expect(calls[1]!.anim.commitStyles).toHaveBeenCalledTimes(1);
  expect(calls[2]!.keyframes).toEqual([{ opacity: 1 }]);
  view.unmount();
});

it("M-05 uses the 120ms reduced keyframes and still hands focus to the new page", () => {
  const calls = captureAnimations();
  document.documentElement.dataset.reducedMotion = "true";
  const view = render(shell("a", <div><button type="button">旧页</button><h1>旧标题</h1></div>));
  screen.getByRole("button", { name: "旧页" }).focus();
  view.rerender(shell("b", <div><div style={{ display: "none" }}><button type="button">旧页</button></div><h1>新标题</h1></div>));
  expect(calls[0]!.options.duration).toBe(120);
  expect(calls[0]!.options.easing).toBe("ease-out");
  const heading = screen.getByRole("heading", { name: "新标题" });
  expect(heading).toHaveFocus();
  expect(heading).toHaveAttribute("tabindex", "-1");
  delete document.documentElement.dataset.reducedMotion;
  view.unmount();
});

it("M-05 hands focus to the new page when the old route unmounts", () => {
  const view = render(shell("a", <div><button type="button">旧页</button><h1>旧标题</h1></div>));
  screen.getByRole("button", { name: "旧页" }).focus();
  view.rerender(shell("b", <div><h1>新标题</h1></div>));
  expect(screen.getByRole("heading", { name: "新标题" })).toHaveFocus();
  view.unmount();
});

it("M-05 ignores a hidden old heading and a late finish while handing off focus", () => {
  const calls = captureAnimations();
  const view = render(shell("files:root", <div><button type="button">文件操作</button><h1>全部文件</h1></div>));
  screen.getByRole("button", { name: "文件操作" }).focus();
  view.rerender(shell("trash", <div>
    <div style={{ display: "none" }}><button type="button">文件操作</button><h1>全部文件</h1></div>
    <h1>回收站</h1>
  </div>));
  const trashHeading = screen.getByRole("heading", { name: "回收站" });
  expect(trashHeading).toHaveFocus();
  calls[0]!.anim.onfinish?.();
  expect(trashHeading).toHaveFocus();
  view.unmount();
});

it("U-1 shows no name error before typing but keeps submit disabled", () => {
  const onSubmit = vi.fn();
  const view = render(<NameDialog open mode="create" onClose={vi.fn()} onSubmit={onSubmit} />);
  const input = screen.getByRole("textbox", { name: "文件夹名称" });
  const submit = screen.getByRole("button", { name: "创建" });
  expect(input).toHaveValue("");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(submit).toBeDisabled();
  expect(input).not.toHaveAttribute("aria-invalid");

  fireEvent.change(input, { target: { value: "bad/name" } });
  expect(screen.getByRole("alert")).toHaveTextContent("名称不能包含控制字符、/ 或 \\ 字符。");
  expect(submit).toBeDisabled();

  fireEvent.change(input, { target: { value: "旅行" } });
  expect(screen.queryByRole("alert")).toBeNull();
  expect(submit).toBeEnabled();
  fireEvent.click(submit);
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("旅行");

  view.unmount();
});

it("U-1 keeps rename unchanged disabled and fills a suggestion without submitting", () => {
  const onSubmit = vi.fn();
  const view = render(
    <NameDialog open mode="rename" initialValue="旧名称" suggestion="旧名称(1)" onClose={vi.fn()} onSubmit={onSubmit} />,
  );
  const input = screen.getByRole("textbox", { name: "新名称" });
  const submit = screen.getByRole("button", { name: "重命名" });
  expect(input).toHaveValue("旧名称");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(submit).toBeDisabled();

  fireEvent.change(input, { target: { value: "" } });
  expect(screen.getByRole("alert")).toHaveTextContent("名称不能为空。");
  fireEvent.click(screen.getByRole("button", { name: "改用建议名称" }));
  expect(input).toHaveValue("旧名称(1)");
  expect(onSubmit).not.toHaveBeenCalled();

  fireEvent.change(input, { target: { value: "旧名称" } });
  expect(submit).toBeDisabled();

  view.rerender(
    <NameDialog open={false} mode="rename" initialValue="旧名称" suggestion="旧名称(1)" onClose={vi.fn()} onSubmit={onSubmit} />,
  );
  view.rerender(
    <NameDialog open mode="rename" initialValue="下一个名称" suggestion={null} onClose={vi.fn()} onSubmit={onSubmit} />,
  );
  expect(screen.getByRole("textbox", { name: "新名称" })).toHaveValue("下一个名称");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.getByRole("button", { name: "重命名" })).toBeDisabled();
});
