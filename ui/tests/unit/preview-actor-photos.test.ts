// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryActorPhotoProgress } from "../../src/domain/library";
import { createSyntheticLibrary } from "../../preview/scenarios/library";

const session = { expectedSessionId: "s" };

async function open(mode?: "closed" | "failed") {
  const port = createSyntheticLibrary((id) => id, { actorPhotoDelayMs: 100, ...(mode ? { actorPhotos: mode } : {}) });
  await port.rootsImport({ ...session, folderIds: ["lib-root-a", "lib-root-b"], contentKind: "jav" });
  const events: LibraryActorPhotoProgress[] = [];
  await port.onActorPhotosProgress!((event) => { events.push(event); });
  return { port, events, start: (requestId: string) => port.actorPhotosStart({ ...session, requestId }) };
}

const missing = async (port: Awaited<ReturnType<typeof open>>["port"]) =>
  (await port.entitiesPage({ ...session, kind: "actor", sort: "count", query: null, limit: 1 })).missingPhotos;

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

describe("Review UI-B U7: the preview answers like the host", () => {
  it("refuses another start while a run is open and gives the same job for the same request", async () => {
    const { port, start } = await open();
    const first = await start("a");
    expect(first.total).toBe(3);
    await expect(start("b")).rejects.toMatchObject({ code: "request_conflict" });
    expect(await start("a")).toEqual(first);
    await port.actorPhotosCancel({ ...session, jobId: first.jobId });
    // Cancelled but not ended: the slot is still taken.
    await expect(start("c")).rejects.toMatchObject({ code: "request_conflict" });
  });

  it("ends a cancelled run with a stopped event a moment later and keeps what was found", async () => {
    const { port, events, start } = await open();
    const { jobId } = await start("a");
    await vi.advanceTimersByTimeAsync(100);
    await port.actorPhotosCancel({ ...session, jobId });
    expect(events.at(-1)?.state).toBe("running");
    await vi.advanceTimersByTimeAsync(1_000);
    expect(events.at(-1)).toMatchObject({ jobId, state: "stopped", done: 1, found: 1, later: 2, remaining: 2, total: 3 });
    expect(await missing(port)).toBe(2);
    expect((await start("b")).total).toBe(2);
  });

  it("names every photo once", async () => {
    const { port, events, start } = await open();
    await start("a");
    await vi.advanceTimersByTimeAsync(1_000);
    expect(events.at(-1)?.state).toBe("done");
    const named = events.flatMap((event) => event.changed.map((change) => change.entityId));
    expect(named).toHaveLength(2);
    expect(new Set(named).size).toBe(2);
    expect(await missing(port)).toBe(0);
    expect((await start("b")).total).toBe(0);
  });
});
