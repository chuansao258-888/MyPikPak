// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useLayoutEffect } from "react";
import { afterEach, beforeEach, expect, it, onTestFinished, vi } from "vitest";
import { PosterWall } from "../../src/components/works/PosterWall";
import { libraryWorkEntry } from "../../src/features/library/domain/workLabel";
import { zhCN } from "../../src/locales/zh-CN";
import { libraryDetail, libraryEntity, libraryWork, mountLibrary } from "./support/libraryPage";

// Review ui11/ui12 F2: the way back to a work of the third page of 作品.

const COLUMNS = 4;
const CARD = 240;
const GAP = 20;
const VIEWPORT = 800;
const works = Array.from({ length: 240 }, (_, index) => libraryWork(`w${index + 1}`));
const WANTED = "w230";

/** jsdom has no layout. The wall gets the boxes of a grid with four columns; the panel cuts its position to the
 *  height of the wall and reports a change later, as a browser does. */
function fakeLayout() {
  const style = document.head.appendChild(document.createElement("style"));
  style.textContent = `.mp-work-poster-wall { grid-template-columns: ${"100px ".repeat(COLUMNS)}; row-gap: ${GAP}px; }`;
  const wall = () => document.querySelector<HTMLElement>(".mp-work-poster-wall");
  const padding = (side: "paddingTop" | "paddingBottom") => Number.parseFloat(wall()?.style[side] ?? "") || 0;
  let top = 0;
  const cut = (value: number) => {
    const rows = Math.ceil((wall()?.children.length ?? 0) / COLUMNS);
    const height = rows * (CARD + GAP) - GAP + padding("paddingTop") + padding("paddingBottom");
    return Math.max(0, Math.min(value, height - VIEWPORT));
  };
  const panel = document.querySelector<HTMLElement>(".mp-library-panel")!;
  const move = (value: number) => {
    const next = cut(value);
    if (next === top) return;
    top = next;
    setTimeout(() => panel.dispatchEvent(new Event("scroll")), 0);
  };
  Object.defineProperty(panel, "scrollTop", { configurable: true, get: () => cut(top), set: move });
  // A page that gets shorter moves the panel as well.
  const shorter = new MutationObserver(() => move(top));
  shorter.observe(panel, { subtree: true, childList: true, attributes: true });
  const rects = vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const box = (y: number, height: number) => ({ x: 0, y, top: y, bottom: y + height, left: 0, right: 100, width: 100, height, toJSON: () => ({}) });
    if (this === wall()) return box(-panel.scrollTop, 0);
    if (this.parentElement === wall() && this.matches("[data-work-id]")) {
      const row = Math.floor([...this.parentElement!.children].indexOf(this) / COLUMNS);
      return box(padding("paddingTop") + row * (CARD + GAP) - panel.scrollTop, CARD);
    }
    return box(0, 0);
  });
  onTestFinished(() => { shorter.disconnect(); rects.mockRestore(); style.remove(); });
  return panel;
}

const card = () => document.querySelector<HTMLElement>(`.mp-work-poster-wall [data-work-id="${WANTED}"]`);
/** Several steps: each answer has to be painted before the wall asks for the next page. */
const settle = async () => { for (let step = 0; step < 12; step += 1) await act(async () => { await vi.advanceTimersByTimeAsync(10); }); };

beforeEach(() => { localStorage.clear(); vi.useFakeTimers(); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

const back = () => { fireEvent.keyDown(document.body, { key: "Escape" }); };
const ways = [
  ["the crumb 影库", [() => { fireEvent.click(within(screen.getByRole("navigation", { name: "面包屑" })).getByRole("button", { name: "影库" })); }]],
  ["返回 twice", [back, back]],
] as const;

it.each(ways)("F2 a work of the third page is back at its place with the focus after its actor and %s", async (_name, steps) => {
  mountLibrary(works, {
    entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲")] : [], nextCursor: null, total: 1 }),
    workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", avatarEntryId: null }]),
    worksPage: async ({ filter, cursor, limit }) => {
      const list = filter.actorIds.length ? works.slice(0, 2) : works;
      const start = Number(cursor ?? 0);
      const next = start + limit;
      // A later page takes longer than a frame, so the scroll event of the panel comes before it.
      if (cursor) await new Promise((resolve) => { setTimeout(resolve, 25); });
      return { works: list.slice(start, next), nextCursor: next < list.length ? String(next) : null, total: cursor ? null : list.length };
    },
  });
  await settle();
  const panel = fakeLayout();
  for (let page = 0; page < 3; page += 1) {
    panel.scrollTop = Number.MAX_SAFE_INTEGER;
    await settle();
  }
  expect(card()).not.toBeNull();
  const place = card()!.getBoundingClientRect().top;

  fireEvent.doubleClick(card()!.querySelector(".mp-work-poster-title")!);
  await settle();
  expect(document.querySelector(".mp-work-heading")).not.toBeNull();
  fireEvent.click(document.querySelector(".mp-lib-person")!);
  await settle();
  expect(document.querySelector(".mp-lib-entity-header")).not.toBeNull();
  for (const step of steps) {
    step();
    await settle();
  }

  expect(card()?.getBoundingClientRect().top).toBe(place);
  expect(document.activeElement).toBe(card());
});

it("F2 the rows never stand at another place first: the position is there before the frame is painted", () => {
  const beforePaint: number[] = [];
  const entries = works.slice(0, 96).map(libraryWorkEntry);
  function Host({ rows }: { rows: typeof entries }) {
    // Runs after the layout effects of the wall and before the browser paints.
    useLayoutEffect(() => { beforePaint.push(document.querySelector(".mp-library-panel")!.scrollTop); });
    return <main className="mp-library-panel">
      <PosterWall labels={zhCN.shell.works.posterWall} entries={rows} summaries={{}} thumbnailUrls={new Map()} selectedIds={[]}
        scrollSelector=".mp-library-panel" onVisible={vi.fn()} onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()}
        {...(rows.length > 0 ? { restoreAnchor: { folderId: "w60", offsetPx: 100 } } : {})} />
    </main>;
  }
  const { rerender } = render(<Host rows={[]} />);
  fakeLayout();
  beforePaint.length = 0;
  rerender(<Host rows={entries} />);
  // w60 stands in the fifteenth row.
  expect(beforePaint[0]).toBe(14 * (CARD + GAP) - 100);
});
