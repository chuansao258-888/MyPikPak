// @vitest-environment jsdom
import { act, fireEvent, render, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { useState } from "react";
import { useLibrarySelection } from "../../src/features/library/hooks/useLibrarySelection";
import { useOpenedWorkHost } from "./support/openedWork";
import { useLibraryTabScroll } from "../../src/features/library/hooks/useLibraryTabScroll";
import type { LibrarySegment } from "../../src/features/library/hooks/useLibraryPrefs";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import type { DriveEntry } from "../../src/domain/drive";
import type { LibraryPort, LibraryWork, LibraryWorkDetail } from "../../src/domain/library";
import type { WorkDetail } from "../../src/domain/collectionWorks";
import { zhCN } from "../../src/locales/zh-CN";

const work = (id: string, overrides: Partial<LibraryWork> = {}): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true,
  code: `ABP-${id}`, manualCode: null, title: `作品 ${id}`, releaseDate: null,
  discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0, ...overrides,
});

const libraryDetail = (folderId: string, overrides: Partial<LibraryWorkDetail> = {}): LibraryWorkDetail => ({
  folderId, code: `ABP-${folderId}`, manualCode: null, title: `作品 ${folderId}`, originalTitle: null,
  releaseDate: null, runtimeMin: null, rating: null, plot: null, source: "dmm", state: "scraped",
  actors: [], directors: [], tags: [], series: null, studio: null, label: null, ...overrides,
});

const entry = (id: string): DriveEntry => ({
  id, name: id, kind: "file", category: "image", sizeBytes: null, modifiedAt: null, starred: false,
});

const scrapeJob = (): ScrapeJob => ({
  refreshSubtitleStatus: vi.fn(async () => undefined),
  subtitleStates: {},
} as unknown as ScrapeJob);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

