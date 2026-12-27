import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import userEvent from "@testing-library/user-event";
import { useState, type ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { AppShell, Dialog, EmptyState, LoadingState, Select, Sidebar, Toast } from "../../src/components";
import { FilterChips } from "../../src/components/FilterChips";
import { INDICATOR_DURATION_MS, SPRING_INDICATOR_EASING, createSpringEasing } from "../../src/components/motion";
import { DriveMenu } from "../../src/features/files/DriveMenu";
import { NameDialog } from "../../src/features/files/NameDialog";
import { selectionBarTop } from "../../src/features/floating-bubble/FloatingBubble";
import { rect } from "./ui-restyle-test-helpers";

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

it("UI-R50b chip plate hides without a selection and snaps in place for the next one", () => {
  const cancel = vi.fn();
  const animate = vi.fn(() => ({ playState: "running", pending: false, cancel } as unknown as Animation));
  (HTMLElement.prototype as unknown as { animate: typeof animate }).animate = animate;
  const ChipFixture = () => {
    const [selected, setSelected] = useState<"all" | "folder" | null>("all");
    return <FilterChips ariaLabel="筛选类别">
      {(["all", "folder"] as const).map((value, index) => <button key={value} type="button" className="mp-filter-chip"
        aria-pressed={selected === value} ref={(node) => {
          if (!node) return;
          Object.defineProperties(node, {
            offsetLeft: { configurable: true, value: index * 60 },
            offsetWidth: { configurable: true, value: 52 },
          });
        }} onClick={() => setSelected((current) => current === value ? null : value)}>{value}</button>)}
    </FilterChips>;
  };
  render(<ChipFixture />);
  const indicator = document.querySelector<HTMLElement>(".mp-filter-chip-indicator")!;
  fireEvent.click(screen.getByRole("button", { name: "folder" }));
  expect(animate).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "folder" }));
  expect(cancel).toHaveBeenCalledTimes(1);
  expect(indicator.style.opacity).toBe("0");

  fireEvent.click(screen.getByRole("button", { name: "all" }));
  expect(animate).toHaveBeenCalledTimes(1);
  expect(indicator.style.opacity).toBe("1");
  expect(indicator.style.transform).toBe("translateX(0px)");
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

it("UI-R51b DriveMenu stays mounted when reopened before its exit animation finishes", async () => {
  let finishExit!: () => void;
  const enter = { playState: "finished", pending: false, cancel: vi.fn(), finished: Promise.resolve() } as unknown as Animation;
  let exit!: Animation;
  exit = { playState: "running", pending: false, cancel: vi.fn(), finished: new Promise<Animation>((resolve) => { finishExit = () => resolve(exit); }) } as unknown as Animation;
  const parked = { playState: "running", pending: false, cancel: vi.fn(), finished: new Promise<Animation>(() => undefined) } as unknown as Animation;
  const animate = vi.fn<HTMLElement["animate"]>().mockReturnValueOnce(enter).mockReturnValueOnce(exit).mockReturnValue(parked);
  (HTMLElement.prototype as unknown as { animate: typeof animate }).animate = animate;
  const anchor = document.createElement("button");
  document.body.append(anchor);
  const closed = vi.fn();
  const menu = (token: number) => (
    <DriveMenu className="mp-context-menu" label="条目操作" anchor={anchor}
      position={{ left: 1, top: 1 }} reopenToken={token} onClose={closed}>
      <button type="button">打开</button>
    </DriveMenu>
  );
  const { rerender } = render(menu(1));
  const node = screen.getByRole("menu");
  fireEvent.keyDown(node, { key: "Escape" });
  expect(node.dataset.closing).toBe("true");
  rerender(menu(2));
  expect(screen.getByRole("menu")).toBeInTheDocument();
  expect(node.dataset.closing).toBeUndefined();
  await act(async () => { finishExit(); await Promise.resolve(); });
  expect(closed).not.toHaveBeenCalled();
  expect(screen.getByRole("menu")).toBeInTheDocument();
  anchor.remove();
});

