// Review UI-A, C1, C3, C4, C5 and U1; review ui9, O5 and O6. C2 is in files-media-open.test.tsx, C6 in guards/h0-hb.test.ts.
import { act, fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import { useState } from "react";
import { describe, expect, it, onTestFinished, vi } from "vitest";
import type { CollectionWorksPort, WorkDetail } from "../../src/domain/collectionWorks";
import type { LibraryPort, LibraryWork, LibraryWorkDetail } from "../../src/domain/library";
import type { QueueSectionSummary, QueueSummary, QueueSummaryItem } from "../../src/domain/queues";
import { FilesPage, type DriveEntry, type DrivePort } from "../../src/features/files";
import { FloatingBubble } from "../../src/features/floating-bubble";
import { LibraryRootsDialog } from "../../src/features/library/components/LibraryRootsDialog";
import { useOpenedWorkHost } from "./support/openedWork";
import type { ScrapeJob } from "../../src/features/library/hooks/useScrapeJob";
import { SearchOverlay } from "../../src/features/search";
import { deferred } from "./transfer-fixture";

const never = () => new Promise<never>(() => undefined);

describe("C1 a removed row leaves only the count of its own state", () => {
  const task = (state: string, source: QueueSummaryItem["source"] = "download"): QueueSummaryItem =>
    ({ source, taskId: `${source}-${state}`, name: `${source}-${state}.mp4`, state });
  const section = (overrides: Partial<QueueSectionSummary>): QueueSectionSummary =>
    ({ activeCount: 0, completedCount: 0, failedCount: 0, recent: [], ...overrides });
  // As useTransferHub builds it: the running rows are in their section, the finished ones in completedRows.
  const summary: QueueSummary = {
    sessionId: "s",
    upload: section({}),
    download: section({ activeCount: 1, completedCount: 1, failedCount: 1, recent: [task("running")] }),
    cloud: section({ activeCount: 1, unresolvedCount: 1, recent: [task("running", "cloud"), task("outcome_unknown", "cloud")] }),
    completedRows: [task("completed"), task("failed")],
  };

  async function removeRow(tab: string, name: string) {
    render(<FloatingBubble sessionId="s" summary={summary} canRemoveCloud onOpenCreate={vi.fn()} onOpenFull={vi.fn()} onOpenFailed={vi.fn()}
      cloudPort={{ removeTask: never, clearTasks: never }} transferPort={{ removeRecords: never }} />);
    fireEvent.pointerEnter(document.querySelector(".mp-bubble-anchor")!);
    const panel = screen.getByRole("region", { name: "传输摘要" });
    fireEvent.click(within(panel).getByRole("tab", { name: tab }));
    fireEvent.click(within(panel).getByRole("button", { name: `移除任务 ${name}` }));
    await act(async () => { fireEvent.click(within(screen.getByRole("dialog", { name: "删除任务？" })).getByRole("button", { name: "确定" })); });
    const active = within(panel).queryByText(/个进行中/)?.textContent;
    const unresolved = within(panel).queryByText(/项待确认/)?.textContent;
    fireEvent.click(within(panel).getByRole("tab", { name: "完成" }));
    return {
      active, unresolved,
      failed: within(panel).queryByText(/项任务失败/)?.textContent,
      badges: [...panel.querySelectorAll(".mp-bubble-tab")].map((node) => node.querySelector(".mp-bubble-tab-badge")?.textContent ?? "0"),
    };
  }

  it("a running download", async () => {
    expect(await removeRow("下载", "download-running.mp4")).toMatchObject({ badges: ["0", "0", "1", "0"], failed: "1 项任务失败" });
  });
  it("a failed download", async () => {
    expect(await removeRow("完成", "download-failed.mp4")).toMatchObject({ badges: ["1", "0", "1", "0"], failed: undefined });
  });
  it("an unresolved cloud task", async () => {
    expect(await removeRow("云端", "cloud-outcome_unknown.mp4"))
      .toMatchObject({ badges: ["1", "0", "1", "0"], active: "1 个进行中", unresolved: undefined });
  });
});

describe("C3 every failed refresh offers 重试", () => {
  it.each(["none", "manual"] as const)("retry: %s", async (retry) => {
    const entry: DriveEntry = { id: "A", name: "甲图", kind: "file", category: "image", sizeBytes: 1, modifiedAt: null, starred: false };
    const listDirectory = vi.fn<DrivePort["listDirectory"]>()
      .mockResolvedValueOnce({ items: [entry], nextCursor: null })
      .mockRejectedValueOnce({ code: "drive_invalid_response", messageKey: "drive.invalid_response", retry })
      .mockResolvedValueOnce({ items: [entry, { ...entry, id: "B", name: "乙图" }], nextCursor: null });
    const props = { sessionId: `c3-${retry}`, drivePort: { listDirectory }, onSessionChanged: vi.fn(), rootResetSignal: 0 };
    const view = render(<FilesPage {...props} contentRevision={0} />);
    await act(async () => {});
    await act(async () => view.rerender(<FilesPage {...props} contentRevision={1} />));
    expect(screen.getByRole("option", { name: /甲图/ })).toBeInTheDocument();
    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "重试" })); });
    expect(screen.getByRole("option", { name: /乙图/ })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "重试" })).toBeNull();
  });
});

