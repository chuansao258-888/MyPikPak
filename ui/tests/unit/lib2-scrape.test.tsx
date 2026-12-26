// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeProgress, WriteProgress,
} from "../../src/domain/library";
import { useScrapeJob } from "./support/scrapeJob";
import { IncompleteWrites, ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import { ScrapeProgress as ScrapeProgressView } from "../../src/features/library/components/ScrapeProgress";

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

interface Harness {
  port: LibraryPort;
  emitWrite(event: WriteProgress): void;
  ops: LibraryWriteOp[];
}

function makePort(commit: (folderIds: string[]) => Promise<void> = async () => {}): Harness {
  const emitters: { progress?: (event: ScrapeProgress) => void; writes?: (event: WriteProgress) => void } = {};
  const ops: LibraryWriteOp[] = [];
  let sequence = 0;
  const port = {
    onScrapeProgress: async (handler: (event: ScrapeProgress) => void) => {
      emitters.progress = handler;
      return () => { delete emitters.progress; };
    },
    onWriteProgress: async (handler: (event: WriteProgress) => void) => {
      emitters.writes = handler;
      return () => { delete emitters.writes; };
    },
    writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
    scrapePreview: vi.fn(async ({ expectedSessionId, folderIds }: { expectedSessionId: string; folderIds: string[] }) => {
      const jobId = String(++sequence);
      setTimeout(() => {
        for (const folderId of folderIds) {
          emitters.progress?.({ sessionId: expectedSessionId, jobId, folderId, outcome: { kind: "matched", value: CANDIDATE } });
        }
      }, 0);
      return { jobId };
    }),
    scrapeChoose: vi.fn(async () => {}),
    scrapeCancel: vi.fn(async () => {}),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => {
      await commit(folderIds);
      return { opIds: folderIds.map((id) => `op-${id}`) };
    }),
    writeRetry: vi.fn(async () => {}),
    writeDiscard: vi.fn(async () => {}),
  } as unknown as LibraryPort;
  return { port, emitWrite: (event) => emitters.writes?.(event), ops };
}

function Harness({ port, works, other }: { port: LibraryPort; works: LibraryWork[]; other?: string }) {
  const job = useScrapeJob(port, "session", () => Promise.resolve(), works);
  return <>
    <button type="button" onClick={() => void job.startPreview(works)}>start</button>
    {job.open && <ScrapePanel job={job} />}
    <IncompleteWrites job={job} folderId="lib-work-1" />
    {other && <IncompleteWrites job={job} folderId={other} />}
    <ScrapeProgressView job={job} />
  </>;
}

