// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { renderHook } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createSyntheticLibrary } from "../../preview/scenarios/library";
import { parsePreviewSwitches } from "../../preview/scenarios/switches";
import { SpaceNoticeContext } from "../../src/components/SpaceNotice";
import type {
  LibraryPort, LibraryWork, ScrapeEvent, ScrapeOutcome, ScrapeProgress,
} from "../../src/domain/library";
import { ScrapePanel } from "../../src/features/library/components/ScrapePanel";
import { ScrapeJobContext, ScrapeJobHost, createScrapeJobStore } from "../../src/features/library/scrapeJob";
import { open as openSiteCheck, readNeeded, resetSiteCheck, useSiteCheck, useSiteCheckState } from "../../src/features/library/scrapeJob/siteCheck";
import { ScrapePage } from "../../src/features/library/scrapePage/ScrapePage";
import { SettingsModal, useSettings } from "../../src/features/settings";
import { createLibraryAdapter } from "../../src/ipc/libraryAdapter";
import { zhCN } from "../../src/locales/zh-CN";
import { createSyntheticSettingsPort } from "../../preview/scenarios/settings";
import { useScrapeJob } from "./support/scrapeJob";

const siteIpc = vi.hoisted(() => ({
  librarySiteOpen: vi.fn(),
  librarySiteForget: vi.fn(),
  librarySiteState: vi.fn(),
}));

vi.mock("../../src/ipc/generated/bindings", () => ({ commands: siteIpc }));

const CHECK: ScrapeOutcome = { kind: "failed", value: "scrape_check_required" };
const CHECK_LIBRARY: ScrapeOutcome = { kind: "failed", value: "library.scrape.check_required" };
const FAILED: ScrapeOutcome = { kind: "failed", value: "network_failed" };
const NOT_FOUND: ScrapeOutcome = { kind: "not_found" };
const MATCHED: ScrapeOutcome = {
  kind: "matched",
  value: {
    candidateId: "hit", maker: "", releaseDate: "", runtimeMin: null, performers: [],
    title: "示例作品", cover: "dmm_official_hd", tags: 0, actors: 0, directors: 0, fields: [],
  },
};