describe("C4 a failed membership lookup of the library import", () => {
  const MESSAGE = "暂时无法确认哪些文件夹已在影库中，先不能选择。";
  const folder = (id: string): DriveEntry =>
    ({ id, name: id, kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false });

  it("keeps the rows disabled, says why and repeats only the lookup", async () => {
    const again = deferred<string[]>();
    const rootsContains = vi.fn<LibraryPort["rootsContains"]>().mockRejectedValueOnce({ code: "storage_failed" })
      .mockRejectedValueOnce({ code: "storage_failed" }).mockReturnValueOnce(again.promise);
    const listDirectory = vi.fn(async () => ({ items: [folder("甲"), folder("乙")], nextCursor: null }));
    render(<LibraryRootsDialog open sessionId="s" accountKey="c4" listDirectory={listDirectory}
      libraryPort={{ rootsContains, rootsMergeCount: vi.fn(async () => 0) } as unknown as LibraryPort} onClose={vi.fn()} onConfirm={vi.fn()} />);
    expect(await screen.findByText(MESSAGE)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "选择 甲" })).toBeDisabled();
    const reads = listDirectory.mock.calls.length;

    await act(async () => { fireEvent.click(screen.getByRole("button", { name: "重试" })); });
    expect(screen.queryByText(MESSAGE)).toBeNull();
    expect(screen.getByRole("button", { name: "选择 甲" })).toBeDisabled();
    expect(rootsContains).toHaveBeenLastCalledWith({ expectedSessionId: "s", entryIds: ["甲", "乙"] });
    await act(async () => again.resolve(["乙"]));
    expect(screen.getByRole("button", { name: "选择 甲" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "乙 已在影库中" })).toBeDisabled();
    expect(listDirectory).toHaveBeenCalledTimes(reads);
  });
});

describe("C5 a refused code goes back only on the work it was typed for", () => {
  const detail = (folderId: string): LibraryWorkDetail => ({
    folderId, code: folderId, manualCode: null, title: folderId, originalTitle: null, releaseDate: null, runtimeMin: null, rating: null,
    plot: "", source: null, state: "scraped", actors: [], directors: [], tags: [], series: null, studio: null, label: null,
  });

  it("the work opened meanwhile keeps its own details", async () => {
    const answer = deferred<void>();
    const libraryPort = {
      workDetail: vi.fn(async ({ folderId }: { folderId: string }) => detail(folderId)),
      setManualCode: vi.fn(() => answer.promise),
    } as unknown as LibraryPort;
    const job = { refreshSubtitleStatus: vi.fn() } as unknown as ScrapeJob;
    const { result, rerender } = renderHook(({ selectedWork }) => {
      const [works, setWorks] = useState<LibraryWork[]>([]);
      return useOpenedWorkHost({ libraryPort, sessionId: "s", selectedWork, job, works, setWorks, setPageError: vi.fn(), refreshSummary: vi.fn() });
    }, { initialProps: { selectedWork: "A" } });
    await act(async () => {});
    let saved!: Promise<string>;
    act(() => { saved = result.current.saveCode("NEW-1"); });
    expect(result.current.detail).toMatchObject({ folderId: "A", manualCode: "NEW-1" });
    await act(async () => rerender({ selectedWork: "B" }));
    expect(result.current.detail?.folderId).toBe("B");
    await act(async () => { answer.reject({ code: "invalid_input" }); await saved; });
    expect(result.current.detail).toEqual(detail("B"));

    // The same refusal while the work is still open does go back.
    vi.mocked(libraryPort.setManualCode).mockRejectedValueOnce({ code: "invalid_input" });
    await act(async () => { expect(await result.current.saveCode("NEW-2")).toBe("invalid"); });
    expect(result.current.detail).toEqual(detail("B"));
  });
});

