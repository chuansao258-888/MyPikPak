import { afterEach, describe, expect, it, vi } from "vitest";

// The preview reads specs/fixtures through ?raw, which Vitest's file server denies outside ui/;
// feed the same fixture text to the preview modules from here.
vi.mock("../../preview/fixtures/sources", async () => {
  const { existsSync, readFileSync } = await import("node:fs");
  const { dirname, resolve } = await import("node:path");
  let fixtures = process.cwd();
  while (!existsSync(resolve(fixtures, "specs/fixtures/drive/entries.tsv"))) {
    const parent = dirname(fixtures);
    if (parent === fixtures) throw new Error("specs/fixtures not found");
    fixtures = parent;
  }
  const read = (rel: string) => readFileSync(resolve(fixtures, "specs/fixtures", rel), "utf8");
  return {
    rawFixtures: {
      driveEntries: read("drive/entries.tsv"),
      archiveEntries: read("archive/entries.tsv"),
      cloudTasks: read("cloud/tasks.tsv"),
      trashItems: read("trash/items.tsv"),
    },
  };
});

import { createSyntheticPorts, type PreviewPortsOptions } from "../../preview/scenarios/ports";
import type { PreviewScenarioId } from "../../preview/scenarios";
import { parsePreviewSwitches } from "../../preview/scenarios/switches";
import { createSyntheticShare } from "../../preview/scenarios/shares";
import { createSyntheticHistoryPort } from "../../preview/scenarios/history";

afterEach(() => {
  globalThis.previewFailing = undefined;
  globalThis.previewHolding = undefined;
  vi.useRealTimers();
});

const EMPTY_FILTER = {
  query: "", actorIds: [], tagIds: [], directorIds: [],
  seriesId: null, studioId: null, labelId: null, state: null, subtitle: null,
};

async function openPreview(search: string, scenario: PreviewScenarioId) {
  const switches = parsePreviewSwitches(new URLSearchParams(search));
  const ports = createSyntheticPorts({ scenario, baseDelayMs: 0, ...switches } as PreviewPortsOptions);
  const sessionId = await new Promise<string>((resolve, reject) => {
    void ports.sessionPort.startLogin({ kind: "provider", provider: "google" }, {
      onWaitingBrowser: () => undefined,
      onCodeSent: () => undefined,
      onQrReady: () => undefined,
      onQrScanned: () => undefined,
      onWaitingScan: () => undefined,
      onReturnedToApp: () => undefined,
      onResult: (result) => result.ok ? resolve(result.session.sessionId) : reject(new Error(result.error.code)),
    }).catch(reject);
  });
  return { ports, sessionId, switches };
}

async function expectDelayed(run: () => Promise<unknown>, delayMs: number): Promise<void> {
  let settled = false;
  const pending = run();
  pending.then(() => { settled = true; }, () => { settled = true; });
  await Promise.resolve();
  await Promise.resolve();
  expect(settled).toBe(false);
  await vi.advanceTimersByTimeAsync(delayMs - 1);
  expect(settled).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  await pending;
  expect(settled).toBe(true);
}

describe("preview switch parameters", () => {
  it("reads every URL switch named by the state captures", () => {
    const all = parsePreviewSwitches(new URLSearchParams(
      "libraryDelayMs=120&libraryFail=works&collectionsDelayMs=130"
      + "&transferListDelayMs=140&transferListFail=initial&trashListDelayMs=150&trashListFail=initial"
      + "&shareListDelayMs=160&shareListFail=initial&historyListDelayMs=170"
      + "&duplicatesDelayMs=180&duplicatesFail=1&archiveDelayMs=190&archiveFail=initial&archiveEmpty=1&searchFail=1",
    ));
    expect(all).toEqual({
      libraryDelayMs: 120,
      libraryFail: "works",
      collectionsDelayMs: 130,
      transferListDelayMs: 140,
      transferListFail: true,
      trashListDelayMs: 150,
      trashListFail: true,
      shareListDelayMs: 160,
      shareListFail: true,
      historyListDelayMs: 170,
      duplicatesDelayMs: 180,
      duplicatesFail: true,
      archiveDelayMs: 190,
      archiveFail: true,
      archiveEmpty: true,
      searchFail: true,
    });
    for (const libraryFail of ["entities", "append"]) expect(parsePreviewSwitches(new URLSearchParams({ libraryFail }))).toEqual({ libraryFail });
    expect(parsePreviewSwitches(new URLSearchParams("libraryFail=other&transferListFail=1&archiveFail=1"))).toEqual({});
    expect(parsePreviewSwitches(new URLSearchParams(""))).toEqual({});
  });
});

