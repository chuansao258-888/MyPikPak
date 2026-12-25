// @vitest-environment jsdom
import { act, cleanup, fireEvent, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LibraryPort } from "../../src/domain/library";
import type { ActorPhotoUrls } from "../../src/features/library/domain/actorPhoto";
import { useLibraryThumbTargets } from "../../src/features/library/hooks/useLibraryThumbTargets";
import { actorPhotoHost } from "./support/actorPhotoHost";
import { flush, libraryDetail, libraryEntity, libraryWork, mountLibrary, openActor, openSegment, openWork } from "./support/libraryPage";

const source = (selector: string) => document.querySelector(`${selector} .mp-lib-avatar, ${selector}.mp-lib-avatar`)?.getAttribute("data-photo-source");
const host = (step: () => void) => act(async () => { step(); await new Promise((resolve) => { setTimeout(resolve, 0); }); });

beforeEach(() => localStorage.clear());
afterEach(cleanup);

describe("Review UI-B U6: a photo of this session reaches every place that shows the actor", () => {
  it("the cast of a work that was opened during the run", async () => {
    const fake = actorPhotoHost({ 1: "甲", 2: "乙" });
    mountLibrary([libraryWork("w1")], {
      ...fake.port as unknown as Partial<LibraryPort>,
      workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", avatarEntryId: null, photoAt: null }]),
    });
    await flush();
    await openSegment("演员");
    fireEvent.click(screen.getByRole("button", { name: "获取头像" }));
    await flush();
    await openActor(1);
    await openWork("w1");
    expect(source(".mp-lib-person")).toBe("letter");
    await host(() => { fake.store(1); fake.progress(); });
    await flush();
    expect(source(".mp-lib-person")).toBe("photo");
  });

  it("the page of an actor who was opened from a cast and is not in the loaded rows", async () => {
    const fake = actorPhotoHost({ 1: "甲", 2: "乙" });
    const page = fake.port.entitiesPage.getMockImplementation()!;
    mountLibrary([libraryWork("w1")], {
      ...fake.port as unknown as Partial<LibraryPort>,
      // Actor 2 stands behind the first page.
      entitiesPage: async (input) => { const answer = await page(input); return { ...answer, items: answer.items.filter((item) => item.entityId !== 2), nextCursor: "1", total: 2 }; },
      workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 2, name: "乙", avatarEntryId: null, photoAt: null }]),
    });
    await flush();
    await openSegment("演员");
    fireEvent.click(screen.getByRole("button", { name: "获取头像" }));
    await openSegment("作品");
    await openWork("w1");
    fireEvent.click(document.querySelector(".mp-lib-person")!);
    await flush();
    expect(source(".mp-lib-entity-header")).toBe("letter");
    await host(() => { fake.store(2); fake.progress(); });
    await flush();
    expect(source(".mp-lib-entity-header")).toBe("photo");
  });

  it("the row in the list, also when an older answer of the list comes after the photo", async () => {
    const fake = actorPhotoHost({ 1: "甲", 2: "乙" });
    mountLibrary([libraryWork("w1")], fake.port as unknown as Partial<LibraryPort>);
    await flush();
    await openSegment("演员");
    fireEvent.click(screen.getByRole("button", { name: "获取头像" }));
    await flush();
    const before = await fake.port.entitiesPage.getMockImplementation()!({ expectedSessionId: "s", kind: "actor", sort: "name", limit: 200 });
    let answer: () => void = () => undefined;
    fake.port.entitiesPage.mockImplementationOnce(() => new Promise((resolve) => { answer = () => resolve(before); }));
    fireEvent.click(document.querySelector(".mp-library-entity-tools .mp-sort-trigger, .mp-library-entity-tools .mp-sort-icon")!);
    fireEvent.click(await screen.findByText("按名称"));
    await flush();
    await host(() => { fake.store(1); fake.store(2); fake.end("done"); });
    await flush();
    await host(() => answer());
    expect(source('.mp-lib-actor[data-entity-id="1"]')).toBe("photo");
    // U1: the count of the older answer (2) does not replace the count that was read after the run (0).
    await flush(6_100);
    expect(screen.queryByRole("button", { name: "获取头像" })).toBeNull();
  }, 15_000);
});

