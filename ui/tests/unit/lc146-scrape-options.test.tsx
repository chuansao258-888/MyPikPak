// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort, LibraryWork, ScrapeCandidate, ScrapeEvent, ScrapeProgress, WriteProgress } from "../../src/domain/library";
import { useState } from "react";
import { expectStepsAside } from "./helpers/stepsAside";
import { ScrapeOptionsDialog } from "../../src/features/library/components/ScrapeOptionsDialog";
import { useScrapeSubtitles } from "../../src/features/library/scrapeJob";
import { useScrapeJob } from "../../src/features/library/scrapeJob/useScrapeJob";
import { zhCN } from "../../src/locales/zh-CN";

afterEach(cleanup);
beforeEach(() => localStorage.clear());

const makeCandidate = (id: string): ScrapeCandidate => ({
  candidateId: `cand-${id}`,
  title: `Title ${id}`,
  maker: "Studio",
  releaseDate: "2026-12-30",
  runtimeMin: 120,
  performers: [],
  cover: "dmm_official_hd",
  tags: 0,
  actors: 0,
  directors: 0,
  fields: [],
});

const makeWork = (id: string): LibraryWork => ({
  folderId: id,
  rootId: "r1",
  code: `ABC-${id}`,
  manualCode: null,
  title: `Work ${id}`,
  state: "unscraped",
  visible: true,
  releaseDate: null,
  discoveredAtMs: 0,
  hasSubtitle: false,
  subtitleCount: 0,
});

function createFakePort() {
  let onScrape: ((event: ScrapeEvent) => void) | null = null;
  let onWrite: ((event: WriteProgress) => void) | null = null;
  const scrapePreview = vi.fn(async () => ({ jobId: "job-1" }));
  const scrapeCommit = vi.fn(async (_input: Record<string, unknown>) => ({ started: 1 }));
  const scrapeChoose = vi.fn(async () => undefined);
  const scrapeCancel = vi.fn(async () => undefined);
  const writeOpsList = vi.fn(async () => []);
  const scrapeResults = vi.fn(async (): Promise<{ rows: ScrapeProgress[]; nextCursor: string | null }> => ({ rows: [], nextCursor: null }));
  const scrapeStatus = vi.fn(async () => ({ jobId: "job-1", total: 0, done: 0, waiting: 0, matched: 0 }));
  const port = {
    onScrapeProgress: vi.fn(async (cb: (event: ScrapeEvent) => void) => { onScrape = cb; return () => { onScrape = null; }; }),
    onWriteProgress: vi.fn(async (cb: (event: WriteProgress) => void) => { onWrite = cb; return () => { onWrite = null; }; }),
    scrapePreview,
    scrapeCommit,
    scrapeChoose,
    scrapeCancel,
    writeOpsList,
    scrapeResults,
    scrapeStatus,
  } as unknown as LibraryPort;
  return {
    port,
    scrapePreview,
    scrapeCommit,
    scrapeChoose,
    scrapeCancel,
    scrapeResults,
    scrapeStatus,
    emitScrape: (event: ScrapeEvent) => onScrape?.(event),
    emitWrite: (event: WriteProgress) => onWrite?.(event),
  };
}