async function previewAndSelect(works: LibraryWork[]) {
  fireEvent.click(screen.getByText("start"));
  await waitFor(() => expect(screen.getAllByText("匹配", { exact: true })).toHaveLength(works.length));
  // Matched previews are checked by default; the commit action is enabled.
  await waitFor(() => expect((screen.getByRole("button", { name: "写入云盘" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: "写入云盘" }));
}

describe("LIB2-3 scrape progress entry", () => {
  it("lib2_3_progress_compact_viewport_uses_named_icon_button", async () => {
    // beta.4 screenshot review: <= 1120 px the 32 px header slot rendered an
    // empty square; the compact trigger is the shared icon button with a name.
    const original = window.matchMedia;
    window.matchMedia = ((query: string) => ({
      matches: query.includes("max-width: 1120px"), media: query, onchange: null,
      addEventListener: () => {}, removeEventListener: () => {}, addListener: () => {}, removeListener: () => {}, dispatchEvent: () => false,
    })) as unknown as typeof window.matchMedia;
    try {
      const works = [work(1), work(2)];
      const harness = makePort();
      render(<Harness port={harness.port} works={works} />);
      await previewAndSelect(works);
      await waitFor(() => expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull());
      act(() => {
        harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: null });
      });
      const trigger = await screen.findByRole("button", { name: /刮削中/ });
      expect(trigger).toHaveClass("mp-icon-button");
      expect(trigger.querySelector("svg")).not.toBeNull();
      fireEvent.click(trigger);
      expect(screen.getByRole("dialog", { name: "刮削进度" })).toBeInTheDocument();
    } finally {
      window.matchMedia = original;
    }
  });

  it("lib_b75_a_running_write_is_not_called_unfinished", async () => {
    const works = [work(1)];
    let finish = () => {};
    const harness = makePort(() => new Promise<void>((resolve) => { finish = resolve; }));
    render(<Harness port={harness.port} works={works} other="lib-work-2" />);
    await previewAndSelect(works);
    act(() => harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: null }));
    expect(await screen.findByRole("button", { name: /刮削中/ })).toBeInTheDocument();
    expect(screen.queryByTestId("incomplete-writes")).toBeNull();
    // An interrupted write of a work outside the batch stays listed, and is not being written.
    act(() => harness.emitWrite({ sessionId: "session", jobId: "0", folderId: "lib-work-2", opId: "op-w2", step: "upload", error: null }));
    expect(screen.getByTestId("incomplete-writes")).not.toHaveTextContent("正在写入");
    act(() => harness.emitWrite({ sessionId: "session", jobId: "0", folderId: "lib-work-2", opId: "op-w2", step: "done", error: null }));
    // A write that fails is still listed at once, with its reason.
    act(() => harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: "network_failed" }));
    expect(screen.getByTestId("incomplete-writes")).toHaveTextContent("网络连接失败");
    await act(async () => finish());
  });

  it("lib_b75_only_the_retried_write_says_that_it_is_being_written", async () => {
    const harness = makePort();
    harness.ops.push(
      { opId: "op-w1", folderId: "lib-work-1", step: "upload", error: null },
      { opId: "op-w2", folderId: "lib-work-2", step: "upload", error: null },
    );
    let finish = () => {};
    vi.mocked(harness.port.writeRetry).mockImplementation(() => new Promise<void>((resolve) => { finish = resolve; }));
    render(<Harness port={harness.port} works={[work(1), work(2)]} other="lib-work-2" />);
    await waitFor(() => expect(screen.getAllByTestId("incomplete-writes")).toHaveLength(2));
    const [first, second] = screen.getAllByTestId("incomplete-writes") as [HTMLElement, HTMLElement];

    fireEvent.click(within(first).getByRole("button", { name: /重试/ }));
    expect(first).toHaveTextContent("正在写入");
    expect(second).not.toHaveTextContent("正在写入");
    await act(async () => finish());
    expect(first).not.toHaveTextContent("正在写入");
  });

  it("lib2_3_progress_button_lists_ops", async () => {
    const works = [work(1), work(2)];
    const harness = makePort();
    render(<Harness port={harness.port} works={works} />);
    await previewAndSelect(works);
    await waitFor(() => expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull());

    // Post-commit write events own the ops table (R-LIB3): one work is writing,
    // the other failed and offers 重试 / 放弃. The core keeps the failed one in its list.
    harness.ops.push({ opId: "op-w2", folderId: "lib-work-2", step: "failed", error: "quota_exceeded" });
    act(() => {
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: null });
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-2", opId: "op-w2", step: "failed", error: "quota_exceeded" });
    });
    const button = await screen.findByRole("button", { name: "刮削中 1/2" });
    fireEvent.click(button);
    const panel = screen.getByRole("dialog", { name: "刮削进度" });
    expect(panel).toHaveTextContent("影库示例作品 1");
    expect(panel).toHaveTextContent("写回中");
    expect(panel).toHaveTextContent("影库示例作品 2");
    expect(panel).toHaveTextContent("失败");
    const row = panel.querySelector('li[data-state="failed"]')!;
    fireEvent.click(row.querySelector("button")!);
    await waitFor(() => expect(harness.port.writeRetry).toHaveBeenCalledWith({ expectedSessionId: "session", opId: "op-w2" }));
    expect(row.querySelectorAll("button")).toHaveLength(2);
  });

  it("lib2_3_post_commit_progress_event_moves_op", async () => {
    const works = [work(1), { ...work(2), title: null, code: null, folderName: "文件夹作品二" }];
    const harness = makePort();
    render(<Harness port={harness.port} works={works} />);
    await previewAndSelect(works);
    await waitFor(() => expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull());

    // The event arrives after scrapeCommit returned: work 1 is still writing,
    // work 2 is already terminal, so the op row shows 写回中 and the batch is 1/2.
    act(() => {
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: null });
    });
    fireEvent.click(await screen.findByRole("button", { name: "刮削中 1/2" }));
    let panel = screen.getByRole("dialog", { name: "刮削进度" });
    expect(panel.querySelector('li[data-state="writing"]')).toHaveTextContent("影库示例作品 1");
    expect(panel.querySelector('li[data-state="done"]')).toHaveTextContent("文件夹作品二");
    expect(panel).not.toHaveTextContent("lib-work-2");

    act(() => {
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "done", error: null });
    });
    // The post-commit event moved the last op to done; the finished batch hides.
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "刮削进度" })).toBeNull());
    expect(screen.queryByRole("button", { name: /刮削中/ })).toBeNull();
  });

  it("lib2_4_commit_collapses_panel", async () => {
    const works = [work(1)];
    let rejectCommit: (error: Error) => void = () => {};
    const harness = makePort(() => new Promise<void>((_resolve, reject) => { rejectCommit = reject; }));
    // SCT-4 d: the core refused before writing, so it still holds the result.
    harness.port.scrapeResults = async ({ jobId }) => ({
      rows: [{ sessionId: "session", jobId, folderId: "lib-work-1", outcome: { kind: "matched", value: CANDIDATE } }], nextCursor: null,
    });
    render(<Harness port={harness.port} works={works} />);
    await previewAndSelect(works);

    // Optimistic: the panel is gone in the same frame the commit is accepted.
    expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull();
    const button = await screen.findByRole("button", { name: "刮削中 0/1" });

    await act(async () => { rejectCommit(new Error("quota_exceeded")); });
    await waitFor(() => expect(harness.port.writeOpsList).toHaveBeenCalled());
    expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull();
    fireEvent.click(button);
    expect(await screen.findByRole("alert")).toHaveTextContent("操作失败，请重试");
  });

  it("LC-21/LC-22/LC-14 retry uses libraryScrapeRetry, renders 来源暂时不可用 with 重试, and uses work label in IncompleteWrites", async () => {
    const emitters: { progress?: (event: ScrapeProgress) => void } = {};
    const retryCalls: Array<{ expectedSessionId: string; jobId: string; folderIds: string[] }> = [];
    const ops: LibraryWriteOp[] = [{ opId: "op-inc", folderId: "lib-work-4", step: "upload", error: "network_failed" }];
    const works: LibraryWork[] = [
      work(1),
      work(2),
      work(3),
      { ...work(4), code: null, title: null, folderName: "文件夹作品四" },
    ];
    const port = {
      onScrapeProgress: async (handler: (event: ScrapeProgress) => void) => {
        emitters.progress = handler;
        return () => { delete emitters.progress; };
      },
      onWriteProgress: async () => () => {},
      writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
      scrapePreview: vi.fn(async () => {
        setTimeout(() => {
          emitters.progress?.({ sessionId: "session", jobId: "job-r", folderId: "lib-work-1", outcome: { kind: "matched", value: CANDIDATE } });
          emitters.progress?.({ sessionId: "session", jobId: "job-r", folderId: "lib-work-2", outcome: { kind: "ambiguous", value: [CANDIDATE, { ...CANDIDATE, candidateId: "two", title: "候选二" }] } });
          emitters.progress?.({ sessionId: "session", jobId: "job-r", folderId: "lib-work-3", outcome: { kind: "failed", value: "library.scrape.source_unavailable" } });
          emitters.progress?.({ sessionId: "session", jobId: "job-r", folderId: "lib-work-4", outcome: { kind: "not_found" } });
        }, 0);
        return { jobId: "job-r" };
      }),
      scrapeRetry: vi.fn(async (input: { expectedSessionId: string; jobId: string; folderIds: string[] }) => {
        retryCalls.push(input);
        setTimeout(() => {
          for (const folderId of input.folderIds) {
            emitters.progress?.({ sessionId: input.expectedSessionId, jobId: input.jobId, folderId, outcome: { kind: "matched", value: CANDIDATE } });
          }
        }, 0);
      }),
      scrapeChoose: vi.fn(async () => {}),
      scrapeCancel: vi.fn(async () => {}),
      scrapeCommit: vi.fn(async () => ({ opIds: [] })),
      writeRetry: vi.fn(async () => {}),
      writeDiscard: vi.fn(async () => {}),
    } as unknown as LibraryPort;

    render(<Harness port={port} works={works} />);
    fireEvent.click(screen.getByText("start"));
    const panel = await screen.findByRole("complementary", { name: "刮削预览" });
    await waitFor(() => expect(within(panel).getByText("4 / 4")).toBeVisible());

    // LC-14: IncompleteWrites uses work label (folderName), never folderId.
    expect(panel).toHaveTextContent("文件夹作品四");
    expect(panel).not.toHaveTextContent("lib-work-4");

    // Pick candidate on row 2 before retrying failures so choice and check mark must stay.
    fireEvent.click(within(panel).getByRole("combobox"));
    fireEvent.click(await screen.findByRole("option", { name: "候选二" }));
    await waitFor(() => expect(port.scrapeChoose).toHaveBeenCalledWith({
      expectedSessionId: "session", jobId: "job-r", folderId: "lib-work-2", candidateId: "two",
    }));

    // LC-22: source_unavailable row shows 来源暂时不可用 and a row-level 重试 button.
    const row3 = panel.querySelectorAll(".mp-scrape-row")[2]!;
    expect(within(row3 as HTMLElement).getByText("来源暂时不可用")).toBeVisible();
    const rowRetry = within(row3 as HTMLElement).getByRole("button", { name: "重试" });

    // LC-21: row retry calls scrapeRetry for that folder only without restarting preview.
    fireEvent.click(rowRetry);
    await waitFor(() => expect(retryCalls[0]).toEqual({
      expectedSessionId: "session", jobId: "job-r", folderIds: ["lib-work-3"],
    }));
    expect(port.scrapePreview).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(within(panel).getAllByText("匹配", { exact: true })).toHaveLength(3));

    // UI-77: one row without a match has its own 重试 and no 全部重试; it goes via scrapeRetry and keeps row 1 & 2 checked.
    expect(within(panel).queryByRole("button", { name: "全部重试" })).toBeNull();
    fireEvent.click(within(panel.querySelectorAll<HTMLElement>(".mp-scrape-row")[3]!).getByRole("button", { name: "重试" }));
    await waitFor(() => expect(retryCalls[1]).toEqual({
      expectedSessionId: "session", jobId: "job-r", folderIds: ["lib-work-4"],
    }));
    expect(retryCalls, "one request for each click").toHaveLength(2);
    await waitFor(() => expect(within(panel).getAllByText("匹配", { exact: true })).toHaveLength(4));
    expect(panel.querySelectorAll('.mp-scrape-row input[type="checkbox"]:checked')).toHaveLength(3);
  });

  /** A preview of `works` whose answers the test gives one by one. */
  function openPreview(works: LibraryWork[]) {
    let emit: (event: ScrapeProgress) => void = () => {};
    const { port } = makePort();
    Object.assign(port, {
      onScrapeProgress: async (handler: typeof emit) => { emit = handler; return () => {}; },
      scrapePreview: async () => ({ jobId: "job" }),
      scrapeRetry: async () => {},
    });
    render(<Harness port={port} works={works} />);
    fireEvent.click(screen.getByText("start"));
    return async (index: number, answer: Pick<ScrapeProgress, "outcome" | "refusedBy">) => {
      await screen.findByText(new RegExp(`/ ${works.length}$`));
      await act(async () => { emit({ sessionId: "session", jobId: "job", folderId: works[index]!.folderId, ...answer }); });
    };
  }

  it("LC-60 a refused lookup names the site, and the head button ends with the last answer", async () => {
    const answer = openPreview([work(1), work(2)]);
    await answer(0, { outcome: { kind: "matched", value: CANDIDATE }, refusedBy: null });
    expect(await screen.findByRole("button", { name: "获取中 1/2" })).toBeVisible();
    await answer(1, { outcome: { kind: "failed", value: "scrape_source_unavailable" }, refusedBy: "jav_db" });
    expect(screen.getByText("JavDB 限制了访问，约 1 小时后再重试")).toBeVisible();
    expect(screen.queryByText("来源暂时不可用")).toBeNull();
    expect(screen.getByRole("button", { name: "预览 2 部 · 1 部失败" })).toBeVisible();
    // A retry asks again, so the button counts again; without a failure it only gives the number.
    fireEvent.click(screen.getByRole("button", { name: "重试" }));
    expect(screen.getByRole("button", { name: "获取中 1/2" })).toBeVisible();
    await answer(1, { outcome: { kind: "matched", value: CANDIDATE }, refusedBy: null });
    expect(screen.getByRole("button", { name: "预览 2 部" })).toBeVisible();
  });

  it("LC-63 the line of changes names the cover that the write will add", async () => {
    const answer = openPreview([work(1), work(2), work(3)]);
    const line = (index: number) => document.querySelectorAll(".mp-scrape-row")[index]!.querySelector("small")!.textContent;
    await answer(0, { outcome: { kind: "matched", value: { ...CANDIDATE, fields: ["title", "cover"] } } });
    await answer(1, { outcome: { kind: "matched", value: { ...CANDIDATE, fields: ["title"] } } });
    await answer(2, { outcome: { kind: "matched", value: { ...CANDIDATE, cover: "no_official_cover", fields: ["title"] } } });
    expect([0, 1, 2].map(line)).toEqual(["+1 个标签，+1 位演员，+标题，+封面", "+1 个标签，+1 位演员，+标题", "+1 个标签，+1 位演员，+标题"]);
    // With 覆盖已有封面 the write brings the found cover into every folder, once.
    fireEvent.click(screen.getByRole("checkbox", { name: "覆盖已有封面" }));
    expect([0, 1, 2].map(line)).toEqual(["+1 个标签，+1 位演员，+标题，+封面", "+1 个标签，+1 位演员，+标题，+封面", "+1 个标签，+1 位演员，+标题"]);
  });
});
