// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { Select } from "../../src/components/Select";
import { candidateFacts } from "../../src/features/library/components/CandidateDialog";
import type { ScrapeCandidate } from "../../src/domain/library";

afterEach(cleanup);
const candidate: ScrapeCandidate = { candidateId: "1", title: "示例", maker: "厂商", releaseDate: "2024-03-15", runtimeMin: 121, performers: ["甲", "乙"], cover: "no_official_cover", tags: 0, actors: 0, directors: 0, fields: [] };
it("lc84_facts_all_some_none", () => {
  expect(candidateFacts(candidate)).toBe("厂商 · 2024/03/15 · 121 分钟 · 甲、乙");
  expect(candidateFacts({ ...candidate, maker: "", runtimeMin: null, performers: [] })).toBe("2024/03/15");
  expect(candidateFacts({ ...candidate, maker: "", releaseDate: "", runtimeMin: null, performers: [] })).toBe("");
});
it("lc84_select_title_contains_whole_name", () => {
  const name = "很长的示例名称".repeat(20);
  render(<Select id="choice" value="a" onChange={vi.fn()}><option value="a">{name}</option></Select>);
  fireEvent.click(screen.getByRole("combobox"));
  expect(screen.getByRole("option").querySelector("[title]")?.getAttribute("title")).toBe(name);
});
