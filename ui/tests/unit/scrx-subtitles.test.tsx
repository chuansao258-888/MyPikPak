// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createSyntheticLibrary } from "../../preview/scenarios/library";
import { useScrapeSubtitles } from "../../src/features/library/scrapeJob";
import { useScrapeJob } from "./support/scrapeJob";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

const EMPTY_FILTER = {
  query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null,
  state: null, subtitle: null,
};

async function codedWorks(count: number) {
  const port = createSyntheticLibrary(() => "account");
  await port.rootsImport({ expectedSessionId: "session", contentKind: "jav", folderIds: ["lib-root-a", "lib-root-b"] });
  const page = await port.worksPage({
    expectedSessionId: "session", sort: "added", limit: 40, filter: EMPTY_FILTER,
  });
  const works = page.works.filter((work) => work.code && work.folderId !== "lib-work-40").slice(0, count);
  return { port, works };
}

// SCRX R13/R14: the panel checkbox defaults to checked, is remembered, and its
// value rides on the commit call.
it("scrx_checkbox_persists_and_sends_flag", async () => {
  const { port, works } = await codedWorks(1);
  const commit = vi.spyOn(port, "scrapeCommit");
  function Panel() {
    const subtitles = useScrapeSubtitles("account");
    const job = useScrapeJob(port, "session", () => Promise.resolve(), [], subtitles);
    return <>
      <button onClick={() => void job.startPreview(works)}>start</button>
      {job.single && <ScrapePanel job={job} folderId={job.single} />}
      <span data-testid="flag">{String(job.withSubtitles)}</span>
    </>;
  }
  render(<Panel />);
  fireEvent.click(screen.getByText("start"));
  await screen.findByText("匹配");

  const box = screen.getByLabelText("同时下载字幕") as HTMLInputElement;
  expect(box.checked).toBe(true);
  // The host runs from the start of the app: nothing is stored before the user chooses.
  expect(Object.keys(localStorage).filter((key) => key.endsWith(":scrape-subtitles"))).toEqual([]);
  // Matched rows are checked automatically; just turn the checkbox off.
  fireEvent.click(box);
  await waitFor(() => expect(screen.getByTestId("flag").textContent).toBe("false"));
  expect(
    Object.entries(localStorage).some(([key, value]) => key.endsWith(":scrape-subtitles") && value === "0"),
  ).toBe(true);

  fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
  await waitFor(() => expect(commit).toHaveBeenCalled());
  expect(commit.mock.calls[0]![0]).toMatchObject({ withSubtitles: false });
});

// SCRX R15: the 「查找字幕」 menu handler queues the selected works.
it("scrx_find_subtitle_menu_enqueues", async () => {
  const port = createSyntheticLibrary(() => "account");
  const enqueue = vi.spyOn(port, "subtitleEnqueue");
  function Menu() {
    const job = useScrapeJob(port, "session", () => Promise.resolve(), []);
    return <button onClick={() => void job.findSubtitle(["lib-work-01", "lib-work-02"])}>查找字幕</button>;
  }
  render(<Menu />);
  fireEvent.click(screen.getByText("查找字幕"));
  await waitFor(() =>
    expect(enqueue).toHaveBeenCalledWith({
      expectedSessionId: "session",
      folderIds: ["lib-work-01", "lib-work-02"],
    }),
  );
});
