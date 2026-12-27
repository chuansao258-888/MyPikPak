// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { useRef } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { KeepAliveActiveContext } from "../../src/components";
import { useBlankClickClear } from "../../src/components/useBlankClickClear";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import type { PreviewRow, ScrapeJob, WriteEntry } from "../../src/features/library/scrapeJob";
import type { ScrapeOutcome } from "../../src/domain/library";

const MATCHED: ScrapeOutcome = { kind: "matched", value: { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "候选", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: [] } };
const FAILED: ScrapeOutcome = { kind: "failed", value: "network_failed" };
const NOT_FOUND: ScrapeOutcome = { kind: "not_found" };

afterEach(cleanup);

/** The first work is the one of the panel; the others wait in the same look-up. */
function jobOf(outcomes: ReadonlyArray<ScrapeOutcome | undefined>): ScrapeJob {
  const rows: PreviewRow[] = outcomes.map((outcome, index) => ({
    work: { folderId: `w${index}`, rootId: "root", state: "unscraped", visible: true, code: `ABP-${index}`, manualCode: null, title: `作品 ${index}`, releaseDate: null, discoveredAtMs: 0, hasSubtitle: false, subtitleCount: 0 },
    attempt: 1, outcome, checked: outcome?.kind === "matched",
  }));
  const eligible = (row: PreviewRow) => row.outcome?.kind === "matched" && !row.step;
  return {
    rows, writes: new Map(), unfinished: [], busy: false, error: "", overwrite: false, withSubtitles: true, eligible,
    retryPreview: vi.fn(async () => undefined), commitWorks: vi.fn(async () => undefined), closePanel: vi.fn(), check: vi.fn(),
  } as unknown as ScrapeJob;
}

function openPanel(outcomes: ReadonlyArray<ScrapeOutcome | undefined>, part: Partial<ScrapeJob> = {}) {
  const job = { ...jobOf(outcomes), ...part };
  const view = render(<main data-testid="page"><ScrapePanel job={job} folderId="w0" /></main>);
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

  it("ui77_a_match_has_a_check_box_and_the_footer_writes_this_work_alone", () => {
    const { job, panel, rows } = openPanel([MATCHED, FAILED, MATCHED]);
    expect(rows).toHaveLength(1);
    expect(within(rows[0]!).queryAllByRole("checkbox")).toHaveLength(1);
    expect(within(panel).queryByRole("checkbox", { name: "全选" })).toBeNull();
    expect(within(panel).queryByRole("button", { name: "全部重试" })).toBeNull();
    expect(within(panel.querySelector<HTMLElement>(".mp-scrape-options")!).getAllByRole("checkbox")).toHaveLength(2);
    const actions = panel.querySelector<HTMLElement>(".mp-scrape-actions")!;
    expect(actions).toHaveTextContent(/^已选 1 部/);
    expect(labels(actions)).toEqual(["取消", "写入云盘"]);
    fireEvent.click(within(actions).getByRole("button", { name: "写入云盘" }));
    expect(job.commitWorks).toHaveBeenCalledWith(["w0"]);
  });

  it("ui77_a_work_that_was_not_found_can_be_asked_again", () => {
    const { panel, rows } = openPanel([NOT_FOUND, FAILED, MATCHED]);
    expect(panel.querySelector("header [role=status]")).toHaveTextContent("1 / 1");
    expect(labels(rows[0]!)).toEqual(["重试"]);
    expect(panel.querySelector("footer")).toHaveTextContent(/^关闭$/);
  });

  it("sct_d5_the_panel_stays_with_its_work_when_the_row_is_gone_or_is_being_written", () => {
    const [own] = jobOf([MATCHED]).rows;
    const entry: WriteEntry = { row: own!, state: "writing" };
    const { panel, rows, view } = openPanel([], { writes: new Map([["w0", entry]]) });
    expect(rows).toHaveLength(1);
    expect(rows[0]!.querySelector(".mp-scrape-badge")).toHaveTextContent("整理中");
    expect(within(panel).getByRole("button", { name: "写入云盘" })).toBeDisabled();
    view.unmount();
    const other = { ...own!, work: { ...own!.work, folderId: "other" } };
    const empty = openPanel([], { rows: [other] });
    expect(empty.rows).toHaveLength(0);
    expect(empty.panel.querySelector("footer")).toHaveTextContent(/^关闭$/);
  });

  it("ui77_a_running_look_up_offers_nothing_to_write", () => {
    const { panel, rows } = openPanel([undefined, FAILED]);
    expect(panel.querySelector("header [role=status]")).toHaveTextContent("0 / 1");
    expect(within(rows[0]!).getByRole("checkbox")).toBeDisabled();
    expect(within(panel).getByRole("button", { name: "写入云盘" })).toBeDisabled();
  });

  it("ui77_the_panel_stands_on_the_page_level_and_leaves_with_its_page", () => {
    const job = jobOf([MATCHED, FAILED]);
    const at = (active: boolean) => <KeepAliveActiveContext.Provider value={active}><main data-testid="page"><ScrapePanel job={job} folderId="w0" /></main></KeepAliveActiveContext.Provider>;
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
});