describe("ScrapeOptionsDialog & useScrapeSubtitles", () => {
  it("defaults overwrite off, subtitles on, auto off, and cancel starts nothing", () => {
    const onConfirm = vi.fn();
    const onClose = vi.fn();
    render(
      <ScrapeOptionsDialog
        count={6}
        defaultSubtitles
        defaultAuto={false}
        onConfirm={onConfirm}
        onClose={onClose}
      />,
    );
    expect(screen.getByRole("dialog", { name: "刮削 6 部作品" })).toBeInTheDocument();
    expect(screen.getByLabelText(/覆盖已有封面/)).not.toBeChecked();
    expect(screen.getByLabelText("同时下载字幕")).toBeChecked();
    expect(screen.getByLabelText(/查到后自动写入云盘/)).not.toBeChecked();

    fireEvent.click(screen.getByRole("button", { name: "取消" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("lc146_scrape_options_dialog_steps_aside", async () => {
    const fake = createFakePort();
    let rejectPreview!: (err: Error) => void;
    fake.scrapePreview.mockImplementationOnce(() => new Promise((_, reject) => { rejectPreview = reject; }));
    const library = { current: { reload: async () => undefined, works: [] } };
    const notices: string[] = [];

    function Owner() {
      const [open, setOpen] = useState(true);
      const job = useScrapeJob({ port: fake.port, sessionId: "s1", library });
      return (
        <>
          {open ? (
            <ScrapeOptionsDialog
              count={2}
              defaultSubtitles
              defaultAuto={false}
              onClose={() => setOpen(false)}
              onConfirm={(choice) => {
                setOpen(false);
                void job.actions.startPreview([makeWork("w1"), makeWork("w2")], choice);
                notices.push(zhCN.library.scrape.lookupStarted(2));
              }}
            />
          ) : null}
          {job.state.error ? <span role="alert">{job.state.error}</span> : null}
        </>
      );
    }

    render(<Owner />);
    fireEvent.click(screen.getByLabelText(/查到后自动写入云盘/));
    await expectStepsAside({
      confirm: () => fireEvent.click(screen.getByRole("button", { name: "开始刮削" })),
      dialogName: "刮削 2 部作品",
      expectSteppedAside: () => {
        expect(notices).toEqual(["正在查找 2 部作品"]);
      },
      fail: async () => {
        await waitFor(() => expect(fake.scrapePreview).toHaveBeenCalledTimes(1));
        rejectPreview(new Error("boom"));
      },
      expectAfterFailure: () => {
        expect(screen.getByRole("alert")).toHaveTextContent(zhCN.library.scrape.error);
      },
    });
  });

  it("stores subtitles and auto-write per account", () => {
    function Prefs() {
      const prefs = useScrapeSubtitles("acc-1");
      return (
        <>
          <span data-testid="sub">{String(prefs.checked)}</span>
          <span data-testid="auto">{String(prefs.autoWrite)}</span>
          <button onClick={() => prefs.set(false)}>sub-off</button>
          <button onClick={() => prefs.setAutoWrite(true)}>auto-on</button>
        </>
      );
    }
    render(<Prefs />);
    expect(screen.getByTestId("sub").textContent).toBe("true");
    expect(screen.getByTestId("auto").textContent).toBe("false");
    fireEvent.click(screen.getByText("sub-off"));
    fireEvent.click(screen.getByText("auto-on"));
    expect(Object.entries(localStorage).some(([k, v]) => k.endsWith(":acc-1:scrape-subtitles") && v === "0")).toBe(true);
    expect(Object.entries(localStorage).some(([k, v]) => k.endsWith(":acc-1:scrape-auto-write") && v === "1")).toBe(true);
  });
});

describe("useScrapeJob batch runs (LC-146)", () => {
  it("auto-writes only single matches, keeps run options separate, writes chosen later, and emits one notice", async () => {
    const fake = createFakePort();
    const notices: Array<{ message: string; icon: string; label?: string }> = [];
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({
        port: fake.port,
        sessionId: "s1",
        library,
        publishNotice: (message, icon, action) => notices.push({ message, icon, label: action?.label }),
      });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview([makeWork("w1"), makeWork("w2")], { overwrite: true, withSubtitles: false, auto: true });
      await api.actions.startPreview([makeWork("w3")], { overwrite: false, withSubtitles: true, auto: false });
    });

    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w2", attempt: 1, outcome: { kind: "ambiguous", value: [makeCandidate("2a"), makeCandidate("2b")] } });
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w3", attempt: 1, outcome: { kind: "matched", value: makeCandidate("3") } });
    });

    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(1));
    expect(fake.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({
      folderIds: ["w1"],
      overwriteCover: true,
      withSubtitles: false,
    }));

    // Wait for both run notices (auto run has 1 written + 1 to choose; manual run has 1 ready).
    await waitFor(() => expect(notices.length).toBeGreaterThanOrEqual(2));
    expect(notices.some((n) => n.message === "刮削完成 · 1 部已写入，1 部待选" && n.label === zhCN.library.scrape.goChoose)).toBe(true);
    expect(notices.some((n) => n.message === "查找完成 · 1 部可写入" && n.label === zhCN.library.scrape.view)).toBe(true);

    // Choosing w2 later commits it automatically with w2's run options (overwrite: true, withSubtitles: false).
    const ambRow = api.state.rows.find((row) => row.work.folderId === "w2")!;
    await act(async () => {
      await api.actions.chooseCandidate(ambRow, makeCandidate("2a"));
    });
    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(2));
    expect(fake.scrapeCommit.mock.calls[1]![0]).toMatchObject({
      folderIds: ["w2"],
      overwriteCover: true,
      withSubtitles: false,
    });
    // And after the run ended, choosing emits the normal write notice.
    await waitFor(() => expect(notices.some((n) => n.message === "刮削完成 · 已写入 1 部")).toBe(true));
  });

  it("never re-sends a work refused by the core and stops auto-writing after stopPreview", async () => {
    const fake = createFakePort();
    fake.scrapeCommit.mockRejectedValueOnce(Object.assign(new Error("refused"), { code: "invalid_input" }));
    fake.scrapeResults.mockResolvedValue({
      rows: [{ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } }],
      nextCursor: null,
    });
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({ port: fake.port, sessionId: "s1", library });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview([makeWork("w1")], { overwrite: false, withSubtitles: true, auto: true });
    });
    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
    });

    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(1));
    await act(async () => {
      await Promise.resolve();
    });
    expect(fake.scrapeCommit).toHaveBeenCalledTimes(1);

    await act(async () => {
      await api.actions.stopPreview();
    });
    expect(fake.scrapeCancel).toHaveBeenCalled();
  });

  it("never auto-writes results hydrated after a restart", async () => {
    const fake = createFakePort();
    fake.scrapeStatus.mockResolvedValue({ jobId: "job-restored", total: 1, done: 1, waiting: 0, matched: 1 });
    fake.scrapeResults.mockResolvedValue({
      rows: [{ sessionId: "s1", jobId: "job-restored", folderId: "w-old", attempt: 1, outcome: { kind: "matched", value: makeCandidate("old") } }],
      nextCursor: null,
    });
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({ port: fake.port, sessionId: "s1", library });
      return null;
    }
    render(<Harness />);
    await waitFor(() => expect(api.state.jobId).toBe("job-restored"));
    await act(async () => {
      await api.actions.loadResults();
    });
    expect(fake.scrapeCommit).not.toHaveBeenCalled();
  });

  it("F1: calls scrapeCommit only once when it always rejects with no open op", async () => {
    const fake = createFakePort();
    fake.scrapeCommit.mockRejectedValue(Object.assign(new Error("drive full"), { code: "drive_space_full" }));
    fake.scrapeResults.mockResolvedValue({
      rows: [{ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } }],
      nextCursor: null,
    });
    const notices: Array<{ message: string; icon: string }> = [];
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({
        port: fake.port,
        sessionId: "s1",
        library,
        publishNotice: (message, icon) => notices.push({ message, icon }),
      });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview([makeWork("w1")], { overwrite: false, withSubtitles: true, auto: true });
    });
    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
    });

    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(1));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(fake.scrapeCommit).toHaveBeenCalledTimes(1);
    expect(api.state.writable.map((row) => row.work.folderId)).toEqual(["w1"]);
    expect(notices.some((n) => n.message === "刮削完成 · 1 部可写入" && n.icon === "check")).toBe(true);
  });

  it("F2: emits one notice when every auto work finishes without a done event", async () => {
    const fake = createFakePort();
    // Simulate: open ops exist during commit (via write progress), then disappear in the next writeOpsList (no done event).
    let listCalls = 0;
    let resolveCommit!: (value: { started: number }) => void;
    fake.port.writeOpsList = vi.fn(async () => {
      listCalls += 1;
      return listCalls <= 1 ? [] : [];
    }) as unknown as LibraryPort["writeOpsList"];
    fake.scrapeCommit.mockImplementationOnce(() => new Promise((resolve) => { resolveCommit = resolve; }));
    const notices: Array<{ message: string; icon: string }> = [];
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({
        port: fake.port,
        sessionId: "s1",
        library,
        publishNotice: (message, icon) => notices.push({ message, icon }),
      });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview([makeWork("w1"), makeWork("w2")], { overwrite: false, withSubtitles: true, auto: true });
    });
    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w2", attempt: 1, outcome: { kind: "matched", value: makeCandidate("2") } });
    });
    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(1));
    await act(async () => {
      fake.emitWrite({ sessionId: "s1", jobId: "job-1", opId: "op-1", folderId: "w1", step: "upload", error: null });
      fake.emitWrite({ sessionId: "s1", jobId: "job-1", opId: "op-2", folderId: "w2", step: "upload", error: null });
    });
    await act(async () => {
      resolveCommit({ started: 2 });
    });

    await waitFor(() => expect(notices).toEqual([{ message: "刮削完成 · 2 部已写入", icon: "check" }]));
  });

  it("F3: running look-up all again with auto writes already-listed matches with new options", async () => {
    const fake = createFakePort();
    const unscraped = [makeWork("w1"), makeWork("w2")];
    (fake.port as unknown as Record<string, unknown>).worksPage = vi.fn(async () => ({ works: unscraped, nextCursor: null }));
    const notices: Array<{ message: string; icon: string }> = [];
    const library = { current: { reload: async () => undefined, works: unscraped } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({
        port: fake.port,
        sessionId: "s1",
        library,
        publishNotice: (message, icon) => notices.push({ message, icon }),
      });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview(undefined, { overwrite: false, withSubtitles: true, auto: false });
    });
    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w2", attempt: 1, outcome: { kind: "matched", value: makeCandidate("2") } });
    });

    await waitFor(() => expect(notices).toEqual([{ message: "查找完成 · 2 部可写入", icon: "check" }]));
    expect(fake.scrapeCommit).not.toHaveBeenCalled();

    notices.length = 0;
    await act(async () => {
      await api.actions.startPreview(undefined, { overwrite: true, withSubtitles: false, auto: true });
    });

    await waitFor(() => expect(fake.scrapeCommit).toHaveBeenCalledTimes(1));
    expect(fake.scrapeCommit).toHaveBeenCalledWith(expect.objectContaining({
      folderIds: ["w1", "w2"],
      overwriteCover: true,
      withSubtitles: false,
    }));
    await waitFor(() => expect(notices).toEqual([{ message: "刮削完成 · 2 部已写入", icon: "check" }]));
  });

  it("F4: uses alert icon when writeFailed is not zero", async () => {
    const fake = createFakePort();
    const failedOp = { opId: "op-1", folderId: "w1", step: "upload", error: "network" };
    fake.scrapeCommit.mockRejectedValueOnce(new Error("upload failed"));
    fake.port.writeOpsList = vi.fn(async () => [failedOp]) as unknown as LibraryPort["writeOpsList"];
    const notices: Array<{ message: string; icon: string }> = [];
    const library = { current: { reload: async () => undefined, works: [] } };
    let api!: ReturnType<typeof useScrapeJob>;

    function Harness() {
      api = useScrapeJob({
        port: fake.port,
        sessionId: "s1",
        library,
        publishNotice: (message, icon) => notices.push({ message, icon }),
      });
      return null;
    }
    render(<Harness />);

    await act(async () => {
      await api.actions.startPreview([makeWork("w1")], { overwrite: false, withSubtitles: true, auto: true });
    });
    await act(async () => {
      fake.emitScrape({ sessionId: "s1", jobId: "job-1", folderId: "w1", attempt: 1, outcome: { kind: "matched", value: makeCandidate("1") } });
    });

    await waitFor(() => expect(notices).toEqual([{ message: "刮削完成 · 1 部写入失败", icon: "alert" }]));
  });
});
