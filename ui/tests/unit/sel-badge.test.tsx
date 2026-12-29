import fs from "node:fs";
import path from "node:path";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { FileRow } from "../../src/components/FileRow";
import { TaskRow } from "../../src/components/TaskRow";
import { FileCard, type CollectionEntry } from "../../src/components/FileCard";
import { SelectionCircle } from "../../src/components/SelectionCircle";

const UI_ROOT = path.resolve(import.meta.dirname, "../..");
const readSrc = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");
const readCss = () => readSrc("src/components/styles/components/selection-circle.css");

function splitSelectors(source: string): string[] {
  const selectors: string[] = [];
  let depth = 0;
  let start = 0;
  for (let index = 0; index < source.length; index += 1) {
    const char = source[index];
    if (char === "(") depth += 1;
    else if (char === ")") depth = Math.max(0, depth - 1);
    else if (char === "," && depth === 0) {
      selectors.push(source.slice(start, index));
      start = index + 1;
    }
  }
  selectors.push(source.slice(start));
  return selectors.map((selector) => selector.replace(/\s+/g, " ").trim()).filter(Boolean);
}

const entry = (id: string): CollectionEntry => ({
  id, name: `${id}.mp4`, kind: "file", category: "video", sizeLabel: "1 GB", modifiedLabel: "2026-12-01",
});

const rowHarness = (overrides: Partial<Parameters<typeof FileRow>[0]> = {}) => ({
  selectItemLabel: (name: string) => `选择 ${name}`,
  onSelect: vi.fn(),
  onOpen: vi.fn(),
  onArrowNav: vi.fn(),
  ...overrides,
});

describe("SEL-R1 FileRow badge on the tile (supersedes the BRW-B22a leading slot for rows)", () => {
  it("sel_r1a_tile_wraps_icon_and_badge_as_siblings_no_reserved_column", () => {
    const harness = rowHarness();
    const { container } = render(
      <div role="listbox"><FileRow {...harness} entry={entry("a")} selected={false} starredLabel="已加星" /></div>,
    );
    const tileWrap = container.querySelector(".mp-file-row .mp-selection-tile")!;
    expect(tileWrap).toBeTruthy();
    // No reserved leading circle: the tile wrapper is the name cell's first child.
    expect(container.querySelector(".mp-file-row-name-cell")!.firstElementChild).toBe(tileWrap);
    const visual = tileWrap.querySelector(".mp-type-tile")!;
    const badge = tileWrap.querySelector<HTMLButtonElement>("button.mp-select-circle--badge")!;
    expect(badge).toBeTruthy();
    // Sibling overlay, not a nested control, and the button itself is announced.
    expect(visual.parentElement).toBe(tileWrap);
    expect(badge.parentElement).toBe(tileWrap);
    expect(badge.querySelector("button")).toBeNull();
    expect(badge.getAttribute("aria-hidden")).not.toBe("true");
    expect(visual.getAttribute("aria-hidden")).toBe("true");
    expect(badge).toHaveAttribute("aria-checked", "false");
    expect(badge.getAttribute("aria-label")).toBe("选择 a.mp4");
    // The superseded leading circle and the double indicator are gone.
    expect(container.querySelectorAll(".mp-file-row .mp-select-circle:not(.mp-select-circle--badge)")).toHaveLength(0);
    expect(container.querySelector(".mp-file-row .mp-type-check-badge")).toBeNull();
  });

  it("sel_r1b_badge_click_toggles_additively_without_opening", () => {
    const onOpen = vi.fn();
    const harness = rowHarness({ onOpen });
    render(
      <div role="listbox"><FileRow {...harness} entry={entry("a")} selected={false} starredLabel="已加星" /></div>,
    );
    const badge = screen.getByRole("checkbox", { name: "选择 a.mp4" });
    fireEvent.click(badge);
    // One toggle (stopPropagation keeps the row body from double-firing), always additive.
    expect(harness.onSelect).toHaveBeenCalledTimes(1);
    expect(harness.onSelect).toHaveBeenCalledWith("a", { additive: true, range: false });
    expect(onOpen).not.toHaveBeenCalled();
  });

  it("sel_r1c_badge_shift_range_and_row_body_and_space_semantics_kept", () => {
    const harness = rowHarness();
    const { container } = render(
      <div role="listbox"><FileRow {...harness} entry={entry("a")} selected={false} starredLabel="已加星" /></div>,
    );
    fireEvent.click(screen.getByRole("checkbox", { name: "选择 a.mp4" }), { shiftKey: true });
    expect(harness.onSelect).toHaveBeenLastCalledWith("a", { additive: true, range: true });

    // Row body clicks keep BRW-B14 modifiers.
    fireEvent.click(container.querySelector(".mp-file-row-name")!, { ctrlKey: true });
    expect(harness.onSelect).toHaveBeenLastCalledWith("a", { additive: true, range: false });
    fireEvent.click(container.querySelector(".mp-file-row-name")!);
    expect(harness.onSelect).toHaveBeenLastCalledWith("a", { additive: false, range: false });

    // Space on the focused row still toggles.
    fireEvent.keyDown(container.querySelector(".mp-file-row")!, { key: " " });
    expect(harness.onSelect).toHaveBeenLastCalledWith("a", { additive: true, range: false });
  });

  it("sel_r1d_badge_does_not_swallow_row_dragstart", () => {
    const onItemDragStart = vi.fn();
    const harness = rowHarness({ onItemDragStart });
    const { container } = render(
      <div role="listbox"><FileRow {...harness} entry={entry("a")} selected={false} starredLabel="已加星" /></div>,
    );
    const row = container.querySelector<HTMLElement>(".mp-file-row")!;
    expect(row).toHaveAttribute("draggable", "true");
    fireEvent.dragStart(row.querySelector(".mp-select-circle--badge")!);
    expect(onItemDragStart).toHaveBeenCalledTimes(1);
    expect(onItemDragStart.mock.calls[0]?.[1]).toBe("a");
  });
});