describe("library switches", () => {
  it("libraryDelayMs holds the first roots, works and entity reads, then answers", async () => {
    const { ports, sessionId } = await openPreview("?libraryDelayMs=50", "m7b");
    vi.useFakeTimers();
    await expectDelayed(() => ports.libraryPort!.rootsList({ expectedSessionId: sessionId }), 50);
    await expectDelayed(() => ports.libraryPort!.worksPage({
      expectedSessionId: sessionId, filter: EMPTY_FILTER, sort: "added", cursor: null, limit: 96,
    }), 50);
    await expectDelayed(() => ports.libraryPort!.entitiesPage({
      expectedSessionId: sessionId, kind: "actor", sort: "count", limit: 200,
    }), 50);
    // A second read is not delayed.
    await expect(ports.libraryPort!.worksPage({
      expectedSessionId: sessionId, filter: EMPTY_FILTER, sort: "added", cursor: null, limit: 96,
    })).resolves.toMatchObject({ works: [] });
  });

  it("libraryFail=works fails the first works page once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?libraryFail=works", "m7b");
    const input = { expectedSessionId: sessionId, filter: EMPTY_FILTER, sort: "added" as const, cursor: null, limit: 96 };
    await expect(ports.libraryPort!.worksPage(input)).rejects.toMatchObject({
      code: "network_failed", messageKey: "drive.load_failed", retry: "manual",
    });
    await expect(ports.libraryPort!.rootsList({ expectedSessionId: sessionId })).resolves.toEqual([]);
    await expect(ports.libraryPort!.worksPage(input)).resolves.toMatchObject({ works: [] });
  });

  it("libraryFail=entities fails the first entity page once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?libraryFail=entities", "m7b");
    const input = { expectedSessionId: sessionId, kind: "actor" as const, sort: "count" as const, limit: 200 };
    await expect(ports.libraryPort!.entitiesPage(input)).rejects.toMatchObject({
      code: "network_failed", messageKey: "drive.load_failed", retry: "manual",
    });
    await expect(ports.libraryPort!.entitiesPage(input)).resolves.toMatchObject({ items: [] });
  });
});

describe("library switches for a later page and a filter", () => {
  const page = { filter: EMPTY_FILTER, sort: "added" as const, cursor: null, limit: 96 };
  async function openFilledLibrary(search: string) {
    const { ports, sessionId } = await openPreview(search, "library");
    const input = { ...page, expectedSessionId: sessionId };
    await ports.libraryPort!.rootsImport({ expectedSessionId: sessionId, folderIds: ["lib-root-a", "lib-root-b"], contentKind: "jav" });
    return { port: ports.libraryPort!, input };
  }

  it("libraryFail=append serves short pages and fails the first later page once", async () => {
    const { port, input } = await openFilledLibrary("?libraryFail=append");
    const first = await port.worksPage(input);
    expect(first.works).toHaveLength(24);
    expect(first.nextCursor).not.toBeNull();
    await expect(port.worksPage({ ...input, cursor: first.nextCursor })).rejects.toMatchObject({ code: "network_failed" });
    expect((await port.worksPage({ ...input, cursor: first.nextCursor })).works.length).toBeGreaterThan(0);
  });

  it("libraryWorks fills more than two pages of the size the app asks for", async () => {
    const { port, input } = await openFilledLibrary("?libraryWorks=240");
    const sizes: number[] = [];
    let cursor: string | null = null;
    do {
      const read: Awaited<ReturnType<typeof port.worksPage>> = await port.worksPage({ ...input, cursor });
      sizes.push(read.works.length);
      cursor = read.nextCursor;
    } while (cursor);
    expect(sizes).toEqual([96, 96, 48]);
    // Work 110 is another one than work 10, with its own details.
    expect((await port.workDetail({ expectedSessionId: input.expectedSessionId, folderId: "lib-work-110" })).code).toBe("ABP-209");
  });

  it("previewFailing fails the named reads until they are taken out again", async () => {
    const { port, input } = await openFilledLibrary("");
    globalThis.previewFailing = ["worksPage"];
    await expect(port.worksPage(input)).rejects.toMatchObject({ code: "network_failed", messageKey: "drive.load_failed" });
    await expect(port.worksPage(input)).rejects.toMatchObject({ code: "network_failed" });
    await expect(port.entitiesPage({ ...input, kind: "actor", sort: "count" })).resolves.toMatchObject({ total: 12 });
    globalThis.previewFailing = undefined;
    expect((await port.worksPage(input)).works).toHaveLength(40);
  });
});

