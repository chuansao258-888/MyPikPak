// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeProgress, WriteProgress,
} from "../../src/domain/library";
import { useScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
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

function Harness({ port, works }: { port: LibraryPort; works: LibraryWork[] }) {
  const job = useScrapeJob(port, "session", () => Promise.resolve(), works);
  return <>
    <button type="button" onClick={() => void job.startPreview(works)}>start</button>
    {job.open && <ScrapePanel job={job} />}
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

  it("lib2_3_progress_button_lists_ops", async () => {
    const works = [work(1), work(2)];
    const harness = makePort();
    render(<Harness port={harness.port} works={works} />);
    await previewAndSelect(works);
    await waitFor(() => expect(screen.queryByRole("complementary", { name: "刮削预览" })).toBeNull());

    // Post-commit write events own the ops table (R-LIB3): one work is writing,
    // the other failed and offers 重试 / 放弃.
    act(() => {
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-1", opId: "op-w1", step: "upload", error: null });
      harness.emitWrite({ sessionId: "session", jobId: "1", folderId: "lib-work-2", opId: "op-w2", step: "failed", error: "quota_exceeded" });
    });
    const button = await screen.findByRole("button", { name: "刮削中 1/2" });
    fireEvent.click(button);
    const panel = screen.getByRole("dialog", { name: "刮削进度" });
    expect(panel).toHaveTextContent("ABP-101");
    expect(panel).toHaveTextContent("写回中");
    expect(panel).toHaveTextContent("ABP-102");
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
    expect(panel.querySelector('li[data-state="writing"]')).toHaveTextContent("ABP-101");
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
});