describe("SEL-R1 TaskRow badge", () => {
  const taskHarness = () => ({
    onSelect: vi.fn(),
    onArrowNav: vi.fn(),
  });

  it("lc106_task_row_without_selection_is_a_list_item", () => {
    render(
      <div role="list">
        <TaskRow taskId="t1" name="电影.mkv" category="video" metaText="1 MB" state="running"
          onArrowNav={vi.fn()} trailing={<span>50%</span>} />
      </div>,
    );
    const row = screen.getByRole("listitem");
    expect(row).not.toHaveAttribute("aria-selected");
    expect(screen.queryByRole("checkbox")).toBeNull();
    fireEvent.click(row);
    fireEvent.keyDown(row, { key: " " });
  });

  it("sel_r1e_task_tile_wraps_badge_and_click_selects_additively", () => {
    const harness = taskHarness();
    const { container } = render(
      <div role="listbox">
        <TaskRow taskId="t1" name="电影.mkv" category="video" metaText="下载中" state="running" selected={false}
          selectItemLabel={(name: string) => `选择 ${name}`}
          onSelect={harness.onSelect} onArrowNav={harness.onArrowNav} trailing={<span>50%</span>} />
      </div>,
    );
    const tileWrap = container.querySelector(".mp-task-row .mp-selection-tile")!;
    expect(tileWrap.querySelector(".mp-task-tile[aria-hidden=\"true\"]")).toBeTruthy();
    const badge = tileWrap.querySelector<HTMLButtonElement>("button.mp-select-circle--badge")!;
    expect(badge.getAttribute("aria-label")).toBe("选择 电影.mkv");
    expect(container.querySelector(".mp-task-row .mp-type-check-badge")).toBeNull();

    fireEvent.click(badge);
    expect(harness.onSelect).toHaveBeenCalledWith("t1", true, false);
    fireEvent.click(badge, { shiftKey: true });
    expect(harness.onSelect).toHaveBeenLastCalledWith("t1", true, true);

    // Row body click keeps its own single-select semantics.
    fireEvent.click(container.querySelector(".mp-task-name")!);
    expect(harness.onSelect).toHaveBeenLastCalledWith("t1", false, false);

    fireEvent.keyDown(container.querySelector(".mp-task-row")!, { key: " " });
    expect(harness.onSelect).toHaveBeenLastCalledWith("t1", true);
  });
});

