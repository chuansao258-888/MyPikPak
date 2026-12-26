// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { KeepAliveActiveContext } from "../../src/components";
import { useBlankClickClear } from "../../src/components/useBlankClickClear";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import type { PreviewRow, ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import type { ScrapeOutcome } from "../../src/domain/library";

const MATCHED: ScrapeOutcome = { kind: "matched", value: { candidateId: "one", title: "候选", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: [] } };
const FAILED: ScrapeOutcome = { kind: "failed", value: "network_failed" };
const NOT_FOUND: ScrapeOutcome = { kind: "not_found" };

afterEach(cleanup);

function jobOf(outcomes: ReadonlyArray<ScrapeOutcome | undefined>): ScrapeJob {
  const rows: PreviewRow[] = outcomes.map((outcome, index) => ({
    work: { folderId: `w${index}`, rootId: "root", state: "unscraped", visible: true, code: `ABP-${index}`, manualCode: null, title: `作品 ${index}`, releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0 },
    attempt: 1, outcome, checked: outcome?.kind === "matched",
  }));
  const eligible = (row: PreviewRow) => row.outcome?.kind === "matched";
  return {
    rows, shown: rows, shownCount: { done: rows.length, total: rows.length }, single: null, ops: [], works: [], busy: false, error: "", overwrite: false, withSubtitles: true, eligible,
    selected: rows.filter(eligible), lookup: { done: rows.length, total: rows.length },
    retryPreview: vi.fn(async () => undefined), closePanel: vi.fn(), check: vi.fn(),
  } as unknown as ScrapeJob;
}

function openPanel(outcomes: ReadonlyArray<ScrapeOutcome | undefined>) {
  const job = jobOf(outcomes);
  const view = render(<main data-testid="page"><ScrapePanel job={job} /></main>);
  const panel = screen.getByRole("complementary", { name: "刮削预览" });
  const rows = [...panel.querySelectorAll<HTMLElement>(".mp-scrape-row")];
  return { job, view, panel, rows };
}
const labels = (scope: HTMLElement) => within(scope).queryAllByRole("button").map((button) => button.textContent);

describe("UI-77 scrape panel", () => {
  it("ui77_one_failure_has_its_own_retry_and_only_close_in_the_footer", () => {
    const { job, panel, rows } = openPanel([FAILED]);
    expect(within(panel).queryAllByRole("checkbox")).toEqual([]);
    expect(within(panel).queryByRole("button", { name: "全部重试" })).toBeNull();
    expect(panel.querySelector("footer")).toHaveTextContent(/^关闭$/);
    // Status and reason are one line under the title; 重试 is not part of the text column.
    expect(rows[0]!.querySelector(".mp-scrape-status")).toHaveTextContent("失败网络连接失败");
    expect(rows[0]!.querySelector(".mp-scrape-body button")).toBeNull();
    fireEvent.click(within(rows[0]!).getByRole("button", { name: "重试" }));
    expect(job.retryPreview).toHaveBeenCalledWith(["w0"]);
  });

  it("ui77_retry_all_from_two_failures_on_and_the_footer_of_a_mixed_list", () => {
    const { job, panel, rows } = openPanel([FAILED, MATCHED, FAILED, MATCHED, FAILED]);
    expect(rows.map((row) => within(row).queryAllByRole("checkbox").length)).toEqual([0, 1, 0, 1, 0]);
    expect(within(panel).getByRole("checkbox", { name: "全选" })).toBeChecked();
    expect(panel.querySelector(".mp-scrape-retry-all")).toHaveTextContent("3 部失败全部重试");
    fireEvent.click(within(panel).getByRole("button", { name: "全部重试" }));
    expect(job.retryPreview).toHaveBeenCalledWith(["w0", "w2", "w4"]);
    expect(within(panel.querySelector<HTMLElement>(".mp-scrape-options")!).getAllByRole("checkbox")).toHaveLength(2);
    const actions = panel.querySelector<HTMLElement>(".mp-scrape-actions")!;
    expect(actions).toHaveTextContent(/^已选 2 部/);
    expect(labels(actions)).toEqual(["取消", "写入云盘"]);
  });

  it("ui77_a_work_that_was_not_found_is_named_and_can_be_asked_again", () => {
    const { panel, rows } = openPanel([NOT_FOUND, FAILED, MATCHED]);
    expect(panel.querySelector(".mp-scrape-retry-all")).toHaveTextContent("2 部失败或未找到");
    expect(labels(rows[0]!)).toEqual(["重试"]);
    expect(labels(rows[2]!)).toEqual([]);
  });

  it("ui77_a_running_look_up_offers_no_select_all_before_a_row_can_be_chosen", () => {
    const { panel, rows } = openPanel([undefined, FAILED]);
    expect(within(panel).queryByRole("checkbox", { name: "全选" })).toBeNull();
    expect(within(rows[0]!).getByRole("checkbox")).toBeDisabled();
    expect(within(panel).getByRole("button", { name: "写入云盘" })).toBeDisabled();
  });

  it("ui77_the_panel_stands_on_the_page_level_and_leaves_with_its_page", () => {
    const job = jobOf([MATCHED, FAILED]);
    const at = (active: boolean) => <KeepAliveActiveContext.Provider value={active}><main data-testid="page"><ScrapePanel job={job} /></main></KeepAliveActiveContext.Provider>;
    const view = render(at(true));
    const dock = document.querySelector<HTMLElement>(".mp-scrape-dock")!;
    expect(dock.parentElement).toBe(document.body);
    const panel = screen.getByRole("complementary", { name: "刮削预览" });
    expect(panel).toHaveFocus();
    const scroll = panel.querySelector<HTMLElement>(".mp-scrape-scroll")!;
    scroll.scrollTop = 90;
    fireEvent.scroll(scroll);
    view.rerender(at(false));
    expect(document.querySelector(".mp-scrape-dock")).toBeNull();
    view.rerender(at(true));
    expect(document.querySelector<HTMLElement>(".mp-scrape-scroll")!.scrollTop).toBe(90);
    fireEvent.click(document.querySelector(".mp-overlay-scrim--clear")!);
    fireEvent.keyDown(screen.getByRole("complementary", { name: "刮削预览" }), { key: "Escape" });
    expect(job.closePanel).toHaveBeenCalledTimes(2);
  });

  it("ui82_esc_closes_the_panel_from_outside_and_a_layer_above_comes_first", () => {
    const { job, panel } = openPanel([MATCHED, FAILED]);
    panel.blur();
    expect(document.body).toHaveFocus();
    const above = document.body.appendChild(document.createElement("div"));
    for (const role of ["menu", "dialog"]) {
      above.setAttribute("role", role);
      fireEvent.keyDown(document.body, { key: "Escape" });
    }
    expect(job.closePanel).not.toHaveBeenCalled();
    above.remove();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(job.closePanel).toHaveBeenCalledTimes(1);
  });

  it("ui84_the_first_esc_closes_the_panel_and_the_selection_behind_it_stays", () => {
    const clear = vi.fn();
    const Wall = () => {
      const ref = useRef<HTMLDivElement>(null);
      const onKeyDown = useBlankClickClear(ref, clear, true);
      return <div ref={ref} onKeyDown={onKeyDown} data-testid="wall"><button>作品</button></div>;
    };
    const wall = render(<Wall />);
    vi.spyOn(screen.getByTestId("wall"), "getClientRects").mockReturnValue([new DOMRect(0, 0, 20, 20)] as unknown as DOMRectList);
    const { job, view, panel } = openPanel([MATCHED, FAILED]);
    panel.blur();
    fireEvent.keyDown(document.body, { key: "Escape" });
    fireEvent.keyDown(screen.getByRole("button", { name: "作品" }), { key: "Escape" });
    expect(clear).not.toHaveBeenCalled();
    expect(job.closePanel).toHaveBeenCalledTimes(2);
    view.unmount();
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(clear, "without the panel Esc is for the selection").toHaveBeenCalledTimes(1);
    wall.unmount();
  });

  it("ui84_a_list_below_the_visible_area_counts_all_its_rows_as_more", async () => {
    let listTop = 0;
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(function (this: HTMLElement) {
      return this.classList.contains("mp-scrape-scroll") ? 300 : 0;
    });
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      return this.tagName === "UL" ? new DOMRect(0, listTop, 400, 300) : new DOMRect(0, 0, 400, this.tagName === "LI" ? 100 : 300);
    });
    try {
      const { panel } = openPanel([MATCHED, FAILED, MATCHED]);
      const more = () => panel.querySelector(".mp-scrape-more")?.textContent ?? "";
      const scroll = panel.querySelector(".mp-scrape-scroll")!;
      listTop = 320;
      fireEvent.scroll(scroll);
      expect(more(), "a tall card fills the panel").toMatch(/3/);
      expect(panel.querySelectorAll(".mp-scrape-row")).toHaveLength(3);
      listTop = 0;
      fireEvent.scroll(scroll);
      await waitFor(() => expect(more()).not.toMatch(/3/));
    } finally {
      vi.restoreAllMocks();
    }
  });
});