describe("library switch for a read that stays open", () => {
  it("previewHolding keeps every entity read open until it is taken out again", async () => {
    const { ports, sessionId } = await openPreview("", "library");
    vi.useFakeTimers();
    globalThis.previewHolding = ["entitiesPage"];
    let answers = 0;
    // The reload after an import asks for all lists first; the read of the opened segment comes later.
    const reads = (["actor", "series", "actor"] as const).map((kind) => ports.libraryPort!
      .entitiesPage({ expectedSessionId: sessionId, kind, sort: "count", limit: 200 }).then(() => { answers += 1; }));
    await vi.advanceTimersByTimeAsync(5_000);
    expect(answers).toBe(0);
    globalThis.previewHolding = undefined;
    await vi.advanceTimersByTimeAsync(100);
    await Promise.all(reads);
    expect(answers).toBe(3);
  });
});

describe("collections switches", () => {
  it("previewFailing reaches the tree and the lists", async () => {
    const { ports, sessionId } = await openPreview("", "library");
    const [list] = await ports.collectionsPort.listTree({ expectedSessionId: sessionId });
    const input = { expectedSessionId: sessionId, collectionId: list!.collectionId, includeDescendants: false };
    globalThis.previewFailing = ["listTree", "listItems"];
    await expect(ports.collectionsPort.listTree(input)).rejects.toMatchObject({ code: "network_failed" });
    await expect(ports.collectionsPort.listItems(input)).rejects.toMatchObject({ code: "network_failed" });
    globalThis.previewFailing = undefined;
    await expect(ports.collectionsPort.listItems(input)).resolves.toHaveLength(2);
  });

  it("collectionsDelayMs holds the first listTree, then answers", async () => {
    const { ports, sessionId } = await openPreview("?collectionsDelayMs=50", "m7b");
    vi.useFakeTimers();
    await expectDelayed(() => ports.collectionsPort.listTree({ expectedSessionId: sessionId }), 50);
    await expect(ports.collectionsPort.listTree({ expectedSessionId: sessionId })).resolves.toEqual([]);
  });
});

describe("transfer list switches", () => {
  for (const { scenario, label } of [
    { scenario: "m4-writes", label: "downloads" },
    { scenario: "m7b", label: "uploads" },
  ] as const) {
    it(`transferListDelayMs holds the first ${label} snapshot, then delivers it`, async () => {
      const { ports, sessionId } = await openPreview("?transferListDelayMs=50", scenario);
      vi.useFakeTimers();
      const events: unknown[] = [];
      ports.transferPort.subscribe({ expectedSessionId: sessionId, onEvent: (event) => events.push(event) });
      await vi.advanceTimersByTimeAsync(49);
      expect(events).toEqual([]);
      await vi.advanceTimersByTimeAsync(1);
      expect(events).toEqual([expect.objectContaining({ kind: "snapshot", sessionId })]);
    });

    it(`transferListFail=initial fails the first ${label} subscribe once; the retry succeeds`, async () => {
      const { ports, sessionId } = await openPreview("?transferListFail=initial", scenario);
      vi.useFakeTimers();
      const errors: unknown[] = [];
      const firstEvents: unknown[] = [];
      const unsubscribe = ports.transferPort.subscribe({
        expectedSessionId: sessionId,
        onEvent: (event) => firstEvents.push(event),
        onError: (error) => errors.push(error),
      });
      await vi.advanceTimersByTimeAsync(1);
      expect(errors).toEqual([{ code: "network_failed", messageKey: "transfer.sync_failed", retry: "manual" }]);
      expect(firstEvents).toEqual([]);
      unsubscribe();

      const retryEvents: unknown[] = [];
      ports.transferPort.subscribe({ expectedSessionId: sessionId, onEvent: (event) => retryEvents.push(event) });
      await vi.advanceTimersByTimeAsync(1);
      expect(retryEvents).toEqual([expect.objectContaining({ kind: "snapshot", sessionId })]);
    });
  }

  it("without a switch the upload queue answers at once and the download queue on its normal tick", async () => {
    const uploads = await openPreview("", "m7b");
    vi.useFakeTimers();
    const uploadEvents: unknown[] = [];
    uploads.ports.transferPort.subscribe({ expectedSessionId: uploads.sessionId, onEvent: (event) => uploadEvents.push(event) });
    expect(uploadEvents).toEqual([expect.objectContaining({ kind: "snapshot" })]);
    vi.useRealTimers();

    const downloads = await openPreview("", "m4-writes");
    vi.useFakeTimers();
    const downloadEvents: unknown[] = [];
    downloads.ports.transferPort.subscribe({ expectedSessionId: downloads.sessionId, onEvent: (event) => downloadEvents.push(event) });
    await vi.advanceTimersByTimeAsync(0);
    expect(downloadEvents).toEqual([expect.objectContaining({ kind: "snapshot" })]);
  });
});

