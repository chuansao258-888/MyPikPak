// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import * as posterWall from "../../src/components/works/PosterWall";
import type { LibraryPort, LibraryWriteOp, ScrapeEvent, WriteProgress } from "../../src/domain/library";
import {
  ScrapeJobContext, ScrapeJobHost, createScrapeJobStore, useScrapeJobState, type ScrapeJobStore,
} from "../../src/features/library/scrapeJob";
import { flush, libraryWork, mountLibrary } from "./support/libraryPage";

vi.mock("../../src/components/works/PosterWall", async (original) => {
  const actual = await original<typeof posterWall>();
  return { ...actual, PosterWall: vi.fn(actual.PosterWall) };
});

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const works = Array.from({ length: 3 }, (_, index) => libraryWork(`w${index}`, { state: "unscraped" }));

function makePort(overrides: Partial<Record<keyof LibraryPort, unknown>> = {}) {
  const emit: { look?: (event: ScrapeEvent) => void; write?: (event: WriteProgress) => void } = {};
  const port = {
    onScrapeProgress: vi.fn(async (handler: (event: ScrapeEvent) => void) => { emit.look = handler; return () => undefined; }),
    onWriteProgress: vi.fn(async (handler: (event: WriteProgress) => void) => { emit.write = handler; return () => undefined; }),
    writeOpsList: vi.fn(async (): Promise<LibraryWriteOp[]> => []),
    scrapeStatus: vi.fn(async () => { throw { code: "operation_not_found" }; }),
    scrapeResults: vi.fn(async () => ({ rows: [], nextCursor: null })),
    scrapePreview: vi.fn(async () => ({ jobId: "job" })),
    scrapeCancel: vi.fn(async () => undefined),
    subtitleStatus: vi.fn(async () => []),
    ...overrides,
  } as unknown as LibraryPort;
  return { port, emit };
}

function App({ store, port, session, children }: { store: ScrapeJobStore; port: LibraryPort; session: string; children?: React.ReactNode }) {
  return <ScrapeJobContext.Provider value={store}>
    <ScrapeJobHost key={session} store={store} libraryPort={port} sessionId={session} accountKey="account" />
    {children}
  </ScrapeJobContext.Provider>;
}

it("sct_d1_a_click_is_published_before_the_answer_and_the_actions_stay_one_object", async () => {
  const store = createScrapeJobStore();
  const { port } = makePort({ scrapePreview: vi.fn(() => new Promise(() => undefined)) });
  const { actions } = store;
  render(<App store={store} port={port} session="s"><button onClick={() => void actions.startPreview(works.slice(0, 1))}>start</button></App>);
  fireEvent.click(screen.getByText("start"));
  expect(store.getState().rows.map((row) => row.work.folderId)).toEqual(["w0"]);
  expect(store.getState().open).toBe(true);
  expect(store.actions).toBe(actions);
});

it("sct_d1_another_session_shows_the_idle_job_in_the_same_commit", async () => {
  const store = createScrapeJobStore();
  const { port } = makePort();
  const seen: string[] = [];
  function Probe({ session }: { session: string }) {
    const count = useScrapeJobState((state) => state.rows.length);
    seen.push(`${session}:${count}`);
    return <output>{`${session}:${count}`}</output>;
  }
  const view = render(<App store={store} port={port} session="a"><Probe session="a" /></App>);
  await act(async () => { await store.actions.startPreview(works); });
  expect(screen.getByRole("status")).toHaveTextContent("a:3");
  view.rerender(<App store={store} port={port} session="b"><Probe session="b" /></App>);
  expect(screen.getByRole("status")).toHaveTextContent("b:0");
  view.rerender(<ScrapeJobContext.Provider value={store}><Probe session="none" /></ScrapeJobContext.Provider>);
  expect(store.getState()).toMatchObject({ ready: false, rows: [], open: false });
  await act(async () => { await store.actions.startPreview(works); });
  expect(store.getState().rows).toEqual([]);
});

it("sct_perf_start_reads_one_status_and_one_list_of_writes_after_the_first_paint", async () => {
  const idle: Array<() => void> = [];
  const before = window.requestIdleCallback;
  window.requestIdleCallback = (run) => { idle.push(() => run({ didTimeout: false, timeRemaining: () => 0 })); return idle.length; };
  try {
    const store = createScrapeJobStore();
    const { port } = makePort({ scrapeStatus: vi.fn(async () => ({ jobId: "job", total: 9, done: 4, waiting: 5, matched: 3 })) });
    render(<App store={store} port={port} session="s" />);
    await flush();
    expect(port.scrapeStatus).not.toHaveBeenCalled();
    expect(port.writeOpsList).not.toHaveBeenCalled();
    act(() => idle.forEach((run) => run()));
    await flush();
    expect(port.scrapeStatus).toHaveBeenCalledTimes(1);
    expect(port.writeOpsList).toHaveBeenCalledTimes(1);
    expect(port.scrapeResults).not.toHaveBeenCalled();
    expect(store.getState().lookup).toMatchObject({ visible: true, running: true, total: 9, done: 4, matched: 3 });
  } finally {
    window.requestIdleCallback = before;
  }
});

it("sct_d1_a_throw_in_the_host_leaves_the_app_and_an_idle_job", async () => {
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  const store = createScrapeJobStore();
  const { port } = makePort({ onScrapeProgress: () => { throw new Error("no channel"); } });
  render(<App store={store} port={port} session="s"><p>影库</p></App>);
  await flush();
  expect(screen.getByText("影库")).toBeInTheDocument();
  expect(store.getState().ready).toBe(false);
});

it("sct_d1_strict_mode_keeps_the_published_job", async () => {
  const store = createScrapeJobStore();
  render(<StrictMode><App store={store} port={makePort().port} session="s" /></StrictMode>);
  await flush();
  expect(store.getState().ready).toBe(true);
});

it("sct_perf_an_event_does_not_render_the_wall_of_the_library", async () => {
  const { port, emit } = makePort();
  mountLibrary(works, port);
  await flush();
  fireEvent.click(screen.getByRole("button", { name: "刮削全部未刮削" }));
  await flush();
  const wall = vi.mocked(posterWall.PosterWall);
  expect(wall).toHaveBeenCalled();
  wall.mockClear();
  await act(async () => {
    emit.look!({ sessionId: "s", jobId: "job", folderId: "w1", attempt: 1, stage: "metadata" });
    emit.look!({ sessionId: "s", jobId: "job", folderId: "w1", attempt: 1, outcome: { kind: "not_found" } });
  });
  expect(wall).not.toHaveBeenCalled();
});