afterEach(() => {
  cleanup();
  resetSiteCheck();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

function work(folderId: string): LibraryWork {
  return {
    folderId, rootId: "root", state: "unscraped", visible: true, code: `ABP-${folderId}`,
    manualCode: null, title: `作品 ${folderId}`, releaseDate: null, discoveredAtMs: 0,
    hasSubtitle: false, subtitleCount: 0,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const flush = () => act(async () => {
  await new Promise((resolve) => setTimeout(resolve, 0));
});

function makePort(
  outcomes: Readonly<Record<string, ScrapeOutcome>>,
  siteOpen?: LibraryPort["siteOpen"],
  siteState: LibraryPort["siteState"] = async () => ({ known: false, needed: false }),
) {
  let emit: ((event: ScrapeEvent) => void) | undefined;
  const initial: ScrapeProgress[] = Object.entries(outcomes).map(([folderId, outcome]) => ({
    sessionId: "s", jobId: "job", folderId, attempt: 1, outcome,
  }));
  const calls = {
    siteOpen: vi.fn(siteOpen ?? (async () => ({ passed: true }))),
    siteForget: vi.fn(async () => undefined),
    siteState: vi.fn(siteState),
    scrapeRetry: vi.fn(async () => undefined),
  };
  const port = {
    onScrapeProgress: vi.fn(async (handler: (event: ScrapeEvent) => void) => {
      emit = handler;
      return () => { emit = undefined; };
    }),
    onWriteProgress: vi.fn(async () => () => undefined),
    writeOpsList: vi.fn(async () => []),
    scrapeStatus: vi.fn(async () => ({
      jobId: "job",
      total: initial.length,
      done: initial.length,
      matched: initial.filter((row) => row.outcome.kind === "matched").length,
      waiting: 0,
    })),
    scrapeResults: vi.fn(async ({ cursor, limit }: { cursor?: string | null; limit: number }) => {
      const start = Number(cursor ?? 0);
      return { rows: initial.slice(start, start + limit), nextCursor: null };
    }),
    scrapePreview: vi.fn(async ({ expectedSessionId, folderIds }: { expectedSessionId: string; folderIds: string[] }) => {
      setTimeout(() => {
        for (const folderId of folderIds) {
          const outcome = outcomes[folderId];
          if (outcome) emit?.({ sessionId: expectedSessionId, jobId: "job", folderId, attempt: 1, outcome });
        }
      }, 0);
      return { jobId: "job" };
    }),
    scrapeRetry: calls.scrapeRetry,
    scrapeChoose: vi.fn(async () => undefined),
    scrapeCancel: vi.fn(async () => undefined),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => ({ opIds: folderIds })),
    writeRetry: vi.fn(async () => undefined),
    writeDiscard: vi.fn(async () => undefined),
    workDetails: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((folderId) => ({
      folderId, code: null, manualCode: null, title: `作品 ${folderId}`, releaseDate: null,
      state: "unscraped", actors: [], directors: [], tags: [], series: null, studio: null, label: null,
    }))),
    siteOpen: calls.siteOpen,
    siteForget: calls.siteForget,
    siteState: calls.siteState,
  };
  return {
    port: port as unknown as LibraryPort,
    calls,
    look: (folderId: string, outcome: ScrapeOutcome, attempt = 2) => act(() => {
      emit?.({ sessionId: "s", jobId: "job", folderId, attempt, outcome });
    }),
  };
}

async function showPort(port: LibraryPort) {
  const store = createScrapeJobStore();
  render(
    <ScrapeJobContext.Provider value={store}>
      <ScrapeJobHost store={store} libraryPort={port} sessionId="s" accountKey="account" />
      <SpaceNoticeContext.Provider value={{ openQuota: vi.fn(), refreshSpace: vi.fn(), shortfall: () => null }}>
        <div className="mp-content-scroll"><ScrapePage onGoToLibrary={vi.fn()} /></div>
      </SpaceNoticeContext.Provider>
    </ScrapeJobContext.Provider>,
  );
  await flush();
  await screen.findByRole("listbox", { name: "刮削作品" });
  return store;
}

const rowOf = (folderId: string) =>
  screen.getAllByRole("option").find((row) => row.getAttribute("data-task-id") === folderId)!;

describe("SBR-R8 JavLibrary site check", () => {
  it("sbr_ui_site_port_uses_the_generated_commands", async () => {
    siteIpc.librarySiteOpen.mockResolvedValue({ passed: true });
    siteIpc.librarySiteForget.mockResolvedValue(null);
    siteIpc.librarySiteState.mockResolvedValue({ known: true, needed: false });
    const { libraryPort } = createLibraryAdapter();
    const session = { expectedSessionId: "s" };

    await expect(libraryPort.siteOpen(session)).resolves.toEqual({ passed: true });
    await expect(libraryPort.siteForget(session)).resolves.toBeUndefined();
    await expect(libraryPort.siteState(session)).resolves.toEqual({ known: true, needed: false });
    expect(siteIpc.librarySiteOpen).toHaveBeenCalledWith(session);
    expect(siteIpc.librarySiteForget).toHaveBeenCalledWith(session);
    expect(siteIpc.librarySiteState).toHaveBeenCalledWith(session);
  });

  it("sbr_ui_rows_that_need_the_check_are_no_failures", async () => {
    const fake = makePort({ a: CHECK, b: CHECK_LIBRARY, c: FAILED, d: FAILED, e: NOT_FOUND });
    await showPort(fake.port);

    for (const id of ["a", "b"]) {
      const row = rowOf(id);
      expect(row).toHaveTextContent("需要验证 · JavLibrary");
      expect(row).not.toHaveTextContent(/^.*失败/);
      expect(within(row).queryByRole("button", { name: "重试" })).not.toBeInTheDocument();
      expect(row).toHaveAttribute("data-state", "needs-check");
    }
    expect(screen.getByText("3 部失败或未找到")).toBeInTheDocument();
    expect(screen.getByText("JavLibrary 需要你验证一次，2 个作品在等")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^未匹配 / })).toHaveTextContent("未匹配 5");
  });

  it("sbr_ui_nothing_opens_without_the_button", async () => {
    const fake = makePort({ a: CHECK, b: MATCHED });
    await showPort(fake.port);

    expect(screen.getByText("JavLibrary 需要你验证一次，1 个作品在等")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "去验证" })).toBeEnabled();
    expect(fake.calls.siteOpen).not.toHaveBeenCalled();
    expect(rowOf("a")).toHaveTextContent("需要验证 · JavLibrary");
  });

  it("sbr_ui_open_retries_only_the_waiting_works", async () => {
    const opened = deferred<{ passed: boolean }>();
    const fake = makePort({ a: CHECK, b: CHECK_LIBRARY, c: FAILED }, () => opened.promise);
    await showPort(fake.port);

    fireEvent.click(screen.getByRole("button", { name: "去验证" }));
    expect(fake.calls.siteOpen).toHaveBeenCalledWith({ expectedSessionId: "s" });
    expect(screen.getByText("请在打开的窗口里完成验证，再点「同意する」确认年龄，通过后自动接着查")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "等待验证…" })).toBeDisabled();
    expect(rowOf("a")).toHaveTextContent("等待验证 · JavLibrary");
    expect(rowOf("b")).toHaveTextContent("等待验证 · JavLibrary");

    fake.look("a", MATCHED);
    await act(async () => opened.resolve({ passed: true }));
    await waitFor(() => expect(fake.calls.scrapeRetry).toHaveBeenCalledWith({
      expectedSessionId: "s", jobId: "job", folderIds: ["b"],
    }));
    expect(fake.calls.scrapeRetry).toHaveBeenCalledTimes(1);
  });

  it("sbr_ui_a_second_click_opens_nothing", async () => {
    const opened = deferred<{ passed: boolean }>();
    const fake = makePort({ a: CHECK }, () => opened.promise);
    await showPort(fake.port);
    const button = screen.getByRole("button", { name: "去验证" });

    act(() => {
      button.click();
      button.click();
    });
    expect(fake.calls.siteOpen).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "等待验证…" })).toBeDisabled();
    await act(async () => opened.resolve({ passed: false }));
  });

  it("sbr_ui_closed_window_leaves_the_works_waiting", async () => {
    const opened = deferred<{ passed: boolean }>();
    const fake = makePort({ a: CHECK, b: CHECK_LIBRARY }, () => opened.promise);
    await showPort(fake.port);

    fireEvent.click(screen.getByRole("button", { name: "去验证" }));
    await act(async () => opened.resolve({ passed: false }));

    expect(screen.getByText("没有通过验证，2 个作品还在等")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "去验证" })).toBeEnabled();
    expect(rowOf("a")).toHaveTextContent("需要验证 · JavLibrary");
    expect(rowOf("b")).toHaveTextContent("需要验证 · JavLibrary");
    expect(fake.calls.scrapeRetry).not.toHaveBeenCalled();
  });

  it("sbr_ui_a_session_change_drops_the_answer", async () => {
    const opened = deferred<{ passed: boolean }>();
    const retry = vi.fn();
    const port = {
      siteOpen: vi.fn(() => opened.promise),
    } as unknown as Pick<LibraryPort, "siteOpen">;
    const { result, rerender } = renderHook(({ session }) => useSiteCheckState(session), {
      initialProps: { session: "a" },
    });

    act(() => {
      void openSiteCheck(port, { expectedSessionId: "a", waiting: () => ["one"] }, retry);
    });
    expect(result.current).toBe("open");
    rerender({ session: "b" });
    expect(result.current).toBe("idle");
    await act(async () => opened.resolve({ passed: true }));
    expect(retry).not.toHaveBeenCalled();
  });

  it("sbr_r26_the_hint_stands_when_javdb_found_the_work", async () => {
    let stateReads = 0;
    const panelPort = makePort({ a: MATCHED }, undefined, async () => ({ known: false, needed: ++stateReads > 1 }));
    panelPort.port.scrapeStatus = vi.fn(async () => { throw { code: "operation_not_found" }; });
    const works = [work("a")];

    function PanelHarness() {
      const job = useScrapeJob(panelPort.port, "s", () => Promise.resolve(), works);
      return <>
        <button type="button" onClick={() => void job.startPreview(works)}>start</button>
        {job.single ? <ScrapePanel job={job} folderId={job.single} /> : null}
      </>;
    }

    render(<PanelHarness />);
    fireEvent.click(screen.getByRole("button", { name: "start" }));
    const panel = await screen.findByRole("complementary", { name: "刮削预览" });
    await waitFor(() => expect(panelPort.calls.siteState).toHaveBeenCalledTimes(2));
    expect(await within(panel).findByText("JavLibrary 需要你验证一次，之后优先用它查")).toBeVisible();
    expect(within(panel).getByRole("button", { name: "去验证" })).toBeEnabled();

    cleanup();
    act(() => resetSiteCheck());
    const pagePort = makePort({ a: MATCHED }, undefined, async () => ({ known: false, needed: true }));
    await showPort(pagePort.port);
    expect(rowOf("a")).toHaveTextContent("匹配");
    expect(await screen.findByText("JavLibrary 需要你验证一次，之后优先用它查")).toBeVisible();
    expect(screen.getByText("JavLibrary 需要你验证一次，之后优先用它查")).toBeVisible();
  });

  it("sbr_r26_a_pass_without_waiting_works_looks_nothing_up", async () => {
    const opened = deferred<{ passed: boolean }>();
    const reread = deferred<{ known: boolean; needed: boolean }>();
    const siteState = vi.fn()
      .mockResolvedValueOnce({ known: false, needed: true })
      .mockReturnValueOnce(reread.promise);
    const port = {
      siteOpen: vi.fn(() => opened.promise),
      siteState,
    } as Pick<LibraryPort, "siteOpen" | "siteState">;
    const retry = vi.fn();
    const { result } = renderHook(() => useSiteCheck("a"));

    await act(async () => { await readNeeded(port, "a"); });
    expect(result.current.state).toBe("idle");
    expect(result.current.needed).toBe(true);
    act(() => {
      void openSiteCheck(port, { expectedSessionId: "a", waiting: () => [] }, retry);
    });
    expect(result.current.state).toBe("open");
    await act(async () => opened.resolve({ passed: true }));
    expect(result.current.state).toBe("idle");
    expect(result.current.needed).toBe(false);
    expect(siteState).toHaveBeenCalledTimes(2);
    expect(retry).not.toHaveBeenCalled();
    await act(async () => reread.resolve({ known: false, needed: true }));
    expect(result.current.needed).toBe(true);
  });

  it("sbr_ui_the_panel_shows_the_same_line", async () => {
    const opened = deferred<{ passed: boolean }>();
    const fake = makePort({ a: CHECK }, () => opened.promise);
    const works = [work("a")];

    function PanelHarness() {
      const job = useScrapeJob(fake.port, "s", () => Promise.resolve(), works);
      return <>
        <button type="button" onClick={() => void job.startPreview(works)}>start</button>
        {job.single ? <ScrapePanel job={job} folderId={job.single} /> : null}
      </>;
    }

    render(<PanelHarness />);
    fireEvent.click(screen.getByRole("button", { name: "start" }));
    const panel = await screen.findByRole("complementary", { name: "刮削预览" });
    await waitFor(() => expect(within(panel).getByText("JavLibrary 需要你验证一次，1 个作品在等")).toBeVisible());
    expect(within(panel).getByRole("button", { name: "去验证" })).toBeEnabled();
    fireEvent.click(within(panel).getByRole("button", { name: "去验证" }));
    expect(await within(panel).findByText("请在打开的窗口里完成验证，再点「同意する」确认年龄，通过后自动接着查")).toBeVisible();
    await act(async () => opened.resolve({ passed: false }));
  });

  it("sbr_ui_forget_rolls_back", async () => {
    const forget = deferred<void>();
    const settingsPort = createSyntheticSettingsPort("default");
    const libraryPort = {
      siteState: vi.fn(async () => ({ known: true, needed: false })),
      siteForget: vi.fn(() => forget.promise),
    } as unknown as Pick<LibraryPort, "siteState" | "siteForget">;

    function SettingsHarness() {
      const settings = useSettings({ port: settingsPort, sessionId: "s", open: true });
      return <SettingsModal open port={settingsPort} settings={settings} libraryPort={libraryPort} sessionId="s" onClose={vi.fn()} />;
    }

    render(<SettingsHarness />);
    fireEvent.click(await screen.findByRole("button", { name: "关于" }));
    const title = await screen.findByText("网站验证");
    const row = title.closest<HTMLElement>(".mp-setting-row")!;
    expect(row).toHaveTextContent("JavLibrary 的验证保存在这台电脑上");
    fireEvent.click(within(row).getByRole("button", { name: "清除" }));

    expect(libraryPort.siteForget).toHaveBeenCalledWith({ expectedSessionId: "s" });
    expect(screen.queryByText("网站验证")).not.toBeInTheDocument();
    await act(async () => forget.reject(new Error("storage_failed")));
    expect(await screen.findByText("网站验证")).toBeInTheDocument();
    expect(screen.getByText(zhCN.settings.siteVerification.clearFailed)).toBeInTheDocument();
  });

  it("sbr_ui_preview_check_passes_after_600_ms_and_site_closed_stays_closed", async () => {
    vi.useFakeTimers();
    expect(parsePreviewSwitches(new URLSearchParams({ scrape: "check", site: "closed" }))).toEqual({
      scrape: "check", site: "closed",
    });
    const port = createSyntheticLibrary((session) => session, { scrape: "check" });
    const page = await port.scrapeResults({
      expectedSessionId: "s", jobId: "preview-scrape", cursor: null, limit: 500,
    });
    expect(page.rows).toHaveLength(2);
    expect(page.rows.map((row) => row.outcome)).toEqual([
      { kind: "failed", value: "scrape_check_required" },
      { kind: "failed", value: "scrape_check_required" },
    ]);

    let passed = false;
    const opening = port.siteOpen({ expectedSessionId: "s" }).then((answer) => {
      passed = answer.passed;
      return answer;
    });
    await vi.advanceTimersByTimeAsync(599);
    expect(passed).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(await opening).toEqual({ passed: true });
    expect(passed).toBe(true);

    const closed = createSyntheticLibrary((session) => session, { scrape: "check", site: "closed" });
    expect(await closed.siteOpen({ expectedSessionId: "s" })).toEqual({ passed: false });
  });
});
