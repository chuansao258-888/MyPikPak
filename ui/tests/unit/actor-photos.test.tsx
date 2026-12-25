// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import fs from "node:fs";
import path from "node:path";
import { useMemo } from "react";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Thumb } from "../../src/components/Thumb";
import { ActorGrid } from "../../src/features/library/components/ActorGrid";
import { EntityHeader } from "../../src/features/library/components/EntityHeader";
import { EntitySegment } from "../../src/features/library/components/EntitySegment";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import { actorPhotoSource, addSessionPhotos, withSessionPhotos } from "../../src/features/library/domain/actorPhoto";
import { useActorPhotoRun } from "../../src/features/library/hooks/useActorPhotoRun";
import { useActorPhotos } from "../../src/features/library/hooks/useActorPhotos";
import { useEntities } from "../../src/features/library/hooks/useEntities";
import { sameEntity } from "../../src/features/library/hooks/useWorkRoute/stack";
import type { LibraryActorPhotoProgress, LibraryEntity, LibraryPort, LibraryWorkDetail } from "../../src/domain/library";
import { zhCN } from "../../src/locales/zh-CN";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const UI_ROOT = path.resolve(import.meta.dirname, "..", "..");
const readUi = (rel: string) => fs.readFileSync(path.join(UI_ROOT, rel), "utf8");

const actor = (id: number, name: string, extra: Partial<LibraryEntity> = {}): LibraryEntity => ({
  entityId: id, kind: "actor", name, count: 4, avatarEntryId: null, recentFolderIds: [], ...extra,
});

function progress(overrides: Partial<LibraryActorPhotoProgress>): LibraryActorPhotoProgress {
  return {
    sessionId: "s", jobId: "j1", done: 0, total: 3, found: 0, remaining: 3,
    javdbClosed: false, state: "running", changed: [], ...overrides,
  };
}

describe("APH-R1 actor photo order", () => {
  it("local photo wins over cloud avatar and letter, cloud before letter", () => {
    const photoUrls = new Map([[1, "photo:1"]]);
    const thumbnailUrls = new Map([["avatar-1", "cloud:1"], ["avatar-2", "cloud:2"]]);
    expect(actorPhotoSource({ entityId: 1, avatarEntryId: "avatar-1", photoAt: 10 }, photoUrls, thumbnailUrls))
      .toEqual({ kind: "photo", url: "photo:1" });
    expect(actorPhotoSource({ entityId: 2, avatarEntryId: "avatar-2", photoAt: null }, photoUrls, thumbnailUrls))
      .toEqual({ kind: "cloud", url: "cloud:2" });
    expect(actorPhotoSource({ entityId: 3, avatarEntryId: null, photoAt: null }, photoUrls, thumbnailUrls))
      .toEqual({ kind: "letter" });
    // With photoAt set the cloud avatar is not used while the local photo has no address yet.
    expect(actorPhotoSource({ entityId: 4, avatarEntryId: "avatar-4", photoAt: 20 }, photoUrls, new Map([["avatar-4", "cloud:4"]])))
      .toEqual({ kind: "letter" });
  });

  it("actor grid, entity header and metadata render photo, cloud and letter in that order", () => {
    const photoUrls = new Map([[101, "photo:101"]]);
    const thumbnails = new Map([["cloud-102", "cloud:102"]]);
    const grid = render(<ActorGrid
      items={[
        actor(101, "甲", { avatarEntryId: "cloud-101", photoAt: 5 }),
        actor(102, "乙", { avatarEntryId: "cloud-102" }),
        actor(103, "丙"),
      ]}
      thumbnailUrls={thumbnails}
      photoUrls={photoUrls}
      onOpen={vi.fn()}
    />);
    expect(grid.container.querySelector('[data-entity-id="101"] .mp-lib-avatar img')?.getAttribute("src")).toBe("photo:101");
    expect(grid.container.querySelector('[data-entity-id="102"] .mp-lib-avatar img')?.getAttribute("src")).toBe("cloud:102");
    expect(grid.container.querySelector('[data-entity-id="103"] .mp-lib-avatar')).toHaveTextContent("丙");
    grid.unmount();

    const header = render(<EntityHeader
      entity={actor(101, "甲", { avatarEntryId: "cloud-101", photoAt: 5 })}
      count={4}
      thumbnailUrls={thumbnails}
      photoUrls={photoUrls}
      trail={[]}
      onTrail={vi.fn()}
    />);
    expect(header.container.querySelector(".mp-lib-entity-header .mp-lib-avatar img")?.getAttribute("src")).toBe("photo:101");
    header.unmount();

    const detail: LibraryWorkDetail = {
      folderId: "w", code: "ABP-1", manualCode: null, title: "作品", originalTitle: null, releaseDate: null,
      runtimeMin: null, rating: null, plot: null, source: null, state: "scraped",
      actors: [
        { entityId: 101, name: "甲", avatarEntryId: "cloud-101", photoAt: 5 },
        { entityId: 102, name: "乙", avatarEntryId: "cloud-102" },
      ],
      directors: [], tags: [], series: null, studio: null, label: null,
    };
    const meta = render(<MetadataSection
      detail={detail}
      subtitleCount={0}
      subtitleNames={[]}
      thumbnailUrls={thumbnails}
      photoUrls={photoUrls}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }}
      sessionId="s"
      onOpenEntity={vi.fn()}
      onOpenTag={vi.fn()}
    />);
    const people = meta.container.querySelectorAll(".mp-lib-person");
    expect(people[0]?.querySelector("img")?.getAttribute("src")).toBe("photo:101");
    expect(people[1]?.querySelector("img")?.getAttribute("src")).toBe("cloud:102");
  });
});

