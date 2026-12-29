// @vitest-environment jsdom
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type {
  LibraryPort, LibraryWork, LibraryWriteOp, ScrapeCandidate, ScrapeEvent, ScrapeOutcome, WriteProgress,
} from "../../src/domain/library";
import { createScrapeJobStore, ScrapeJobHost } from "../../src/features/library/scrapeJob";
import { zhCN } from "../../src/locales/zh-CN";
import type { LibrarySubtitleChanged } from "../../src/domain/library";

const HIT: ScrapeCandidate = { candidateId: "one", maker: "", releaseDate: "", runtimeMin: null, performers: [], title: "示例", cover: "dmm_official_hd", tags: 1, actors: 1, directors: 0, fields: ["cover"] };
const MATCHED: ScrapeOutcome = { kind: "matched", value: HIT };

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "unscraped", visible: true, code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`,
  releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});
const list = (count: number) => Array.from({ length: count }, (_, index) => work(`w${index}`));
const flush = () => act(async () => { await new Promise((resolve) => setTimeout(resolve, 0)); });

/** The rules of the core for one look-up: a refusal comes before anything is taken, a failed write stays as an open one. */
function makeCore() {
  const emit: { look?: (event: ScrapeEvent) => void; write?: (event: WriteProgress) => void; subtitle?: (event: LibrarySubtitleChanged) => void } = {};
  const held = new Set<string>();
  let ops: LibraryWriteOp[] = [];
  const refuse = new Set<string>();
  const fail = new Map<string, string>();
  const moved = new Map<string, string>();
  const commits: string[][] = [];
  const gates: Array<() => void> = [];
  let gated = false;
  let gone = false;
  let jobId = "job";
  const event = (folderId: string, step: LibraryWriteOp["step"], error: string | null = null) =>
    emit.write?.({ sessionId: "s", jobId, opId: `op-${folderId}`, folderId: step === "organize" ? folderId : moved.get(folderId) ?? folderId, step, error });
  const port = {
    onSubtitleChanged: (handler: (event: LibrarySubtitleChanged) => void) => { emit.subtitle = handler; return () => undefined; },
    subtitleEnqueue: async () => undefined,
    subtitleStatus: async () => [{ folderId: "old", state: "done", source: null, lang: null, error: null }],
    onScrapeProgress: async (handler: (value: ScrapeEvent) => void) => { emit.look = handler; return () => { delete emit.look; }; },
    onWriteProgress: async (handler: (value: WriteProgress) => void) => { emit.write = handler; return () => { delete emit.write; }; },
    writeOpsList: vi.fn(async () => ops.map((op) => ({ ...op }))),
    scrapeStatus: vi.fn(async () => { throw { code: "operation_not_found" }; }),
    scrapeResults: vi.fn(async () => {
      if (gone) throw { code: "operation_not_found" };
      return { rows: [...held].map((folderId) => ({ sessionId: "s", jobId, folderId, attempt: 1, outcome: MATCHED })), nextCursor: null };
    }),
    scrapePreview: vi.fn(async (_input: { folderIds: string[]; placement: string }) => ({ jobId })),
    scrapeRetry: vi.fn(async () => undefined),
    scrapeChoose: vi.fn(async () => undefined),
    scrapeCancel: vi.fn(async () => undefined),
    scrapeCommit: vi.fn(async ({ folderIds }: { folderIds: string[] }) => {
      commits.push([...folderIds]);
      if (gated) await new Promise<void>((resolve) => { gates.push(resolve); });
      if (gone) throw { code: "operation_not_found" };
      if (folderIds.some((id) => refuse.has(id))) throw { code: "source_changed" };
      folderIds.forEach((id) => held.delete(id));
      let error: string | undefined;
      for (const [index, id] of folderIds.entries()) {
        event(id, "organize");
        const code = fail.get(id);
        if (!code) { event(id, "done"); continue; }
        error ??= code;
        ops.push({ opId: `op-${id}`, folderId: moved.get(id) ?? id, step: "upload", error: code });
        event(id, "upload", code);
        if (code !== "drive_space_full") continue;
        for (const rest of folderIds.slice(index + 1)) ops.push({ opId: `op-${rest}`, folderId: rest, step: "organize", error: null });
        break;
      }
      if (error) throw { code: error };
      return { opIds: folderIds.map((id) => `op-${id}`) };
    }),
    writeRetry: vi.fn(async ({ opId }: { opId: string }) => {
      const op = ops.find((item) => item.opId === opId)!;
      ops = ops.filter((item) => item !== op);
      emit.write?.({ sessionId: "s", jobId: opId, opId, folderId: op.folderId, step: "done", error: null });
    }),
    writeDiscard: vi.fn(async ({ opId }: { opId: string }) => { ops = ops.filter((op) => op.opId !== opId); }),
    workDetails: vi.fn(async ({ folderIds }: { folderIds: string[] }) => folderIds.map((folderId) => ({ ...work(folderId), title: `名称 ${folderId}` }))),
  };
  return {
    subtitle(folderId: string, state: "pending" | "running" | "done" | "none" | "failed") { emit.subtitle?.({ sessionId: "s", status: { folderId, state, source: null, lang: null, error: null } }); },
    port: port as unknown as LibraryPort, calls: port, commits, refuse, fail, moved, held,
    addOp: (op: LibraryWriteOp) => { ops.push(op); },
    match(ids: string[], attempt = 1) {
      for (const folderId of ids) {
        held.add(folderId);
        emit.look?.({ sessionId: "s", jobId, folderId, attempt, outcome: MATCHED });
      }
    },
    look: (value: { folderId: string; attempt?: number; outcome: ScrapeOutcome }) => emit.look?.({ sessionId: "s", jobId, ...value }),
    gate() { gated = true; },
    async open() { const [next] = gates.splice(0, 1); await act(async () => { next!(); }); await flush(); },
    ungate() { gated = false; },
    jobIsGone() { gone = true; },
    nextJob(id: string) { jobId = id; },
  };
}


afterEach(() => { cleanup(); vi.restoreAllMocks(); });

async function setup(pageShown = false, focus = true) {
  vi.spyOn(document, "hasFocus").mockReturnValue(focus);
  const core = makeCore();
  const store = createScrapeJobStore();
  const notice = vi.fn();
  render(<ScrapeJobHost store={store} libraryPort={core.port} sessionId="s" accountKey="a" notice={{ publish: notice, pageShown }} />);
  await flush();
  return { core, store, notice };
}

async function write(failed = false) {
  const result = await setup();
  const works = list(3);
  await act(async () => { await result.store.actions.startPreview(works); });
  act(() => result.core.match(works.map((item) => item.folderId)));
  if (failed) result.core.fail.set("w2", "failure");
  await act(async () => { await result.store.actions.commitWorks(works.map((item) => item.folderId)); });
  return result;
}

it("lc104_a_batch_of_writes_ends_with_one_notice", async () => {
  const { notice } = await write();
  expect(notice).toHaveBeenCalledOnce();
  expect(notice).toHaveBeenCalledWith("刮削完成 · 已写入 3 部", "check");
});

it("lc104_failed_writes_are_named_with_their_number", async () => {
  const { notice } = await write(true);
  expect(notice).toHaveBeenCalledOnce();
  expect(notice).toHaveBeenCalledWith("刮削结束 · 2 部已写入，1 部失败", "alert");
});

it("lc104_subtitles_end_with_one_notice", async () => {
  const { core, notice } = await setup();
  act(() => { core.subtitle("a", "pending"); core.subtitle("b", "pending"); core.subtitle("c", "pending"); });
  await act(async () => { core.subtitle("a", "done"); core.subtitle("b", "done"); core.subtitle("c", "none"); });
  expect(notice).toHaveBeenCalledOnce();
  expect(notice).toHaveBeenCalledWith("字幕 · 已找到 2 部，1 部没有", "check");
  notice.mockClear();
  await act(async () => { core.subtitle("d", "pending"); core.subtitle("d", "done"); });
  expect(notice).toHaveBeenCalledWith("字幕 · 已找到", "check");
  notice.mockClear();
  await act(async () => { core.subtitle("e", "pending"); core.subtitle("e", "none"); });
  expect(notice).toHaveBeenCalledWith("字幕 · 没有找到", "check");
  notice.mockClear();
  await act(async () => { core.subtitle("f", "pending"); core.subtitle("f", "failed"); });
  expect(notice).toHaveBeenCalledWith("字幕 · 查找失败", "alert");
  notice.mockClear();
  await act(async () => { core.subtitle("g", "pending"); core.subtitle("h", "pending"); core.subtitle("g", "done"); core.subtitle("h", "failed"); });
  expect(notice).toHaveBeenCalledWith("字幕 · 已找到 1 部，1 部失败", "alert");
});

it("lc104_old_subtitle_states_say_nothing", async () => {
  const { store, notice } = await setup();
  await act(async () => { await store.actions.refreshSubtitleStatus(["old"]); });
  expect(store.getState().subtitleStates.old?.state).toBe("done");
  expect(notice).not.toHaveBeenCalled();
});

it("lc104_no_notice_on_the_page_of_the_look_up", async () => {
  const { core, notice } = await setup(true);
  await act(async () => { core.subtitle("a", "pending"); core.subtitle("a", "done"); });
  expect(notice).not.toHaveBeenCalled();
});

it("lc104_no_notice_without_focus", async () => {
  const { core, notice } = await setup(false, false);
  await act(async () => { core.subtitle("a", "pending"); core.subtitle("a", "done"); });
  expect(notice).not.toHaveBeenCalled();
});

it("lc104_settings_describe_scrape_and_subtitle_notices", () => {
  expect(zhCN.settings.notifications.taskCompletedDesc).toBe("上传、云下载、刮削和字幕查找结束时通知。");
  expect(zhCN.settings.notifications.taskFailedDesc).toBe("传输、刮削或字幕查找出错时通知。");
  expect(zhCN.settings.keyTitles["notifications.task_completed"]).toContain("刮削和字幕");
  expect(zhCN.settings.keyTitles["notifications.task_failed"]).toContain("刮削或字幕");
});