describe("SEL-R1 shared circle badge variant and CSS contract", () => {
  it("sel_r1f_selection_circle_badge_prop_paints_10px_check", () => {
    const onSelect = vi.fn();
    render(<SelectionCircle badge entryId="a" name="a.mp4" label="选择 a.mp4" selected onSelect={onSelect} />);
    const circle = screen.getByRole("checkbox", { name: "选择 a.mp4" });
    expect(circle).toHaveClass("mp-select-circle", "mp-select-circle--badge");
    const check = circle.querySelector("svg[data-icon=\"check\"]")!;
    expect(check.getAttribute("width")).toBe("10");
    // Non-badge keeps the 12 px check.
    render(<SelectionCircle entryId="b" name="b.mp4" label="选择 b.mp4" selected onSelect={vi.fn()} />);
    expect(screen.getByRole("checkbox", { name: "选择 b.mp4" }).querySelector("svg[data-icon=\"check\"]")!.getAttribute("width")).toBe("12");
  });

  it("sel_r1g_css_full_tile_control_ring_only_fade_corner_dot_tokens", () => {
    // Parse the sheet into (selector, declarations) rules so assertions target selectors and
    // declarations independently of formatting/line breaks (SEL-F1: no brittle regex).
    const code = readCss().replace(/\/\*[\s\S]*?\*\//g, "");
    const rules = [...code.matchAll(/([^{}]+)\{([^{}]*)\}/g)].map((m) => ({
      selectors: splitSelectors(m[1]!),
      decls: Object.fromEntries(
        m[2]!.split(";")
          .map((d) => d.split(":").map((p) => p.trim()))
          .flatMap((kv) => {
            const [prop, value, extra] = kv;
            return prop && value && extra === undefined ? [[prop, value] as const] : [];
          }),
      ),
    }));
    const ruleFor = (selector: string) => rules.find((r) => r.selectors.includes(selector));

    // Tile host + full-tile clickable control (>= 28 px hit on the 30 px tile), always live.
    expect(ruleFor(".mp-selection-tile")?.decls).toMatchObject({ position: "relative", display: "inline-grid", flex: "none" });
    expect(ruleFor(".mp-select-circle--badge")?.decls).toMatchObject({
      position: "absolute", inset: "0", opacity: "1", "pointer-events": "auto", "z-index": "calc(var(--z-base) + 3)",
    });

    // SEL-F1: checked AND unchecked share the 14 px dot at the tile's bottom-right (-4 overhang).
    expect(ruleFor(".mp-select-circle--badge .mp-select-circle-ring")?.decls).toMatchObject({
      position: "absolute", right: "-4px", bottom: "-4px", width: "14px", height: "14px",
    });
    expect(ruleFor('.mp-select-circle--badge[aria-checked="true"] .mp-select-circle-ring')?.decls)
      .toMatchObject({ background: "var(--color-accent)", "border-color": "var(--color-primary-fg)" });
    expect(ruleFor('.mp-select-circle--badge[aria-checked="mixed"] .mp-select-circle-ring')?.decls).toBeTruthy();

    // Unchecked ring hidden at rest; the control itself never fades.
    expect(ruleFor('.mp-select-circle--badge[aria-checked="false"] .mp-select-circle-ring')?.decls).toMatchObject({ opacity: "0" });

    // Reveal: the badge's own hover/:focus-visible plus keyboard-focused rows (files, tasks,
    // history — shares reuse these rows). Work must be equal everywhere: one rule, no per-page
    // duplicates; .mp-selecting reveals the ring only in the rows of 传输 (TRF-R4), not in the file list.
    const reveal = rules.find((r) => r.decls.opacity === "1" && r.selectors.some((s) => s.includes("--badge:hover")));
    expect(reveal?.selectors).toEqual([
      '.mp-select-circle--badge:hover[aria-checked="false"] .mp-select-circle-ring',
      '.mp-select-circle--badge:focus-visible[aria-checked="false"] .mp-select-circle-ring',
      '.mp-file-row:focus-visible .mp-select-circle--badge[aria-checked="false"] .mp-select-circle-ring',
      '.mp-task-row:focus-visible .mp-select-circle--badge[aria-checked="false"] .mp-select-circle-ring',
      '.mp-history-row:focus-visible .mp-select-circle--badge[aria-checked="false"] .mp-select-circle-ring',
    ]);
    expect(ruleFor(".mp-selecting :is(.mp-task-row, .mp-cloud-task) .mp-select-circle--badge[aria-checked=\"false\"] .mp-select-circle-ring")?.decls)
      .toEqual({ opacity: "1" });

    // No duplicate history inset rules here: history.css owns the thumb re-inset.
    expect(rules.some((r) => r.selectors.some((s) => s.includes(".mp-history-thumb")))).toBe(false);
    expect(rules.some((r) => r.decls.right === "4px" || r.decls.bottom === "8px")).toBe(false);

    // Keyboard focus and forced colors keep the circle usable.
    expect(code).toContain(":focus-visible");
    expect(code).toContain("@media (forced-colors: active)");
    expect(code).toContain("Highlight");

    // No new hardcoded colors in the shared circle sheet.
    expect(readCss()).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    expect(readCss()).not.toMatch(/rgba?\(/);
  });

  it("sel_r1h_grid_markers_unchanged_20px_leading_slot_kept", () => {
    const harness = rowHarness();
    const { container } = render(
      <div role="listbox" className="mp-file-grid">
        <FileCard entry={entry("a")} selected={false} metaText="1 GB" starredLabel="已加星"
          onSelect={harness.onSelect} onOpen={harness.onOpen} onArrowNav={harness.onArrowNav} />
      </div>,
    );
    const circle = container.querySelector(".mp-file-card .mp-select-circle")!;
    expect(circle).toBeTruthy();
    expect(circle.classList.contains("mp-select-circle--badge")).toBe(false);
    expect(container.querySelector(".mp-file-card .mp-selection-tile")).toBeNull();

    const css = readCss();
    // Grid keeps the 20 px circle at the card's top-left corner.
    expect(css).toMatch(/\.mp-select-circle-ring\s*\{[^}]*width:\s*20px;[^}]*height:\s*20px;/);
    const cardRule = css.match(/\.mp-file-card \.mp-select-circle\s*\{([^}]*)\}/)?.[1] ?? "";
    expect(cardRule).toContain("top: 6px");
    expect(cardRule).toContain("left: 6px");
  });
});