describe("Review UI-B U9 and U10: addresses of the page", () => {
  const url = (id: string) => `cloud:${id}`;
  const failing = (photoAt: number) => {
    const actor = { avatarEntryId: "cloud-1", photoAt };
    return {
      entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲", actor)] : [], nextCursor: null, total: 1 }),
      actorPhotoUrls: async () => { throw { code: "network_failed" }; },
      workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", ...actor }]),
    } satisfies Partial<LibraryPort>;
  };

  it("without an address of the local photo the grid and the actor page show the cloud photo", async () => {
    const requestThumbnailHandles = vi.fn(async ({ entries }: { entries: { entryId: string }[] }) => entries.map(({ entryId }) => ({ entryId, url: url(entryId) })));
    mountLibrary([libraryWork("w1")], failing(5), { requestThumbnailHandles });
    await flush();
    await openSegment("演员");
    await flush(400);
    expect(source('.mp-lib-actor[data-entity-id="1"]')).toBe("cloud");
    await openActor(1);
    await flush(400);
    expect(source(".mp-lib-entity-header")).toBe("cloud");
  });

  it("the open work asks for the cloud photo of an actor as soon as the address has failed", () => {
    const onVisibleEntriesChange = vi.fn();
    const options = {
      segment: "works" as const, segmentItems: [], visibleActors: [], entries: [], summaries: {}, entity: null, thumbnailUrls: new Map<string, string>(),
      modelOnVisible: vi.fn(), summaryOnVisible: vi.fn(), summaryOnVisibleIds: vi.fn(), onVisibleEntriesChange,
      workDetail: libraryDetail("w1", [{ entityId: 1, name: "甲", avatarEntryId: "cloud-1", photoAt: 5 }]),
    };
    const { result, rerender } = renderHook((props: { selectedWork: string; photoUrls: ActorPhotoUrls }) => useLibraryThumbTargets({ ...options, ...props }), {
      initialProps: { selectedWork: "w1", photoUrls: new Map() },
    });
    const asked = () => (onVisibleEntriesChange.mock.lastCall?.[0] as { id: string }[]).map((entry) => entry.id);
    act(() => result.current.onVisibleThumbnails([]));
    expect(asked()).toEqual([]);
    rerender({ selectedWork: "w1", photoUrls: new Map([[1, null]]) });
    expect(asked()).toEqual(["cloud-1"]);
  });

  it("back from an actor page the photos of the grid are there without a new request", async () => {
    const actorPhotoUrls = vi.fn(async ({ entityIds }: { expectedSessionId: string; entityIds: number[] }) => entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}` })));
    mountLibrary([libraryWork("w1")], {
      entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲", { photoAt: 5 }), libraryEntity(2, "乙", { photoAt: 6 })] : [], nextCursor: null, total: 2 }),
      actorPhotoUrls,
    });
    await flush();
    await openSegment("演员");
    await flush();
    expect(source('.mp-lib-actor[data-entity-id="2"]')).toBe("photo");
    const calls = actorPhotoUrls.mock.calls.length;
    await openActor(1);
    fireEvent.keyDown(document.body, { key: "Escape" });
    expect(source('.mp-lib-actor[data-entity-id="2"]')).toBe("photo");
    await flush();
    expect(actorPhotoUrls).toHaveBeenCalledTimes(calls);
  });
});

describe("Review UI-B V6: the host has dropped the address meanwhile", () => {
  it.each([
    ["the grid", '.mp-lib-actor[data-entity-id="1"]', async () => {}],
    ["the actor page", ".mp-lib-entity-header", () => openActor(1)],
    ["the cast", ".mp-lib-person", async () => { await openActor(1); await openWork("w1"); }],
  ])("%s asks for a new one when the picture fails", async (_name, place, open) => {
    let handles = 0;
    const local = { avatarEntryId: null, photoAt: 5 };
    mountLibrary([libraryWork("w1")], {
      entitiesPage: async ({ kind }) => ({ items: kind === "actor" ? [libraryEntity(1, "甲", local)] : [], nextCursor: null, total: 1 }),
      actorPhotoUrls: async ({ entityIds }) => { handles += 1; return entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}:${handles}` })); },
      workDetail: async ({ folderId }) => libraryDetail(folderId, [{ entityId: 1, name: "甲", ...local }]),
    });
    await flush();
    await openSegment("演员");
    await open();
    const picture = () => document.querySelector(`${place} img`);
    const lost = picture()!.getAttribute("src");
    expect(lost).toMatch(/^photo:1:/);
    fireEvent.error(picture()!);
    await flush();
    expect(picture()?.getAttribute("src")).toMatch(/^photo:1:/);
    expect(picture()?.getAttribute("src")).not.toBe(lost);
  });
});

describe("Review UI-B U7: APH-R1 requests", () => {
  it("no cloud avatar is requested for an actor with a local photo, in the grid, the actor page and the cast", async () => {
    const requestThumbnailHandles = vi.fn(async (_input: { entries: { entryId: string }[] }) => [] as { entryId: string; url: string }[]);
    const local = { avatarEntryId: "cloud-local", photoAt: 5 };
    mountLibrary([libraryWork("w1")], {
      entitiesPage: async ({ kind }) => ({
        items: kind === "actor" ? [libraryEntity(1, "甲", local), libraryEntity(2, "乙", { avatarEntryId: "cloud-only" })] : [], nextCursor: null, total: 2,
      }),
      actorPhotoUrls: async ({ entityIds }) => entityIds.map((entityId) => ({ entityId, url: `photo:${entityId}` })),
      workDetail: async ({ folderId }) => libraryDetail(folderId, [
        { entityId: 1, name: "甲", ...local }, { entityId: 2, name: "乙", avatarEntryId: "cloud-only" },
      ]),
    }, { requestThumbnailHandles });
    await flush();
    await openSegment("演员");
    await flush(300);
    const asked = () => requestThumbnailHandles.mock.calls.flatMap(([input]) => input.entries.map((entry) => entry.entryId));
    expect(asked()).toContain("cloud-only");
    await openActor(1);
    await flush(300);
    await openWork("w1");
    await flush(300);
    expect(source(".mp-lib-person")).toBe("photo");
    expect(asked()).not.toContain("cloud-local");
  });
});
