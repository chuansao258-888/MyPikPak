// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { createSyntheticLibrary } from "../../preview/scenarios/library";
import { ScrapeList, useScrapeJob } from "./support/scrapeJob";
import { IncompleteWrites, ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import type { ScrapeProgress } from "../../src/domain/library";

afterEach(cleanup);

async function mount(count = 5) {
  const port = createSyntheticLibrary(() => "account");
  const input = { expectedSessionId: "session" };
  await port.rootsImport({ ...input, contentKind: "jav", folderIds: ["lib-root-a", "lib-root-b"] });
  const { works: all } = await port.worksPage({
    ...input, sort: "added", limit: 40, filter: { query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, labelId: null, studioId: null, state: null, subtitle: null },
  });
  const works = all.filter((work) => work.code && work.folderId !== "lib-work-40").slice(0, count);
  const commit = vi.spyOn(port, "scrapeCommit");
  const choose = vi.spyOn(port, "scrapeChoose");
  const cancel = vi.spyOn(port, "scrapeCancel");
  const retry = vi.spyOn(port, "writeRetry");
  const discard = vi.spyOn(port, "writeDiscard");
  const subscribe = vi.spyOn(port, "onScrapeProgress");
  function Panel() {
    const job = useScrapeJob(port, "session", () => Promise.resolve());
    return <>
      <button onClick={() => void job.startPreview(works)}>start</button>
      {job.single ? <ScrapePanel job={job} folderId={job.single} /> : <ScrapeList job={job} />}
      {job.unfinished.map((op) => <IncompleteWrites key={op.opId} job={job} folderId={op.folderId} />)}
    </>;
  }
  render(<Panel />);
  fireEvent.click(screen.getByText("start"));
  await screen.findByText("匹配");
  return { commit, choose, cancel, retry, discard, works, emit: subscribe.mock.calls[0]![0] };
}

it("lib_b08_panel_states", async () => {
  await mount();
  await screen.findByText("无封面");
  for (const label of ["待选", "未找到匹配", "失败"]) expect(screen.getByText(label)).toBeTruthy();
  expect((screen.getByLabelText("覆盖已有封面（旧图移到回收站）") as HTMLInputElement).checked).toBe(false);
});

it("lib_b21_panel_shows_only_additions", async () => {
  await mount(1);
  expect(screen.getByText("+3 个标签，+1 位演员，+封面")).toBeTruthy();
  expect(screen.queryByText(/通常版/)).toBeNull();
});

it("lc84_ambiguous_cannot_commit_until_chosen", async () => {
  const { commit, choose, works } = await mount(2);
  const select = await screen.findByRole("button", { name: "选择作品" });
  expect(screen.queryByRole("combobox")).toBeNull();
  const checkbox = select.closest("li")!.querySelector("input")!;
  expect(checkbox.disabled).toBe(true);
  // The other work is matched and ticked; without it only this one is left to write.
  fireEvent.click(screen.getAllByRole("listitem")[0]!.querySelector("input")!);
  const write = screen.getByRole("button", { name: "写入云盘" }) as HTMLButtonElement;
  expect(write.disabled).toBe(true);
  fireEvent.click(select);
  fireEvent.click(await screen.findByRole("radio", { name: /特别版/ }));
  fireEvent.click(screen.getByRole("button", { name: "用这部" }));
  await waitFor(() => expect(choose).toHaveBeenCalledWith(expect.objectContaining({ folderId: works[1]!.folderId, candidateId: "two" })));
  await waitFor(() => expect(write.disabled).toBe(false));
  fireEvent.click(write);
  await waitFor(() => expect(commit).toHaveBeenCalledWith(expect.objectContaining({
    folderIds: [works[1]!.folderId], overwriteCover: false,
  })));
});

it("lib_b33_close_panel_does_not_cancel_the_lookup", async () => {
  // LIB-B33 replaces the old cancel-stops-preview: closing the panel keeps the service job alive.
  const { cancel } = await mount(1);
  fireEvent.click(screen.getByText("取消"));
  expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull();
  await act(async () => { await Promise.resolve(); });
  expect(cancel).not.toHaveBeenCalled();
});

it("session-mismatch-drops-events", async () => {
  const { emit, works } = await mount(1);
  const event: ScrapeProgress = { sessionId: "session", jobId: "1", folderId: works[0]!.folderId, outcome: { kind: "not_found" } };
  act(() => {
    emit({ ...event, sessionId: "stale" });
    emit({ ...event, jobId: "other" });
  });
  expect(screen.queryByText("未找到匹配")).toBeNull();
  expect(screen.getByText("匹配")).toBeTruthy();
});

it.each(["重试", "放弃"])("incomplete-write-retry-and-discard %s", async (action) => {
  // LIB-B76: the look-up of one work lists only its own writes; this one belongs to another work.
  const { retry, discard } = await mount(3);
  expect(screen.getByText(/云盘空间不足/)).toBeTruthy();
  // A look-up without a match has a 重试 of its own as soon as it is answered.
  fireEvent.click(within(screen.getByTestId("incomplete-writes")).getByText(action));
  await waitFor(() => expect(screen.queryByText("写入未完成")).toBeNull());
  expect(action === "重试" ? retry : discard).toHaveBeenCalledWith({ expectedSessionId: "session", opId: "unfinished" });
});
