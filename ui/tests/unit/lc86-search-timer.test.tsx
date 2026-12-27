// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { FacetBar } from "../../src/features/library/components/FacetBar";
import { EMPTY_LIBRARY_FILTER } from "../../src/features/library/hooks/useWorkRoute";
import { zhCN } from "../../src/locales/zh-CN";

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { cleanup(); vi.useRealTimers(); });

it("lc86_r1_a_render_of_the_page_does_not_start_the_search_timer_again", () => {
  const sent: string[] = [];
  // The page hands over new objects with every render, as it does while a scrape runs.
  const bar = () => <FacetBar filter={{ ...EMPTY_LIBRARY_FILTER }} facets={{}} sort="added" onSort={() => undefined}
    total={null} unscraped={null} failed={null} subtitled={null} onChange={(filter) => sent.push(filter.query)} />;
  const { rerender } = render(bar());
  fireEvent.change(screen.getByRole("textbox", { name: zhCN.library.workSearch }), { target: { value: "示例" } });
  act(() => { vi.advanceTimersByTime(100); });
  rerender(bar());
  expect(sent).toEqual([]);
  act(() => { vi.advanceTimersByTime(60); });
  expect(sent).toEqual(["示例"]);
});
