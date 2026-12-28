// @vitest-environment jsdom
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi, beforeEach } from "vitest";
import { syntheticScrape } from "../../preview/scenarios/libraryScrape";
import { syntheticOrganize } from "../../preview/scenarios/libraryOrganize";
import { LibraryPage } from "./support/scrapeJob";
import { importFoldersToLibrary } from "../../src/app/WorkspacePages/libraryImport";
import type { LibraryPort, LibraryRoot, LibraryWork } from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";
import { zhCN } from "../../src/locales/zh-CN";

const SESSION = "session-ux01";
const ACCOUNT = "account-ux01";
const EMPTY_PAGE = { works: [] as LibraryWork[], nextCursor: null, total: 0 };

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const driveFolder = (id: string, name: string): DriveEntry => ({
  id,
  name,
  kind: "folder",
  category: "folder",
  sizeBytes: null,
  modifiedAt: null,
  starred: false,
});

function makePort(overrides: Partial<LibraryPort> = {}): LibraryPort {
  return {
    ...syntheticScrape(() => [], (s) => s),
    ...syntheticOrganize((s) => s),
    rootsList: vi.fn(async () => [] as LibraryRoot[]),
    rootsImport: vi.fn(async () => ({ added: 1, merged: 0, alreadyIn: 0 })),
    rootsMergeCount: vi.fn(async () => 0),
    rootRemove: vi.fn(async () => undefined),
    rootsContains: vi.fn(async () => [] as string[]),
    worksPage: vi.fn(async () => ({ ...EMPTY_PAGE })),
    facets: vi.fn(async () => []),
    entitiesPage: vi.fn(async () => ({ items: [], nextCursor: null, total: 0 })),
    workDetail: vi.fn(async () => { throw new Error("not_found"); }),
    workDetails: vi.fn(async () => []),
    tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })),
    tagRename: vi.fn(async () => ({ mergeRequired: null, affectedWorks: 0, opIds: [] })),
    tagDelete: vi.fn(async () => ({ affectedWorks: 0, opIds: [] })),
    syncNow: vi.fn(async () => undefined),
    onLibraryChanged: vi.fn(async () => () => undefined),
    setManualCode: vi.fn(async () => undefined),
    actorPhotosStart: vi.fn(async () => ({ jobId: "photo-job", total: 0 })),
    actorPhotosCancel: vi.fn(async () => undefined),
    actorPhotoUrls: vi.fn(async () => []),
    onActorPhotosProgress: vi.fn(async () => () => undefined),
    candidatePictures: vi.fn(async () => ({ pictures: [] })),
    workLength: vi.fn(async () => ({ minutes: null })),
    siteOpen: vi.fn(async () => ({ passed: false })),
    siteForget: vi.fn(async () => undefined),
    siteState: vi.fn(async () => ({ known: false, needed: false })),
    ...overrides,
  };
}

const drivePort = {
  listDirectory: vi.fn(async (input: { parentId?: string | null }) =>
    input.parentId
      ? { items: [], nextCursor: null }
      : { items: [driveFolder("folder-new", "新作品文件夹")], nextCursor: null },
  ),
};

// LIB2-6: 导入… lives in the shell toolbar; give the portal an attached host.
function toolbarHost(): HTMLDivElement {
  const host = document.createElement("div");
  host.className = "mp-toolbar-actions-host-test";
  document.body.append(host);
  return host;
}

function mount(port: LibraryPort, feedback: (message: string, icon?: "check" | "alert") => void = vi.fn()) {
  return render(
    <LibraryPage
      toolbarActionsHost={toolbarHost()}
      libraryPort={port}
      drivePort={drivePort as never}
      sessionId={SESSION}
      accountKey={ACCOUNT}
      collectionsContent={() => null}
      onPublishFeedback={feedback}
      importFolders={(ids) => importFoldersToLibrary({ libraryPort: port, sessionId: SESSION, onPublishFeedback: feedback }, ids)}
      importStatus={{ state: "idle", revision: 0, event: null, imported: false }}
      onImportStateChange={() => undefined}
    />,
  );
}

beforeEach(() => {
  localStorage.clear();
});