it("UI-R56-12 routes every page state through the shared centering container", () => {
  const source = (path: string) => readFileSync(resolve(process.cwd(), path), "utf8");
  const { container } = render(<EmptyState icon="folder" title="此文件夹为空" description="空目录" />);
  const region = container.querySelector(".mp-empty-region");
  expect(region?.firstElementChild?.classList.contains("mp-empty-state")).toBe(true);
  expect(container.querySelectorAll(".mp-empty-region")).toHaveLength(1);
  const loading = render(<LoadingState delayMs={0} />).container;
  expect(loading.querySelector(".mp-empty-region")?.firstElementChild?.classList.contains("mp-loading-state")).toBe(true);

  const content = source("src/components/styles/components/content.css");
  expect(content).toMatch(/\.mp-page\s*\{[^}]*flex:\s*1 1 auto;[^}]*min-height:\s*0;[^}]*display:\s*flex;/);
  expect(content).toMatch(/\.mp-page-canvas\s*\{[^}]*flex:\s*1 1 auto;[^}]*min-height:\s*0;[^}]*display:\s*flex;/);
  expect(content).toMatch(/\.mp-empty-region\s*\{[^}]*flex:\s*1 1 auto;[^}]*min-height:\s*0;[^}]*display:\s*flex;/);
  expect(content).toMatch(/\.mp-empty-region > \.mp-empty-state\s*\{[^}]*translateY\(var\(--empty-optical-offset\)\)/);
  // The old fixed-height overlay is gone: the state centres in the real remaining height.
  expect(content).not.toContain(":has(> .mp-empty-state)");
  expect(content).not.toContain("min-height: 480px");
  expect(source("src/components/styles/tokens.css")).toContain("--empty-optical-offset: -4%");
  expect(source("src/features/history/history.css")).not.toContain(".mp-history-empty");
  expect(source("src/features/transfers/transfers.css")).not.toContain(".mp-page-canvas { margin-top");

  for (const page of [
    "src/features/files/FilesPage.tsx", // the files column owns exactly one .mp-page (its keep-alive wrapper in WorkspacePages)
    "src/features/trash/TrashPage.tsx",
    "src/features/history/HistoryPage.tsx",
    "src/features/shares/SharesPage.tsx",
    "src/features/transfers/TransfersPage.tsx",
    "src/features/cloud-downloads/CloudTasksPage.tsx",
    "src/features/search/components/SearchResultsPage/page.tsx",
    "src/features/archive/ArchivePreviewPage.tsx",
  ]) {
    expect(source(page), page).toContain("mp-page");
  }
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
  expect(surfaces.match(/--surface-menu-bg:/g)).toBeNull();
  expect(tokens).toContain("--surface-menu-bg: rgb(246 248 251 / var(--glass-el-alpha));");
  expect(source("src/features/floating-bubble/floating-bubble.css")).toContain(".mp-bubble-anchor .mp-bubble-ball");
  expect(source("src/features/shares/shares.css")).toContain(".mp-share-row-action");
  expect(source("src/features/login/LoginPage.css")).not.toContain("4000ms");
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
  // LC-43: a top-side layer pins its clamped top edge (anchor top 560 - offset 6 - height 0).
  expect(list.style.top).toBe("554px");
  expect(list.style.bottom).toBe("");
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

it("UI-49 the page slot takes the focus without a ring", () => {
  render(shell("a", <button type="button">A</button>));
  // `[data-focus-sink]` in shell.css; the same mark as on the player.
  expect(document.querySelector("main.mp-page-slot")).toHaveAttribute("data-focus-sink");
  expect(readFileSync(resolve(process.cwd(), "src/components/styles/components/shell.css"), "utf8"))
    .toMatch(/\[data-focus-sink\]:focus-visible\s*\{\s*outline: none;/);
});

it("M-05 commits the in-flight opacity on A→B→C instead of restarting from zero", () => {
  const calls = captureAnimations();
  const view = render(shell("a", <button type="button">A</button>));
  expect(calls).toHaveLength(0);
  view.rerender(shell("b", <button type="button">B</button>));
  expect(calls).toHaveLength(1);
  expect(calls[0]!.keyframes).toEqual([
    { opacity: 0, transform: "translateX(8px)" },
    { opacity: 1, transform: "translateX(0)" },
  ]);
  expect(calls[0]!.options.duration).toBe(140);
  view.rerender(shell("c", <h1>页面 C</h1>));
  expect(calls[0]!.anim.commitStyles).toHaveBeenCalledTimes(1);
  expect(calls[0]!.anim.cancel).toHaveBeenCalled();
  expect(calls[1]!.keyframes).toEqual([{ opacity: 1, transform: "translateX(0)" }]);
  view.rerender(shell("a", <h1>页面 A</h1>));
  expect(calls[1]!.anim.commitStyles).toHaveBeenCalledTimes(1);
  expect(calls[2]!.keyframes).toEqual([{ opacity: 1, transform: "translateX(0)" }]);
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
  fireEvent.click(screen.getByRole("button", { name: "改用建议名称：旧名称(1)" }));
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