describe("trash list switches", () => {
  it("trashListDelayMs holds the first list, then answers", async () => {
    const { ports, sessionId } = await openPreview("?trashListDelayMs=50", "m4-writes");
    vi.useFakeTimers();
    await expectDelayed(() => ports.trashPort!.list({ expectedSessionId: sessionId, cursor: null }), 50);
    await expect(ports.trashPort!.list({ expectedSessionId: sessionId, cursor: null })).resolves.toMatchObject({ items: expect.any(Array) });
  });

  it("trashListFail=initial fails the first list once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?trashListFail=initial", "m4-writes");
    const input = { expectedSessionId: sessionId, cursor: null };
    await expect(ports.trashPort!.list(input)).rejects.toMatchObject({
      code: "network_failed", messageKey: "trash.load_failed", retry: "manual",
    });
    await expect(ports.trashPort!.list(input)).resolves.toMatchObject({ items: expect.any(Array) });
  });

  it("without a switch the trash list answers at once", async () => {
    const { ports, sessionId } = await openPreview("", "m4-writes");
    vi.useFakeTimers();
    await expect(ports.trashPort!.list({ expectedSessionId: sessionId, cursor: null })).resolves.toMatchObject({ items: expect.any(Array) });
  });
});

describe("share list switches", () => {
  const input = { expectedSessionId: "fixture-session-1", statusFilter: "all" as const, cursor: null };

  it("shareListDelayMs holds the first list, then answers", async () => {
    const switches = parsePreviewSwitches(new URLSearchParams("?shareListDelayMs=50"));
    const { port } = createSyntheticShare("default", {}, {
      delayMs: switches.shareListDelayMs, fail: switches.shareListFail, messageKey: "share.load_failed",
    });
    vi.useFakeTimers();
    await expectDelayed(() => port.list!(input), 50);
    await expect(port.list!(input)).resolves.toMatchObject({ items: expect.any(Array) });
  });

  it("shareListFail=initial fails the first list once; the retry succeeds", async () => {
    const switches = parsePreviewSwitches(new URLSearchParams("?shareListFail=initial"));
    const { port } = createSyntheticShare("default", {}, {
      delayMs: switches.shareListDelayMs, fail: switches.shareListFail, messageKey: "share.load_failed",
    });
    await expect(port.list!(input)).rejects.toMatchObject({
      code: "network_failed", messageKey: "share.load_failed", retry: "manual",
    });
    await expect(port.list!(input)).resolves.toMatchObject({ items: expect.any(Array) });
  });

  it("without a switch the share list answers at once", async () => {
    const { port } = createSyntheticShare("default");
    vi.useFakeTimers();
    await expect(port.list!(input)).resolves.toMatchObject({ items: expect.any(Array) });
  });
});

describe("history list switch", () => {
  it("historyListDelayMs holds the first list, then answers", async () => {
    const switches = parsePreviewSwitches(new URLSearchParams("?historyListDelayMs=50"));
    const port = createSyntheticHistoryPort("history-list", undefined, {
      delayMs: switches.historyListDelayMs, messageKey: "drive.load_failed",
    });
    const input = { filter: "all" as const, expectedSessionId: "fixture-session-1" };
    vi.useFakeTimers();
    await expectDelayed(() => port.list(input), 50);
    await expect(port.list(input)).resolves.toMatchObject({ entries: expect.any(Array) });
  });

  it("without a switch the history list answers at once", async () => {
    const port = createSyntheticHistoryPort("history-list");
    vi.useFakeTimers();
    await expect(port.list({ filter: "all", expectedSessionId: "fixture-session-1" })).resolves.toMatchObject({ entries: expect.any(Array) });
  });
});