describe("useActorPhotos address hook", () => {
  it("asks only for visible actors with photoAt and drops actors seen again for re-asking", async () => {
    const actorPhotoUrls = vi.fn(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) =>
      entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}:${calls}` })));
    let calls = 0;
    actorPhotoUrls.mockImplementation(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) => {
      calls += 1;
      return entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}:${calls}` }));
    });
    const port = { actorPhotoUrls } as unknown as LibraryPort;
    const { result, rerender } = renderHook(({ actors }) => useActorPhotos({ port, sessionId: "s", actors }), {
      initialProps: { actors: [actor(1, "甲", { photoAt: 10 }), actor(2, "乙"), actor(3, "丙", { photoAt: 30 })] },
    });
    await waitFor(() => expect(result.current.photoUrls.get(1)).toBe("photo:1:1"));
    expect(result.current.photoUrls.get(3)).toBe("photo:3:1");
    expect(actorPhotoUrls).toHaveBeenCalledWith({ expectedSessionId: "s", entityIds: [1, 3] });

    // A new photoAt gets a new address.
    rerender({ actors: [actor(1, "甲", { photoAt: 11 })] });
    await waitFor(() => expect(result.current.photoUrls.get(1)).toBe("photo:1:2"));
    expect(actorPhotoUrls).toHaveBeenLastCalledWith({ expectedSessionId: "s", entityIds: [1] });

    // Leaving the visible set drops the address; shown again, it is asked again.
    rerender({ actors: [] });
    await waitFor(() => expect(result.current.photoUrls.size).toBe(0));
    rerender({ actors: [actor(1, "甲", { photoAt: 11 })] });
    await waitFor(() => expect(result.current.photoUrls.get(1)).toBe("photo:1:3"));
  });

  it("splits more than 100 visible actors into batches of at most 100", async () => {
    const actorPhotoUrls = vi.fn(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) =>
      entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}` })));
    const port = { actorPhotoUrls } as unknown as LibraryPort;
    const actors = Array.from({ length: 150 }, (_, index) => actor(1000 + index, `演员${index}`, { photoAt: 1 }));
    const { result } = renderHook(() => useActorPhotos({ port, sessionId: "s", actors }));
    await waitFor(() => expect(result.current.photoUrls.size).toBe(150));
    expect(actorPhotoUrls).toHaveBeenCalledTimes(2);
    for (const [input] of actorPhotoUrls.mock.calls) expect(input.entityIds.length).toBeLessThanOrEqual(100);
  });
});

describe("Review UI-B U9: an address request that fails", () => {
  const photoAt = 10;
  const settle = (ms = 0) => act(async () => { await vi.advanceTimersByTimeAsync(ms); });
  const hook = (actorPhotoUrls: LibraryPort["actorPhotoUrls"], ids = [1, 2]) => renderHook(({ shown }) => useActorPhotos({
    port: { actorPhotoUrls } as unknown as LibraryPort, sessionId: "s", actors: shown,
  }), { initialProps: { shown: ids.map((id) => actor(id, `演员${id}`, { photoAt })) } });

  it("says so at once, asks one more time after 2 s and then shows the photo", async () => {
    vi.useFakeTimers();
    const actorPhotoUrls = vi.fn(async ({ entityIds }: { entityIds: number[] }) => entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}` })));
    actorPhotoUrls.mockRejectedValueOnce({ code: "network_failed" });
    const { result } = hook(actorPhotoUrls);
    expect(result.current.photoUrls.has(1)).toBe(false);
    await settle();
    expect([...result.current.photoUrls]).toEqual([[1, null], [2, null]]);
    await settle(1_900);
    expect(actorPhotoUrls).toHaveBeenCalledTimes(1);
    await settle(200);
    expect(actorPhotoUrls).toHaveBeenCalledTimes(2);
    expect([...result.current.photoUrls]).toEqual([[1, "photo:1"], [2, "photo:2"]]);
  });

  it("repeats once only, and only for the addresses that did not come", async () => {
    vi.useFakeTimers();
    const actorPhotoUrls = vi.fn(async (_input: { expectedSessionId: string; entityIds: number[] }) => [{ entityId: 1, url: "photo:1" }]);
    const { result } = hook(actorPhotoUrls);
    await settle();
    expect([...result.current.photoUrls]).toEqual([[1, "photo:1"], [2, null]]);
    await settle(60_000);
    expect(actorPhotoUrls.mock.calls.map(([input]) => input.entityIds)).toEqual([[1, 2], [2]]);
    expect(result.current.photoUrls.get(2)).toBeNull();
  });

  it("does not repeat for an actor that has left the screen, and asks again when it is back", async () => {
    vi.useFakeTimers();
    const actorPhotoUrls = vi.fn(async (_input: { expectedSessionId: string; entityIds: number[] }) => [] as { entityId: number; url: string }[]);
    const { rerender } = hook(actorPhotoUrls, [1]);
    await settle();
    rerender({ shown: [] });
    await settle(60_000);
    expect(actorPhotoUrls).toHaveBeenCalledTimes(1);
    rerender({ shown: [actor(1, "演员1", { photoAt })] });
    await settle();
    expect(actorPhotoUrls).toHaveBeenCalledTimes(2);
  });

  it("V5: another actor under the same id and photo time does not get the address of the first one", async () => {
    vi.useFakeTimers();
    const actorPhotoUrls = vi.fn(async (_input: { expectedSessionId: string; entityIds: number[] }) => [{ entityId: 7, url: "photo:X" }]);
    const { result, rerender } = renderHook(({ name }) => useActorPhotos({
      port: { actorPhotoUrls } as unknown as LibraryPort, sessionId: "s", actors: useMemo(() => [actor(7, name, { photoAt })], [name]),
    }), { initialProps: { name: "X" } });
    await settle();
    expect(result.current.photoUrls.get(7)).toBe("photo:X");
    // The host checks the name as well: it has no photo for Y.
    actorPhotoUrls.mockResolvedValue([]);
    rerender({ name: "Y" });
    expect(result.current.photoUrls.get(7)).toBeUndefined();
    await settle();
    expect(actorPhotoUrls).toHaveBeenCalledTimes(2);
    expect(result.current.photoUrls.get(7)).toBeNull();
  });

  it("V6: an address whose picture fails is asked for again, once per showing", async () => {
    vi.useFakeTimers();
    let handles = 0;
    const actorPhotoUrls = vi.fn(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) => { handles += 1; return entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}:${handles}` })); });
    const { result, rerender } = hook(actorPhotoUrls);
    await settle();
    act(() => result.current.dropPhotoUrl("photo:1:1"));
    // The letter stands until the new address is there; the neighbour keeps its own.
    expect(result.current.photoUrls.get(1)).toBeUndefined();
    await settle();
    expect([...result.current.photoUrls]).toEqual([[1, "photo:1:2"], [2, "photo:2:1"]]);
    act(() => result.current.dropPhotoUrl("photo:1:1"));
    expect(result.current.photoUrls.get(1)).toBe("photo:1:2");
    // The new one fails too: cloud photo or letter, and no endless asking.
    act(() => result.current.dropPhotoUrl("photo:1:2"));
    await settle(60_000);
    expect(result.current.photoUrls.get(1)).toBeNull();
    expect(actorPhotoUrls).toHaveBeenCalledTimes(2);
    // The next showing starts anew.
    rerender({ shown: [] });
    rerender({ shown: [actor(1, "演员1", { photoAt })] });
    await settle();
    act(() => result.current.dropPhotoUrl("photo:1:3"));
    await settle();
    expect(result.current.photoUrls.get(1)).toBe("photo:1:4");
  });

  it("V6: another page is a new showing, also when the grid under it keeps its addresses", async () => {
    vi.useFakeTimers();
    let handles = 0;
    const actorPhotoUrls = vi.fn(async (_input: { expectedSessionId: string; entityIds: number[] }) => [{ entityId: 1, url: `photo:${++handles}` }]);
    const actors = [actor(1, "甲", { photoAt })];
    const { result, rerender } = renderHook(({ shownIn }) => useActorPhotos({ port: { actorPhotoUrls } as unknown as LibraryPort, sessionId: "s", actors, shownIn }), {
      initialProps: { shownIn: "grid" },
    });
    await settle();
    for (const url of ["photo:1", "photo:2"]) { act(() => result.current.dropPhotoUrl(url)); await settle(); }
    expect(result.current.photoUrls.get(1)).toBeNull();
    rerender({ shownIn: "actor" });
    await settle();
    expect(result.current.photoUrls.get(1)).toBe("photo:3");
    // Without a failure a new page asks for nothing (U10).
    rerender({ shownIn: "grid" });
    await settle();
    expect(actorPhotoUrls).toHaveBeenCalledTimes(3);
    expect(result.current.photoUrls.get(1)).toBe("photo:3");
  });

  it("gives way to the cloud photo, then to the letter", () => {
    const failed = new Map([[1, null]]);
    expect(actorPhotoSource({ entityId: 1, avatarEntryId: "a", photoAt }, failed, new Map([["a", "cloud:1"]]))).toEqual({ kind: "cloud", url: "cloud:1" });
    expect(actorPhotoSource({ entityId: 1, avatarEntryId: null, photoAt }, failed, new Map())).toEqual({ kind: "letter" });
  });
});

describe("useActorPhotoRun", () => {
  /** hostMissing: what the host answers when the count is read after the run. */
  function setup(missing = 3, startResult: Promise<{ jobId: string; total: number }> = Promise.resolve({ jobId: "j1", total: missing }), hostMissing = 3) {
    let handler: ((event: LibraryActorPhotoProgress) => void) | undefined;
    const calls = {
      start: vi.fn(() => startResult),
      cancel: vi.fn(async () => undefined),
      onChanged: vi.fn(),
      onMissingChange: vi.fn(),
    };
    const port = {
      entitiesPage: vi.fn(async () => ({ items: [], nextCursor: null, total: 9, missingPhotos: hostMissing })),
      actorPhotosStart: calls.start,
      actorPhotosCancel: calls.cancel,
      onActorPhotosProgress: vi.fn(async (fn: (event: LibraryActorPhotoProgress) => void) => {
        handler = fn;
        return () => { handler = undefined; };
      }),
    } as unknown as LibraryPort;
    const hook = renderHook(() => useActorPhotoRun({
      port, sessionId: "s", missingPhotos: missing,
      onChanged: calls.onChanged, onMissingChange: calls.onMissingChange,
    }));
    return { hook, calls, emit: (event: LibraryActorPhotoProgress) => act(() => handler?.(event)) };
  }

  it("starts optimistically in the same frame and rolls back on a refused start", async () => {
    let rejectStart: (reason: Error) => void = () => {};
    const startResult = new Promise<{ jobId: string; total: number }>((_resolve, reject) => { rejectStart = reject; });
    const { hook, calls } = setup(3, startResult);
    act(() => hook.result.current.start());
    expect(hook.result.current.running).toBe(true);
    expect(zhCN.library.actorPhotos.running(hook.result.current.done, hook.result.current.total)).toBe("正在获取头像 0 / 3");
    expect(calls.start).toHaveBeenCalledWith({ expectedSessionId: "s", requestId: expect.any(String) });
    await act(async () => { rejectStart(new Error("request_conflict")); await Promise.resolve(); });
    await waitFor(() => expect(hook.result.current.running).toBe(false));
    expect(hook.result.current.notice).toBeNull();
    expect(hook.result.current.error).not.toBe("");
  });

  it("patches rows by entity id from changed, shows the found text, then hides it after 6 s", async () => {
    vi.useFakeTimers();
    const { hook, calls, emit } = setup(3, undefined, 0);
    act(() => hook.result.current.start());
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    expect(hook.result.current.running).toBe(true);
    await emit(progress({ done: 1, found: 1, remaining: 2, state: "running", changed: [{ entityId: 104, photoAt: 900 }] }));
    expect(calls.onChanged).toHaveBeenLastCalledWith([{ entityId: 104, photoAt: 900 }]);
    expect(hook.result.current.done).toBe(1);
    await emit(progress({ done: 3, found: 2, remaining: 1, state: "done", changed: [{ entityId: 104, photoAt: 900 }, { entityId: 108, photoAt: 901 }] }));
    expect(hook.result.current.running).toBe(false);
    expect(hook.result.current.notice).toEqual({ kind: "found", found: 2, remaining: 1 });
    // U1: hidden until the host has answered, then the count of the host.
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    expect(calls.onMissingChange.mock.calls).toEqual([[null], [0]]);
    expect(zhCN.library.actorPhotos.found(2, 1)).toBe("找到 2 位，1 位没有照片");
    act(() => { vi.advanceTimersByTime(6000); });
    expect(hook.result.current.notice).toBeNull();
  });

  it("keeps the button after a closed JavDB door and after a failure", async () => {
    const closed = setup(3, undefined, 1);
    act(() => closed.hook.result.current.start());
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    await closed.emit(progress({ done: 3, found: 1, remaining: 2, javdbClosed: true, state: "done" }));
    expect(closed.hook.result.current.notice).toEqual({ kind: "closed", remaining: 2 });
    // One of the two was asked everywhere and has no photo: only the host can know that.
    await waitFor(() => expect(closed.calls.onMissingChange).toHaveBeenLastCalledWith(1));
    expect(zhCN.library.actorPhotos.javdbClosed(2)).toBe("JavDB 暂时限制访问，其余 2 位请稍后再试");

    const failed = setup();
    act(() => failed.hook.result.current.start());
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    await failed.emit(progress({ done: 1, found: 0, remaining: 3, state: "failed" }));
    expect(failed.hook.result.current.running).toBe(false);
    expect(failed.hook.result.current.notice).toEqual({ kind: "failed" });
    await waitFor(() => expect(failed.calls.onMissingChange).toHaveBeenLastCalledWith(3));
    expect(zhCN.library.actorPhotos.failed).toBe("来源暂时无法访问，已停止");
  });

  it("stop cancels the job in the same frame", async () => {
    const { hook, calls } = setup();
    act(() => hook.result.current.start());
    await act(async () => { await Promise.resolve(); await Promise.resolve(); });
    act(() => hook.result.current.stop());
    expect(hook.result.current.running).toBe(false);
    expect(calls.cancel).toHaveBeenCalledWith({ expectedSessionId: "s", jobId: "j1" });
  });
});

describe("actor rows and button states", () => {
  it("withSessionPhotos changes only the named rows and never goes back to an older photo", () => {
    const rows = [actor(101, "甲"), actor(104, "丁", { photoAt: null }), actor(105, "戊")];
    const photos = addSessionPhotos(new Map(), [{ entityId: 104, photoAt: 900 }]);
    const next = withSessionPhotos(rows, photos);
    expect(next[0]).toBe(rows[0]);
    expect(next[2]).toBe(rows[2]);
    expect(next[1]?.photoAt).toBe(900);
    expect(withSessionPhotos(next, photos)).toBe(next);
    expect(addSessionPhotos(photos, [{ entityId: 104, photoAt: 900 }])).toBe(photos);
    expect(withSessionPhotos([actor(104, "丁", { photoAt: 950 })], photos)[0]?.photoAt).toBe(950);
  });

  it("sameEntity notices a new photoAt so the entity page follows the patched row", () => {
    expect(sameEntity(actor(101, "甲", { photoAt: 10 }), actor(101, "甲", { photoAt: 10 }))).toBe(true);
    expect(sameEntity(actor(101, "甲", { photoAt: 10 }), actor(101, "甲", { photoAt: 11 }))).toBe(false);
  });

  it("shows the button only while actors are missing and renders running and end states", () => {
    const base = {
      segment: "actors" as const,
      items: [actor(101, "甲")],
      total: 1,
      query: "",
      sort: "count" as const,
      onQuery: vi.fn(),
      onSort: vi.fn(),
      loading: false,
      loaded: true,
      error: "",
      onRetry: vi.fn(),
      thumbnailUrls: new Map<string, string>(),
      coverFor: () => undefined,
      onOpen: vi.fn(),
      onOpenTag: vi.fn(),
      onRenameTag: vi.fn(),
      onDeleteTag: vi.fn(),
    };
    const run = (overrides: Partial<{ running: boolean; stopping: boolean; done: number; total: number; notice: null | { kind: "found"; found: number; remaining: number } | { kind: "closed"; remaining: number } | { kind: "failed" } }> = {}) => ({
      running: false, stopping: false, done: 0, total: 0, notice: null, error: "", start: vi.fn(), stop: vi.fn(), ...overrides,
    });
    const first = render(<EntitySegment {...base} missingPhotos={null} actorPhotoRun={run()} />);
    expect(screen.queryByRole("button", { name: "获取头像" })).toBeNull();
    first.unmount();

    const second = render(<EntitySegment {...base} missingPhotos={3} actorPhotoRun={run()} />);
    expect(screen.getByRole("button", { name: "获取头像" })).toBeInTheDocument();
    second.unmount();

    const running = render(<EntitySegment {...base} missingPhotos={3} actorPhotoRun={run({ running: true, done: 1, total: 3 })} />);
    expect(screen.getByRole("status")).toHaveTextContent("正在获取头像 1 / 3");
    expect(screen.getByRole("button", { name: "停止" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "获取头像" })).toBeNull();
    running.unmount();

    const found = render(<EntitySegment {...base} missingPhotos={0} actorPhotoRun={run({ notice: { kind: "found", found: 2, remaining: 1 } })} />);
    expect(screen.getByRole("status")).toHaveTextContent("找到 2 位，1 位没有照片");
    found.unmount();

    const closed = render(<EntitySegment {...base} missingPhotos={2} actorPhotoRun={run({ notice: { kind: "closed", remaining: 2 } })} />);
    expect(screen.getByRole("status")).toHaveTextContent("JavDB 暂时限制访问，其余 2 位请稍后再试");
    closed.unmount();

    const failed = render(<EntitySegment {...base} missingPhotos={2} actorPhotoRun={run({ notice: { kind: "failed" } })} />);
    expect(screen.getByRole("status")).toHaveTextContent("来源暂时无法访问，已停止");
    failed.unmount();

    // After the closed-door text ends the button is back because actors are still missing.
    const back = render(<EntitySegment {...base} missingPhotos={2} actorPhotoRun={run()} />);
    expect(screen.getByRole("button", { name: "获取头像" })).toBeInTheDocument();
    back.unmount();
  });

  it("U12: every state stands directly behind the search field, before the result count and the selection, with a text that can be cut", () => {
    const base = {
      segment: "actors" as const, items: [actor(101, "甲")], total: 1, query: "甲", sort: "count" as const, onQuery: vi.fn(), onSort: vi.fn(),
      loading: false, loaded: true, error: "", onRetry: vi.fn(), thumbnailUrls: new Map<string, string>(), coverFor: () => undefined,
      onOpen: vi.fn(), onOpenTag: vi.fn(), onRenameTag: vi.fn(), onDeleteTag: vi.fn(), missingPhotos: 3,
    };
    const idle = { running: false, stopping: false, done: 0, total: 0, notice: null, error: "", start: vi.fn(), stop: vi.fn() };
    const view = render(<EntitySegment {...base} actorPhotoRun={idle} />);
    fireEvent.click(view.container.querySelector(".mp-lib-actor")!);
    const texts: string[] = [];
    for (const state of [{}, { running: true, done: 1, total: 3 }, { notice: { kind: "found" as const, found: 2, remaining: 1 } },
      { notice: { kind: "closed" as const, remaining: 2 } }, { notice: { kind: "failed" as const } }]) {
      view.rerender(<EntitySegment {...base} actorPhotoRun={{ ...idle, ...state }} />);
      const row = view.container.querySelector(".mp-library-entity-tools")!;
      const at = (selector: string) => [...row.children].findIndex((node) => node.matches(selector) || node.querySelector(selector));
      expect(at(".mp-lib-photo-slot")).toBe(at(".mp-library-entity-search") + 1);
      expect(at(".mp-library-entity-total")).toBe(at(".mp-lib-photo-slot") + 1);
      expect(at(".mp-lib-entity-selection-action")).toBeGreaterThan(at(".mp-library-entity-total"));
      const text = row.querySelector(".mp-lib-photo-slot [role=status]");
      if (text) {
        expect(text).toHaveClass("mp-text-truncate");
        expect(text).toHaveAttribute("title", text.textContent);
        texts.push(text.textContent!);
      }
    }
    expect(texts).toHaveLength(4);
  });

  it("useEntities carries missingPhotos from the first actor page", async () => {
    const port = {
      entitiesPage: vi.fn(async () => ({ items: [actor(101, "甲")], nextCursor: null, total: 1, missingPhotos: 3 })),
    } as unknown as LibraryPort;
    const { result } = renderHook(() => useEntities(port, "s", "actor", "count", true));
    await waitFor(() => expect(result.current.items).toHaveLength(1));
    expect(result.current.missingPhotos).toBe(3);
  });
});

describe("Thumb placeholder and avatar crop", () => {
  it("shows the placeholder until the picture is loaded and uses the shared avatar crop", () => {
    const view = render(
      <Thumb src="photo:1" kind="avatar" placeholder={<span data-testid="placeholder">甲</span>} fallback={<span>甲</span>} />,
    );
    expect(screen.getByTestId("placeholder")).toBeInTheDocument();
    const img = view.container.querySelector("img")!;
    expect(img.style.opacity).toBe("0");
    fireEvent.load(img);
    expect(screen.queryByTestId("placeholder")).toBeNull();
    expect(img.style.opacity).toBe("1");
    expect(view.container.querySelector(".mp-thumb")).toHaveClass("mp-thumb--avatar");

    const css = readUi("src/components/styles/components/thumb.css");
    expect(css).toMatch(/\.mp-thumb--avatar\s+\.mp-thumb-img\s*\{[^}]*object-position:\s*50%\s+20%/);
    expect(readUi("src/features/library/library-entities.css")).not.toContain("object-position");
  });

  it("actor grid shows the initial as placeholder until the local photo loads", () => {
    const view = render(<ActorGrid
      items={[actor(101, "甲", { photoAt: 10 })]}
      thumbnailUrls={new Map()}
      photoUrls={new Map([[101, "photo:101"]])}
      onOpen={vi.fn()}
    />);
    const avatar = view.container.querySelector(".mp-lib-avatar")!;
    expect(avatar.querySelector(".mp-thumb-placeholder")).toHaveTextContent("甲");
    fireEvent.load(avatar.querySelector("img")!);
    expect(avatar.querySelector(".mp-thumb-placeholder")).toBeNull();
  });
});