describe("O6 a refused cover goes back only on the work it was chosen for", () => {
  const work = (folderId: string) => ({
    folderId, cover: null, stills: [{ id: `${folderId}-1`, modifiedAt: null }, { id: `${folderId}-2`, modifiedAt: null }],
  }) as unknown as WorkDetail;

  it("the cover of the work opened meanwhile stays, and so does a newer choice", async () => {
    const answers = new Map<string, ReturnType<typeof deferred<void>>>();
    const worksPort = {
      workDetail: vi.fn(async ({ folderId }: { folderId: string }) => work(folderId)),
      setWorkCover: vi.fn(({ imageEntryId }: { imageEntryId: string }) => {
        const answer = deferred<void>();
        answers.set(imageEntryId, answer);
        return answer.promise;
      }),
    } as unknown as CollectionWorksPort;
    const libraryPort = { workDetail: never } as unknown as LibraryPort;
    const job = { refreshSubtitleStatus: vi.fn() } as unknown as ScrapeJob;
    const setWorks = vi.fn();
    const works: LibraryWork[] = [];
    const { result, rerender } = renderHook(({ selectedWork }) =>
      useOpenedWorkHost({ libraryPort, worksPort, sessionId: "s", selectedWork, job, works, setWorks, setPageError: vi.fn(), refreshSummary: vi.fn() }),
    { initialProps: { selectedWork: "A" } });
    const cover = () => result.current.openedDetail?.cover?.entryId ?? null;
    const refuse = (id: string) => act(async () => answers.get(id)!.reject({ code: "network" }));
    await act(async () => {});
    act(() => result.current.onSetCover("A-1"));
    expect(cover()).toBe("A-1");
    await act(async () => rerender({ selectedWork: "B" }));
    act(() => result.current.onSetCover("B-1"));
    await refuse("A-1");
    expect(cover()).toBe("B-1");
    act(() => result.current.onSetCover("B-2"));
    await refuse("B-1");
    expect(cover()).toBe("B-2");
  });
});

describe("U1 the search panel and a lost focus", () => {
  it("O5 closes when the focus arrives on a node outside after it was lost", () => {
    const field = document.body.appendChild(document.createElement("div"));
    const input = field.appendChild(document.createElement("input"));
    const outside = document.body.appendChild(document.createElement("button"));
    onTestFinished(() => { field.remove(); outside.remove(); });
    const onClose = vi.fn();
    render(<SearchOverlay anchor={field} history={["海边"]} supportedFilters={[]} activeFilter={null}
      onFilterChange={vi.fn()} onSubmit={vi.fn()} onRemoveHistory={vi.fn()} onClearHistory={vi.fn()} onClose={onClose} />);
    act(() => input.focus());
    act(() => screen.getByRole("button", { name: "移除 海边" }).focus());
    act(() => (document.activeElement as HTMLElement).blur());
    expect(onClose).not.toHaveBeenCalled();
    act(() => outside.focus());
    expect(onClose).toHaveBeenCalled();
  });

  it("stays open when the focused element is removed or the window loses the focus, closes for a node outside", () => {
    const field = document.body.appendChild(document.createElement("div"));
    const input = field.appendChild(document.createElement("input"));
    const outside = document.body.appendChild(document.createElement("button"));
    onTestFinished(() => { field.remove(); outside.remove(); });
    const onClose = vi.fn();
    render(<SearchOverlay anchor={field} history={["海边", "夜空"]} supportedFilters={[]} activeFilter={null}
      onFilterChange={vi.fn()} onSubmit={vi.fn()} onRemoveHistory={vi.fn()} onClearHistory={vi.fn()} onClose={onClose} />);
    const remove = screen.getByRole("button", { name: "移除 海边" });
    remove.focus();
    fireEvent.focusOut(remove, { relatedTarget: null });
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.focusOut(remove, { relatedTarget: input });
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.focusOut(remove, { relatedTarget: outside });
    expect(onClose).toHaveBeenCalledOnce();
  });
});