describe("duplicates switches", () => {
  const input = { scope: { kind: "all" as const }, minSizeBytes: 0 };

  it("duplicatesDelayMs holds the first find, then answers", async () => {
    const { ports, sessionId } = await openPreview("?duplicatesDelayMs=50", "duplicates");
    vi.useFakeTimers();
    await expectDelayed(() => ports.duplicatesPort!.find({ ...input, expectedSessionId: sessionId }), 50);
    await expect(ports.duplicatesPort!.find({ ...input, expectedSessionId: sessionId })).resolves.toMatchObject({ groups: expect.any(Array) });
  });

  it("duplicatesFail=1 fails the first find once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?duplicatesFail=1", "duplicates");
    const call = { ...input, expectedSessionId: sessionId };
    await expect(ports.duplicatesPort!.find(call)).rejects.toMatchObject({ code: "network_failed", retry: "manual" });
    await expect(ports.duplicatesPort!.find(call)).resolves.toMatchObject({ groups: expect.any(Array) });
  });

  it("without a switch find answers at once", async () => {
    const { ports, sessionId } = await openPreview("", "duplicates");
    vi.useFakeTimers();
    await expect(ports.duplicatesPort!.find({ ...input, expectedSessionId: sessionId })).resolves.toMatchObject({ groups: expect.any(Array) });
  });
});

describe("archive switches", () => {
  const archiveInput = (sessionId: string, innerPath: string | null = null) => ({
    expectedSessionId: sessionId, archiveFileId: "fixture-archive-1", innerPath, password: null, cursor: null,
  });

  it("archiveDelayMs holds the first listEntries, then answers", async () => {
    const { ports, sessionId } = await openPreview("?archiveDelayMs=50", "m5b");
    vi.useFakeTimers();
    await expectDelayed(() => ports.archivePort!.listEntries(archiveInput(sessionId)), 50);
    await expect(ports.archivePort!.listEntries(archiveInput(sessionId))).resolves.toMatchObject({ archiveName: "归档包.zip" });
  });

  it("archiveFail=initial fails the first listEntries once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?archiveFail=initial", "m5b");
    await expect(ports.archivePort!.listEntries(archiveInput(sessionId))).rejects.toMatchObject({
      code: "network_failed", messageKey: "drive.load_failed", retry: "manual",
    });
    await expect(ports.archivePort!.listEntries(archiveInput(sessionId))).resolves.toMatchObject({ archiveName: "归档包.zip" });
  });

  it("archiveEmpty=1 adds a preview-only empty folder; the fixture stays unchanged", async () => {
    const plain = await openPreview("", "m5b");
    await expect(plain.ports.archivePort!.listEntries(archiveInput(plain.sessionId, "空文件夹"))).rejects.toMatchObject({
      code: "drive_not_found",
    });

    const empty = await openPreview("?archiveEmpty=1", "m5b");
    const root = await empty.ports.archivePort!.listEntries(archiveInput(empty.sessionId));
    expect(root.entries[0]).toMatchObject({ path: "空文件夹", isDirectory: true });
    await expect(empty.ports.archivePort!.listEntries(archiveInput(empty.sessionId, "空文件夹"))).resolves.toMatchObject({
      entries: [], nextCursor: null,
    });
  });
});

describe("search switch", () => {
  it("searchFail=1 fails the first query once; the retry succeeds", async () => {
    const { ports, sessionId } = await openPreview("?searchFail=1", "m7a");
    const input = { expectedSessionId: sessionId, keyword: "海边", filter: null, cursor: null };
    await expect(ports.searchPort!.query(input)).rejects.toMatchObject({
      code: "network_failed", messageKey: "drive.load_failed", retry: "manual",
    });
    await expect(ports.searchPort!.query(input)).resolves.toMatchObject({ items: expect.any(Array) });
  });

  it("without a switch the query answers at once", async () => {
    const { ports, sessionId } = await openPreview("", "m7a");
    vi.useFakeTimers();
    const pending = ports.searchPort!.query({ expectedSessionId: sessionId, keyword: "海边", filter: null, cursor: null });
    await vi.advanceTimersByTimeAsync(30);
    await expect(pending).resolves.toMatchObject({ items: expect.any(Array) });
  });
});
