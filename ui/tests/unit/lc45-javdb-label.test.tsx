// @vitest-environment jsdom
import fs from "node:fs";
import path from "node:path";
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, ScrapeCandidate, ScrapeProgress } from "../../src/domain/library";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import { useScrapeJob } from "./support/scrapeJob";

afterEach(cleanup);

const CANDIDATE: ScrapeCandidate = {
  candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例作品", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: [],
};

function work(index: number): LibraryWork {
  return {
    folderId: `lib-work-${index}`, rootId: "root", state: "unscraped", visible: true,
    code: `ABP-${100 + index}`, manualCode: null, title: `影库示例作品 ${index}`,
    releaseDate: null, discoveredAtMs: index, hasSubtitle: false, subtitleCount: 0,
  };
}

function makePort(cover: ScrapeCandidate["cover"], fields: ScrapeCandidate["fields"] = ["cover"]): LibraryPort {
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
          emitters.progress?.({ sessionId: expectedSessionId, jobId: "1", folderId, outcome: { kind: "matched", value: { ...CANDIDATE, cover, fields } } });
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
    {job.single && <ScrapePanel job={job} folderId={job.single} />}
  </>;
}

async function openPanel(cover: ScrapeCandidate["cover"], fields?: ScrapeCandidate["fields"]) {
  const works = [work(1)];
  render(<Harness port={makePort(cover, fields)} works={works} />);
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

  it("cov2_e names the marked JavDB cover beside 匹配", async () => {
    const { panel } = await openPanel("jav_db_marked");
    await waitFor(() => expect(panel.querySelector('[data-cover-source="jav_db_marked"]')).not.toBeNull());
    expect(panel.querySelector('[data-cover-source="jav_db_marked"]')).toHaveTextContent("JavDB 封面 · 带水印");
    expect(panel.querySelector('.mp-scrape-badge[data-status="matched"]')).toHaveTextContent("匹配");
    expect(panel.querySelector(".mp-scrape-reason")).toBeNull();
  });

  it("cov2_e names no JavDB source for a picture that is not written", async () => {
    const { panel } = await openPanel("jav_db_clean", []);
    await waitFor(() => expect(panel.querySelector('.mp-scrape-badge[data-status="matched"]')).not.toBeNull());
    expect(panel.querySelector("[data-cover-source]")).toBeNull();
    // 覆盖已有封面 writes the clean picture, so it is named then.
    fireEvent.click(screen.getByRole("checkbox", { name: "覆盖已有封面（旧图移到回收站）" }));
    expect(panel.querySelector('[data-cover-source="jav_db_clean"]')).toHaveTextContent("JavDB 封面");
  });

  it("cov2_e does not promise the marked cover through 覆盖已有封面", async () => {
    const { panel } = await openPanel("jav_db_marked", []);
    await waitFor(() => expect(panel.querySelector(".mp-scrape-row small")).not.toBeNull());
    fireEvent.click(screen.getByRole("checkbox", { name: "覆盖已有封面（旧图移到回收站）" }));
    expect(panel.querySelector(".mp-scrape-row small")).not.toHaveTextContent("封面");
    expect(panel.querySelector("[data-cover-source]")).toBeNull();
  });

  it.each([
    ["no_official_cover", "无封面", "没有找到可用的封面"],
    ["cover_unreachable", "封面暂时取不到", "稍后重新刮削可以再试"],
  ] as const)("cov2_f shows %s as a warning with its reason", async (cover, badge, why) => {
    const { panel } = await openPanel(cover, []);
    await waitFor(() => expect(panel.querySelector('.mp-scrape-badge[data-status="no-cover"]')).not.toBeNull());
    const status = panel.querySelector('.mp-scrape-badge[data-status="no-cover"]')!;
    expect(status).toHaveTextContent(badge);
    expect(status.querySelector("svg")).not.toBeNull();
    expect(panel.querySelector(".mp-scrape-reason")).toHaveTextContent(why);
    expect(panel.querySelector("[data-cover-source]")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox", { name: "覆盖已有封面（旧图移到回收站）" }));
    expect(panel.querySelector(".mp-scrape-row small")).not.toHaveTextContent("封面");
  });

  it("keeps other cover sources unlabelled", async () => {
    const { panel } = await openPanel("dmm_official_hd");
    await waitFor(() => expect(panel.querySelector(".mp-scrape-badge")).not.toBeNull());
    expect(panel.textContent).not.toContain("JavDB 封面");
    expect(panel.querySelector("[data-cover-source]")).toBeNull();
  });
});
