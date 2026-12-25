// @vitest-environment jsdom
import fs from "node:fs";
import path from "node:path";
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, ScrapeCandidate, ScrapeProgress } from "../../src/domain/library";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import { useScrapeJob } from "../../src/features/library/hooks/useScrapeJob";

afterEach(cleanup);

const CANDIDATE: ScrapeCandidate = {
  candidateId: "one", title: "示例作品", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: [],
};

function work(index: number): LibraryWork {
  return {
    folderId: `lib-work-${index}`, rootId: "root", state: "unscraped", visible: true,
    code: `ABP-${100 + index}`, manualCode: null, title: `影库示例作品 ${index}`,
    releaseDate: null, discoveredAtMs: index, hasSubtitle: false, subtitleCount: 0,
  };
}

function makePort(cover: ScrapeCandidate["cover"]): LibraryPort {
  const emitters: { progress?: (event: ScrapeProgress) => void } = {};
  return {
    onScrapeProgress: async (handler: (event: ScrapeProgress) => void) => {
      emitters.progress = handler;
      return () => { delete emitters.progress; };
    },
    onWriteProgress: async () => () => undefined,
    writeOpsList: vi.fn(async () => []),
    scrapePreview: vi.fn(async ({ expectedSessionId, folderIds }: { expectedSessionId: string; folderIds: string[] }) => {
      setTimeout(() => {
        for (const folderId of folderIds) {
          emitters.progress?.({ sessionId: expectedSessionId, jobId: "1", folderId, outcome: { kind: "matched", value: { ...CANDIDATE, cover } } });
        }
      }, 0);
      return { jobId: "1" };
    }),
    scrapeChoose: vi.fn(async () => {}),
    scrapeCancel: vi.fn(async () => {}),
    scrapeCommit: vi.fn(async () => ({ opIds: [] })),
    writeRetry: vi.fn(async () => {}),
    writeDiscard: vi.fn(async () => {}),
  } as unknown as LibraryPort;
}

function Harness({ port, works }: { port: LibraryPort; works: LibraryWork[] }) {
  const job = useScrapeJob(port, "session", () => Promise.resolve(), works);
  return <>
    <button type="button" onClick={() => void job.startPreview(works)}>start</button>
    {job.open && <ScrapePanel job={job} />}
  </>;
}

async function openPanel(cover: ScrapeCandidate["cover"]) {
  const works = [work(1)];
  render(<Harness port={makePort(cover)} works={works} />);
  fireEvent.click(screen.getByText("start"));
  const panel = await screen.findByRole("complementary", { name: "刮削预览" });
  return { panel };
}

describe("LC-45 JavDB cover label in the preview", () => {
  it("shows 匹配 and the source label 「JavDB 封面」 for a clean JavDB cover", async () => {
    const { panel } = await openPanel("jav_db_clean");
    await waitFor(() => expect(panel.querySelector(".mp-scrape-badge")).not.toBeNull());
    const status = panel.querySelector('.mp-scrape-badge[data-status="matched"]');
    expect(status).toHaveTextContent("匹配");
    const source = panel.querySelector('[data-cover-source="jav_db_clean"]');
    expect(source).not.toBeNull();
    expect(source).toHaveTextContent("JavDB 封面");
    // U14: the label is the badge with a status of its own, not a second badge geometry.
    expect(source).toHaveClass("mp-scrape-badge");
    expect(source).toHaveAttribute("data-status", "source");
    expect(fs.readFileSync(path.resolve(import.meta.dirname, "../../src/features/library/library.css"), "utf8")).not.toContain("mp-scrape-cover-source");
    expect(panel.querySelector('.mp-scrape-badge[data-status="no-cover"]')).toBeNull();
  });

  it("keeps other cover sources unlabelled", async () => {
    const { panel } = await openPanel("dmm_official_hd");
    await waitFor(() => expect(panel.querySelector(".mp-scrape-badge")).not.toBeNull());
    expect(panel.textContent).not.toContain("JavDB 封面");
    expect(panel.querySelector("[data-cover-source]")).toBeNull();
  });
});