describe("LIB-1a UX-01 optimistic import/remove with rollback", () => {
  it("lib_ux01_import_optimistic_then_rollback", async () => {
    const importCall = deferred<{ added: number; merged: number; alreadyIn: number }>();
    const port = makePort({ rootsImport: vi.fn(() => importCall.promise) });
    mount(port);
    const emptyTitle = await screen.findByRole("heading", { name: zhCN.library.emptyTitle });
    expect(emptyTitle).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "导入影库文件夹…" }));
    const row = await screen.findByRole("button", { name: "选择 新作品文件夹" });
    fireEvent.click(row);
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    // Same frame: the wall shell replaces the empty state while the port is pending.
    expect(screen.queryByRole("heading", { name: zhCN.library.emptyTitle })).toBeNull();
    expect(port.rootsImport).toHaveBeenCalledWith({
      expectedSessionId: SESSION,
      folderIds: ["folder-new"],
      contentKind: "jav",
    });

    await act(async () => {
      importCall.reject(new Error("ipc down"));
      await expect(importCall.promise).rejects.toThrow("ipc down");
    });
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: zhCN.library.emptyTitle })).toBeTruthy(),
    );
    expect(document.querySelector(".mp-inline-notice[role='alert']")?.textContent).toBe(
      zhCN.library.importFailed,
    );
  });

  it("LC-18 root removal and rollback update the library chips in the same frame", async () => {
    const root: LibraryRoot = { rootId: "root-a", contentKind: "jav", addedAtMs: 1 };
    const works: LibraryWork[] = [
      { folderId: "w1", rootId: "root-a", state: "failed", visible: true, code: "ABP-1", manualCode: null, title: "作品一", releaseDate: null, discoveredAtMs: 1, hasSubtitle: true, subtitleCount: 1 },
      { folderId: "w2", rootId: "root-a", state: "unscraped", visible: true, code: null, manualCode: null, title: null, releaseDate: null, discoveredAtMs: 2, hasSubtitle: false, subtitleCount: 0 },
    ];
    const kept: LibraryWork = { ...works[0]!, folderId: "kept", rootId: "root-b", title: "保留作品",
      state: "scraped", hasSubtitle: false, subtitleCount: 0 };
    const all = [...works, kept];
    const removeCall = deferred<void>();
    const port = makePort({
      rootsList: vi.fn(async () => [root, { ...root, rootId: "root-b" }]),
      worksPage: vi.fn(async ({ filter }) => {
        const matched = all.filter((work) => (!filter.state || work.state === filter.state)
          && (filter.subtitle !== true || work.hasSubtitle));
        return { works: matched, nextCursor: null, total: matched.length };
      }),
      rootRemove: vi.fn(() => removeCall.promise),
    });
    mount(port);
    // LUR2-12: the wall itself is the observable (the 最近加入 shelf is gone).
    await waitFor(() => expect(document.querySelectorAll(".mp-work-poster-card").length).toBeGreaterThan(0));

    fireEvent.click(screen.getByRole("button", { name: zhCN.library.manageRoots }));
    fireEvent.click(await screen.findByRole("menuitem", { name: zhCN.library.manageRoots }));
    expect(await screen.findByRole("button", { name: `${zhCN.library.facets.unscraped} 1` })).toBeVisible();
    fireEvent.click((await screen.findAllByRole("button", { name: "移除" }))[0]!);

    expect(screen.queryByText("作品一")).toBeNull();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.all} 1` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.unscraped} 0` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.failed} 0` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.subtitle} 0` })).toBeVisible();
    expect(port.rootRemove).toHaveBeenCalledWith({ expectedSessionId: SESSION, rootId: "root-a" });

    await act(async () => {
      removeCall.reject(new Error("ipc down"));
      await expect(removeCall.promise).rejects.toThrow("ipc down");
    });
    await waitFor(() => expect(document.querySelectorAll(".mp-work-poster-card").length).toBeGreaterThan(0));
    expect(document.querySelector(".mp-inline-notice[role='alert']")?.textContent).toBe(
      zhCN.library.removeFailed,
    );
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.all} 3` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.unscraped} 1` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.failed} 1` })).toBeVisible();
    expect(screen.getByRole("button", { name: `${zhCN.library.facets.subtitle} 1` })).toBeVisible();
  });

  it("lib_ux01_files_menu_import_optimistic_then_rollback", async () => {
    const importCall = deferred<{ added: number; merged: number; alreadyIn: number }>();
    const port = makePort({ rootsImport: vi.fn(() => importCall.promise) });
    const feedback = vi.fn();
    mount(port);
    expect(await screen.findByRole("heading", { name: zhCN.library.emptyTitle })).toBeTruthy();

    act(() => {
      void importFoldersToLibrary(
        { libraryPort: port, sessionId: SESSION, onPublishFeedback: feedback },
        ["folder-files"],
      );
    });

    // Same frame: the mounted library page shows the optimistic root row.
    expect(screen.queryByRole("heading", { name: zhCN.library.emptyTitle })).toBeNull();
    expect(port.rootsImport).toHaveBeenCalledWith({
      expectedSessionId: SESSION,
      folderIds: ["folder-files"],
      contentKind: "jav",
    });

    await act(async () => {
      importCall.reject(new Error("ipc down"));
      await expect(importCall.promise).rejects.toThrow("ipc down");
    });
    await act(async () => {
      await new Promise((done) => {
        setTimeout(done, 0);
      });
    });
    expect(screen.getByRole("heading", { name: zhCN.library.emptyTitle })).toBeTruthy();
    expect(document.querySelector(".mp-inline-notice[role='alert']")?.textContent).toBe(
      zhCN.library.importFailed,
    );
    expect(feedback).toHaveBeenCalledWith(zhCN.library.importFailed, "alert");
  });

  it("LC-14 the wall uses a folder name or unnamed text without leaking the id", async () => {
    const root: LibraryRoot = { rootId: "root-a", contentKind: "jav", addedAtMs: 1 };
    const base: LibraryWork = { folderId: "internal-folder-123", rootId: root.rootId, state: "noCode",
      visible: true, code: null, manualCode: null, title: null, releaseDate: null,
      discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0 };
    const works = [{ ...base, folderName: "相册目录" }, { ...base, folderId: "internal-folder-456", folderName: null }];
    const { container } = mount(makePort({ rootsList: vi.fn(async () => [root]),
      worksPage: vi.fn(async () => ({ works, nextCursor: null, total: works.length })) }));
    await waitFor(() => expect(container.querySelectorAll(".mp-work-poster-card")).toHaveLength(2));
    expect(container.textContent).not.toMatch(/internal-folder-/);
    expect(screen.getByText("相册目录")).toBeVisible();
    expect(screen.getByText("未命名作品")).toBeVisible();
    for (const node of container.querySelectorAll("[aria-label], [title]")) {
      expect(node.getAttribute("aria-label") ?? "").not.toMatch(/internal-folder-/);
      expect(node.getAttribute("title") ?? "").not.toMatch(/internal-folder-/);
    }
  });

  it("lib_b2_page_uses_injected_import", async () => {
    const port = makePort();
    const importFolders = vi.fn(async () => undefined);
    render(
      <LibraryPage
        toolbarActionsHost={toolbarHost()}
        libraryPort={port}
        drivePort={drivePort as never}
        sessionId={SESSION}
        accountKey={ACCOUNT}
        collectionsContent={() => null}
        onPublishFeedback={vi.fn()}
        importFolders={importFolders}
        importStatus={{ state: "indexing", revision: 1, event: null, imported: false }}
        onImportStateChange={vi.fn()}
      />,
    );

    // The injected snapshot drives the import notice without touching the app store.
    expect(screen.getByText(zhCN.library.indexing)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "导入影库文件夹…" }));
    fireEvent.click(await screen.findByRole("button", { name: "选择 新作品文件夹" }));
    fireEvent.click(screen.getByRole("button", { name: "导入" }));

    await waitFor(() => expect(importFolders).toHaveBeenCalledWith(["folder-new"]));
    expect(port.rootsImport).not.toHaveBeenCalled();
  });

  it("UI-12 / LC-81 scrape and find-subtitle have their own icons and no words in the selection bar", async () => {
    const root: LibraryRoot = { rootId: "root-a", contentKind: "jav", addedAtMs: 1 };
    const work: LibraryWork = {
      folderId: "w-1", rootId: root.rootId, state: "unscraped", visible: true,
      code: "ABP-888", manualCode: null, title: "示例作品", releaseDate: null,
      discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
    };
    const { container } = mount(makePort({
      rootsList: vi.fn(async () => [root]),
      worksPage: vi.fn(async () => ({ works: [work], nextCursor: null, total: 1 })),
    }));
    await waitFor(() => expect(container.querySelector(".mp-work-poster-card")).toBeTruthy());
    fireEvent.click(container.querySelector(".mp-work-poster")!);
    const bar = await waitFor(() => document.querySelector<HTMLElement>('.mp-selection-bar[data-open="true"]')!);
    const scrapeBtn = within(bar).getByRole("button", { name: "刮削" });
    const subtitleBtn = within(bar).getByRole("button", { name: "查找字幕" });
    expect(scrapeBtn.querySelector("[data-icon]")?.getAttribute("data-icon")).toBe("sparkle");
    // LC-81: the bar has icons only; the name is the accessible one.
    expect([...bar.querySelectorAll("button")].map((button) => [button.getAttribute("aria-label"), button.textContent]))
      .toEqual([["刮削", ""], ["编辑标签…", ""], ["查找字幕", ""]]);
    expect(subtitleBtn.querySelector("[data-icon]")?.getAttribute("data-icon")).toBe("captions");
  });

  it("UI-8 library header omits empty selection slot and compacts tools before selection summary while always keeping clear button", async () => {
    const { LibraryHeader } = await import("../../src/features/library/components/LibraryHeader");
    const { SelectionSummary } = await import("../../src/components");
    let rowWidth = 1040;
    const rectSpy = vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains("mp-content-title-row")) return new DOMRect(0, 0, rowWidth, 36);
      if (this.classList.contains("mp-segmented")) return new DOMRect(0, 0, 320, 36);
      if (this.classList.contains("mp-lib-header-tools")) {
        const isCompact = this.closest(".mp-lib-header--compact-tools, .mp-lib-header--compact-all, .mp-lib-header--compact") !== null;
        return new DOMRect(0, 0, isCompact ? 68 : 160, 36);
      }
      if (this.classList.contains("mp-selection-header")) {
        const short = this.textContent === "1";
        return new DOMRect(0, 0, short ? 68 : 120, 36);
      }
      return new DOMRect(0, 0, 48, 36);
    });
    const scrollSpy = vi.spyOn(HTMLElement.prototype, "scrollWidth", "get").mockImplementation(function (this: HTMLElement) {
      if (this.classList.contains("mp-page-title")) return 44;
      return 0;
    });
    try {
      const renderHeader = (count: number) => (
        <LibraryHeader
          selectionCount={count}
          selectionLabel={`已选 ${count} 部`}
          selection={count > 0 ? (
            <SelectionSummary count={count} text={`已选 ${count} 部`} clearLabel="取消选择" onClear={vi.fn()} />
          ) : null}
          onClearSelection={vi.fn()}
          onScrapeAll={vi.fn()}
          segment="works"
          onSegment={vi.fn()}
          onManage={vi.fn()}
          manageExpanded={false}
        />
      );
      const view = render(renderHeader(0));
      expect(document.querySelector(".mp-lib-header-selection-slot")).toBeNull();
      expect(document.querySelector(".mp-selection-header")).toBeNull();

      // At 1040 wide with 1 selected: wide tools (with text) + full summary (已选 1 部 ⊖).
      view.rerender(renderHeader(1));
      expect(screen.getByRole("button", { name: "刮削全部未刮削" })).toHaveTextContent("刮削全部未刮削");
      expect(document.querySelector(".mp-selection-header")).toHaveTextContent("已选 1 部");
      expect(screen.getByRole("button", { name: "取消选择" })).toBeInTheDocument();

      // Narrow step 1 (width 560): tools lose text, summary stays complete 「已选 1 部 ⊖」.
      rowWidth = 560;
      view.unmount();
      const step1 = render(renderHeader(1));
      expect(screen.getByRole("button", { name: "刮削全部未刮削" })).toHaveTextContent("");
      expect(document.querySelector(".mp-selection-header")).toHaveTextContent("已选 1 部");
      expect(screen.getByRole("button", { name: "取消选择" })).toBeInTheDocument();
      step1.unmount();

      // Narrow step 2 (width 490): tools without text, summary compact 「1 ⊖」, ⊖ still present.
      rowWidth = 490;
      render(renderHeader(1));
      expect(screen.getByRole("button", { name: "刮削全部未刮削" })).toHaveTextContent("");
      expect(document.querySelector(".mp-selection-header")).toHaveTextContent("1");
      expect(document.querySelector(".mp-selection-header")).not.toHaveTextContent("已选");
      expect(screen.getByRole("button", { name: "取消选择" })).toBeInTheDocument();
    } finally {
      rectSpy.mockRestore();
      scrollSpy.mockRestore();
    }
  });
});