describe("QR-S1 library hooks", () => {
  it("qr_s1_selection_range_anchor", () => {
    const works = [work("w1"), work("w2"), work("w3")];
    const { result } = renderHook(() => useLibrarySelection({ works, jobOpen: false }));
    const wall = ["w1", "w2", "w3"];
    const shelf = ["w3", "w1"];

    act(() => { result.current.selectFrom(wall)("w1", { additive: false, range: false }); });
    expect(result.current.selectedIds).toEqual(["w1"]);

    act(() => { result.current.selectFrom(wall)("w3", { additive: false, range: true }); });
    expect(result.current.selectedIds).toEqual(["w1", "w2", "w3"]);

    // R18: a shelf range whose order lacks the wall anchor falls back to a plain select.
    act(() => { result.current.selectFrom(wall)("w2", { additive: false, range: false }); });
    act(() => { result.current.selectFrom(shelf)("w1", { additive: false, range: true }); });
    expect(result.current.selectedIds).toEqual(["w1"]);

    // Emptying the selection resets the anchor through the effect.
    act(() => { result.current.setSelectedIds([]); });
    act(() => { result.current.selectFrom(wall)("w2", { additive: false, range: false }); });
    expect(result.current.selectedIds).toEqual(["w2"]);

    // Right click selects the row and opens the context menu; the open drawer ignores it.
    act(() => { result.current.openCardContext(entry("w3"), document.body, 10, 20); });
    expect(result.current.selectedIds).toEqual(["w3"]);
    expect(result.current.context).toEqual({ anchor: document.body, x: 10, y: 20 });
  });

  it("qr_s1_cover_override_rolls_back", async () => {
    const still: DriveEntry = { id: "still-1", name: "剧照.jpg", kind: "file", category: "image", sizeBytes: null, modifiedAt: "2026-01-02", starred: false };
    const detail: WorkDetail = {
      folderId: "w1", coverage: "complete",
      cover: { entryId: "cover-1", modifiedAt: null, source: "manual" },
      totalSizeBytes: 1, videos: [], stills: [still], subfolders: [], others: [], alsoIn: [],
    };
    const pendingCover = deferred<{ cover: null }>();
    const setPageError = vi.fn();
    const refreshSummary = vi.fn();
    const libraryPort = {
      workDetail: vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId)),
      setManualCode: vi.fn(async () => undefined),
    } as unknown as LibraryPort;
    const worksPort = {
      workSummaries: vi.fn(async () => []),
      workDetail: vi.fn(async () => detail),
      setWorkCover: vi.fn(() => pendingCover.promise),
    };
    const options = {
      libraryPort,
      sessionId: "session-cover",
      selectedWork: "w1",
      job: scrapeJob(),
      worksPort,
      works: [work("w1")],
      setWorks: vi.fn(),
      setPageError,
      refreshSummary,
    };
    const { result } = renderHook(() => useOpenedWorkHost(options));
    await waitFor(() => expect(result.current.collectionDetail?.cover?.entryId).toBe("cover-1"));
    expect(result.current.openedDetail?.cover?.entryId).toBe("cover-1");

    act(() => { result.current.onSetCover("still-1"); });
    expect(result.current.openedDetail?.cover).toEqual({
      entryId: "still-1", modifiedAt: "2026-01-02", source: "manual",
    });
    expect(worksPort.setWorkCover).toHaveBeenCalledWith({
      expectedSessionId: "session-cover", folderId: "w1", imageEntryId: "still-1",
    });
    expect(setPageError).toHaveBeenLastCalledWith("");

    await act(async () => {
      pendingCover.reject(new Error("ipc down"));
      await pendingCover.promise.catch(() => undefined);
    });
    await waitFor(() => expect(result.current.openedDetail?.cover?.entryId).toBe("cover-1"));
    expect(setPageError).toHaveBeenLastCalledWith(zhCN.library.metadata.coverFailed);
    expect(refreshSummary).not.toHaveBeenCalled();
  });

  it("qr_s1_manual_code_rolls_back", async () => {
    const pendingCode = deferred<void>();
    const setPageError = vi.fn();
    const libraryPort = {
      workDetail: vi.fn(async ({ folderId }: { folderId: string }) => libraryDetail(folderId, { manualCode: "OLD-1" })),
      setManualCode: vi.fn(() => pendingCode.promise),
    } as unknown as LibraryPort;
    function Host() {
      const [works, setWorks] = useState<LibraryWork[]>([work("w1", { manualCode: "OLD-1" })]);
      const hook = useOpenedWorkHost({
        libraryPort,
        sessionId: "session-code",
        selectedWork: "w1",
        job: scrapeJob(),
        works,
        setWorks,
        setPageError,
        refreshSummary: vi.fn(),
      });
      return { works, hook };
    }
    const { result } = renderHook(() => Host());
    await waitFor(() => expect(result.current.hook.detail?.manualCode).toBe("OLD-1"));

    let saving!: Promise<"ok" | "invalid" | "failed">;
    act(() => { saving = result.current.hook.saveCode("NEW-1"); });
    expect(result.current.works[0]?.manualCode).toBe("NEW-1");
    expect(result.current.hook.detail?.manualCode).toBe("NEW-1");
    expect(setPageError).toHaveBeenLastCalledWith("");
    expect(libraryPort.setManualCode).toHaveBeenCalledWith({
      expectedSessionId: "session-code", folderId: "w1", code: "NEW-1",
    });

    await act(async () => {
      pendingCode.reject(new Error("ipc down"));
      await saving.catch(() => undefined);
    });
    await waitFor(() => expect(result.current.works[0]?.manualCode).toBe("OLD-1"));
    expect(result.current.hook.detail?.manualCode).toBe("OLD-1");
    expect(setPageError).toHaveBeenLastCalledWith(zhCN.library.scrape.saveFailed);
  });

  it("qr_s1_tab_scroll_is_per_account_and_tab", () => {
    const openWork = vi.fn();
    let hook: ReturnType<typeof useLibraryTabScroll> | null = null;
    function Host({ accountKey, segment }: { accountKey: string; segment: LibrarySegment }) {
      hook = useLibraryTabScroll({
        accountKey,
        segment,
        selectedWork: null,
        entityKey: null,
        changeSegment: vi.fn(),
        openWork,
        openEntity: vi.fn(),
        openEntityRef: vi.fn(),
        openTag: vi.fn(),
        loadMore: vi.fn(),
      });
      return <main data-testid="panel" ref={hook.panelRef} onScroll={hook.onScroll} />;
    }
    const view = render(<Host accountKey="account-a" segment="works" />);
    const panel = view.getByTestId("panel") as HTMLElement;
    let top = 0;
    Object.defineProperty(panel, "scrollTop", {
      configurable: true,
      get: () => top,
      set: (value: number) => { top = value; },
    });
    const scrollTo = (value: number) => {
      top = value;
      fireEvent.scroll(panel);
    };

    scrollTo(420);
    view.rerender(<Host accountKey="account-a" segment="actors" />);
    expect(panel.scrollTop).toBe(0);
    scrollTo(180);

    view.rerender(<Host accountKey="account-a" segment="works" />);
    expect(panel.scrollTop).toBe(420);
    view.rerender(<Host accountKey="account-a" segment="actors" />);
    expect(panel.scrollTop).toBe(180);

    // Another account starts at the top even on the same tab.
    view.rerender(<Host accountKey="account-b" segment="works" />);
    expect(panel.scrollTop).toBe(0);
    view.rerender(<Host accountKey="account-a" segment="works" />);
    expect(panel.scrollTop).toBe(420);

    // Opening a work saves the current wall position through the wrapper.
    top = 275;
    act(() => { hook!.openWorkWithSave("w1"); });
    expect(openWork).toHaveBeenCalledWith("w1");
    view.rerender(<Host accountKey="account-a" segment="actors" />);
    view.rerender(<Host accountKey="account-a" segment="works" />);
    expect(panel.scrollTop).toBe(275);
  });
});
