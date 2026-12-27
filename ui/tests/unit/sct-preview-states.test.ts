import { afterEach, describe, expect, it, vi } from "vitest";
import { createSyntheticLibrary } from "../../preview/scenarios/library";
import { parsePreviewSwitches } from "../../preview/scenarios/switches";
import type { ScrapeEvent, WriteProgress } from "../../src/domain/library";

const session = { expectedSessionId: "session" };
const make = (state: string) => createSyntheticLibrary((id) => id, parsePreviewSwitches(new URLSearchParams({ scrape: state })));
const status = (port: ReturnType<typeof make>) => port.scrapeStatus({ ...session, jobId: null });
const results = (port: ReturnType<typeof make>, cursor?: string | null) => port.scrapeResults({ ...session, jobId: "preview-scrape", cursor, limit: 500 });
const commit = (port: ReturnType<typeof make>, folderIds: string[]) => port.scrapeCommit({ ...session, jobId: "preview-scrape", folderIds, overwriteCover: false, withSubtitles: false });

afterEach(() => { vi.useRealTimers(); delete globalThis.__previewScrape; });

describe("SCT preview states", () => {
  it("sct_running emits stages and nine outcomes, then releases the final three", async () => {
    vi.useFakeTimers();
    const port = make("running");
    const events: ScrapeEvent[] = [];
    await port.onScrapeProgress((event) => events.push(event));
    expect(await status(port)).toMatchObject({ total: 12, done: 0, waiting: 12 });
    await vi.advanceTimersByTimeAsync(3600);
    expect(await status(port)).toMatchObject({ done: 9, waiting: 3 });
    expect(events.filter((event) => "stage" in event)).toHaveLength(9);
    globalThis.__previewScrape?.finish();
    await vi.advanceTimersByTimeAsync(1200);
    expect(await status(port)).toMatchObject({ done: 12, waiting: 0 });
    expect((await results(port)).rows).toHaveLength(12);
  });

  it("sct_waiting restores all outcome and cover variants and supports choice", async () => {
    const port = make("waiting");
    expect(await status(port)).toMatchObject({ total: 13, done: 13, matched: 7, waiting: 0 });
    const rows = (await results(port)).rows;
    expect(rows.filter((row) => row.outcome.kind === "ambiguous")).toHaveLength(2);
    expect(rows.filter((row) => row.outcome.kind === "not_found")).toHaveLength(2);
    expect(rows.filter((row) => row.refusedBy === "jav_db")).toHaveLength(1);
    expect(rows.slice(0, 4).map((row) => row.outcome.kind === "matched" && row.outcome.value.cover)).toEqual(["no_official_cover", "cover_unreachable", "jav_db_clean", "jav_db_marked"]);
    const pictures = await port.candidatePictures({ ...session, jobId: "preview-scrape", folderId: rows[7]!.folderId });
    expect(pictures.pictures).toHaveLength(2);
    expect(pictures.pictures[0]?.candidateId).toBe("one");
    expect(pictures.pictures[0]?.url).toMatch(/^data:image\/svg\+xml/);
    expect(pictures.pictures[1]).toEqual({ candidateId: "two", url: null });
    expect(await port.workLength({ ...session, folderId: rows[7]!.folderId })).toEqual({ minutes: 121 });
    await port.scrapeChoose({ ...session, jobId: "preview-scrape", folderId: rows[7]!.folderId, candidateId: "two" });
    expect((await results(port)).rows[7]?.outcome.kind).toBe("matched");
    expect((await port.workDetails({ ...session, folderIds: [rows[0]!.folderId] }))[0]?.title).toContain("影库示例作品");
  });

  it("sct_writing resolves each commit after timed write progress", async () => {
    vi.useFakeTimers();
    const port = make("writing");
    expect((await status(port)).matched).toBe(25);
    const events: WriteProgress[] = [];
    await port.onWriteProgress((event) => events.push(event));
    const pending = commit(port, ["sct-work-1", "sct-work-2"]);
    await vi.advanceTimersByTimeAsync(300);
    expect(events.filter((event) => event.step === "done")).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(300);
    await pending;
    expect(events.filter((event) => event.step === "done")).toHaveLength(2);
  });

  it("sct_writeRefused refuses a whole group before any write", async () => {
    const port = make("writeRefused");
    await status(port);
    const events: WriteProgress[] = [];
    await port.onWriteProgress((event) => events.push(event));
    await expect(commit(port, ["sct-work-1", "sct-work-refused"])).rejects.toMatchObject({ code: "permission_denied" });
    await expect(commit(port, ["sct-work-refused"])).rejects.toMatchObject({ code: "permission_denied" });
    expect(events).toHaveLength(0);
    expect((await results(port)).rows).toHaveLength(4);
    await commit(port, ["sct-work-1"]);
    expect(events.at(-1)?.step).toBe("done");
  });

  it("sct_unfinished retries one write, retains a second failure and discards the third", async () => {
    const port = make("unfinished");
    const ops = await port.writeOpsList(session);
    expect(new Set(ops.map((op) => op.error)).size).toBe(3);
    await port.writeRetry({ ...session, opId: ops[0]!.opId });
    await expect(port.writeRetry({ ...session, opId: ops[1]!.opId })).rejects.toMatchObject({ code: "permission_denied" });
    await port.writeDiscard({ ...session, opId: ops[2]!.opId });
    expect(await port.writeOpsList(session)).toHaveLength(1);
  });

  it("sct_space writes two before leaving two unfinished", async () => {
    vi.useFakeTimers();
    const port = make("space");
    await status(port);
    const pending = commit(port, ["sct-work-1", "sct-work-2", "sct-work-3", "sct-work-4"]);
    const rejected = expect(pending).rejects.toMatchObject({ code: "drive_space_full" });
    await vi.advanceTimersByTimeAsync(900);
    await rejected;
    expect((await port.writeOpsList(session)).map((op) => op.error)).toEqual(["drive_space_full", "drive_space_full"]);
    expect((await results(port)).rows).toHaveLength(0);
  });

  it("sct_many reads all 2879 results in pages of 500", async () => {
    const port = make("many");
    expect(await status(port)).toMatchObject({ total: 2879, done: 2879 });
    let cursor: string | null = null;
    const sizes: number[] = [];
    do { const page = await results(port, cursor); sizes.push(page.rows.length); cursor = page.nextCursor; } while (cursor);
    expect(sizes).toEqual([500, 500, 500, 500, 500, 379]);
  });

  it("sct_empty has neither lookup nor unfinished writes", async () => {
    const port = make("empty");
    await expect(status(port)).rejects.toMatchObject({ code: "operation_not_found" });
    expect(await port.writeOpsList(session)).toEqual([]);
    expect(await port.writeOpsList({ expectedSessionId: "other" })).toEqual([]);
  });
});
