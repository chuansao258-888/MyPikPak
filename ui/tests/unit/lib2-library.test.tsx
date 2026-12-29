// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ContentErrorBoundary } from "../../src/app/WorkspacePages/ContentErrorBoundary";
import { LibraryImportAction } from "../../src/features/library/components/LibraryImportAction";
import { LibraryWorkRoute } from "../../src/features/library/components/LibraryWorkRoute";
import type { ScrapeJob } from "../../src/features/library/scrapeJob";
import type { DriveEntry } from "../../src/domain/drive";
import type { LibraryWork } from "../../src/domain/library";
import type { WorkDetail } from "../../src/components/works/types";

afterEach(cleanup);

function scrapeJobStub(): ScrapeJob {
  return {
    open: false, rows: [], unfinished: [], works: [], busy: false, error: "", cursor: null, overwrite: false,
    setOverwrite: vi.fn(), check: vi.fn(), eligible: () => false, selected: [],
    startPreview: vi.fn(async () => {}), chooseCandidate: vi.fn(async () => {}), cancelPreview: vi.fn(),
    commitSelected: vi.fn(async () => {}), retryOp: vi.fn(async () => {}), discardOp: vi.fn(async () => {}),
    refreshOps: vi.fn(async () => {}),
    progressRows: [], progressVisible: false, progressLabel: "", progressError: "",
  } as unknown as ScrapeJob;
}

describe("LIB2-1 workspace content boundary", () => {
  it("lib2_1_error_boundary_contains_section_crash", async () => {
    let broken = true;
    function Section() {
      if (broken) throw new Error("section exploded");
      return <p>区块内容</p>;
    }
    const spy = vi.spyOn(console, "error").mockImplementation(() => {});
    try {
      render(<ContentErrorBoundary><Section /></ContentErrorBoundary>);
      expect(await screen.findByText("此页面暂时无法显示")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "重试" })).toBeInTheDocument();
      broken = false;
      fireEvent.click(screen.getByRole("button", { name: "重试" }));
      expect(await screen.findByText("区块内容")).toBeInTheDocument();
      expect(screen.queryByText("此页面暂时无法显示")).toBeNull();
    } finally {
      spy.mockRestore();
    }
  });
});

describe("LIB2-2 library work actions", () => {
  it("lib2_2_work_actions_are_wired", async () => {
    const folder: DriveEntry = {
      id: "work-1", name: "ABP-123 作品", kind: "folder", category: "folder",
      sizeBytes: null, modifiedAt: null, starred: false,
    };
    const video: DriveEntry = {
      id: "video-1", name: "ABP-123.mp4", kind: "file", category: "video",
      sizeBytes: 1024, modifiedAt: null, starred: false,
    };
    const detail: WorkDetail = {
      folderId: "work-1", coverage: "complete", cover: null, totalSizeBytes: 1024,
      videos: [{ entry: video, subtitleEntryIds: [], history: null }],
      stills: [], subfolders: [], others: [], alsoIn: [],
    };
    const work: LibraryWork = {
      folderId: "work-1", rootId: "root", state: "scraped", visible: true,
      code: "ABP-123", manualCode: null, title: "作品", releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
    };
    const onRevealWorkFolder = vi.fn();
    const onDownloadWork = vi.fn();
    const onAddWorkToCollection = vi.fn();
    render(<LibraryWorkRoute
      work={work}
      job={scrapeJobStub()}
      saveCode={async () => "ok" as const}
      metadataSection={null}
      folder={folder}
      detail={detail}
      thumbnails={new Map()}
      onVisibleThumbnails={() => {}}
      onPlay={() => {}}
      onSetCover={() => {}}
      onRevealWorkFolder={onRevealWorkFolder}
      onDownloadWork={onDownloadWork}
      onAddWorkToCollection={onAddWorkToCollection}
    />);

    fireEvent.click(screen.getByRole("button", { name: "下载" }));
    expect(onDownloadWork).toHaveBeenCalledWith([folder]);

    fireEvent.click(screen.getByRole("button", { name: "加入片单" }));
    expect(onAddWorkToCollection).toHaveBeenCalledWith("work-1");

    fireEvent.click(screen.getByRole("button", { name: "更多" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "打开所在文件夹" }));
    expect(onRevealWorkFolder).toHaveBeenCalledWith("work-1");
  });

  it("lc103_a_still_of_the_work_is_shown_in_its_folder_not_opened_as_one", async () => {
    const entry = (id: string, name: string, kind: DriveEntry["kind"], category: DriveEntry["category"]): DriveEntry =>
      ({ id, name, kind, category, sizeBytes: 1, modifiedAt: null, starred: false });
    const still = entry("still-1", "剧照.jpg", "file", "image");
    const onRevealEntry = vi.fn();
    const onRevealWorkFolder = vi.fn();
    render(<LibraryWorkRoute
      work={{ folderId: "work-1", rootId: "root", state: "scraped", visible: true, code: "ABP-123", manualCode: null, title: "作品",
        releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0 }}
      job={scrapeJobStub()} saveCode={async () => "ok" as const} metadataSection={null}
      folder={entry("work-1", "作品", "folder", "folder")}
      detail={{ folderId: "work-1", coverage: "complete", cover: null, totalSizeBytes: 2,
        videos: [{ entry: entry("video-1", "ABP-123.mp4", "file", "video"), subtitleEntryIds: [], history: null }],
        stills: [still], subfolders: [], others: [], alsoIn: [] }}
      thumbnails={new Map()} onVisibleThumbnails={() => {}} onPlay={() => {}} onSetCover={() => {}}
      onRevealWorkFolder={onRevealWorkFolder} onRevealEntry={onRevealEntry}
    />);
    fireEvent.contextMenu(document.querySelector('[data-work-thumbnail="still-1"]')!);
    fireEvent.click(await screen.findByRole("menuitem", { name: "打开所在文件夹" }));
    expect(onRevealEntry).toHaveBeenCalledWith(still);
    expect(onRevealWorkFolder).not.toHaveBeenCalled();
  });
});

describe("LIB2-6 import control", () => {
  it("lib2_6_import_uses_toolbar_action", async () => {
    const host = document.createElement("div");
    host.id = "toolbar-host";
    document.body.append(host);
    const onImport = vi.fn();
    try {
      const view = render(<LibraryImportAction host={host} active onImport={onImport} />);
      const button = await screen.findByRole("button", { name: "导入影库文件夹…" });
      expect(button.className).toContain("mp-btn--secondary");
      expect(button.className).toContain("mp-toolbar-action");
      expect(button.closest("#toolbar-host")).toBe(host);
      expect(button.querySelector("svg")).toBeTruthy();
      fireEvent.click(button);
      expect(onImport).toHaveBeenCalledOnce();
      view.unmount();

      render(<LibraryImportAction host={host} active={false} onImport={onImport} />);
      expect(screen.queryByRole("button", { name: "导入影库文件夹…" })).toBeNull();
      cleanup();
      render(<LibraryImportAction host={null} active onImport={onImport} />);
      expect(screen.queryByRole("button", { name: "导入影库文件夹…" })).toBeNull();
    } finally {
      host.remove();
    }
    await waitFor(() => expect(host.childElementCount).toBe(0));
  });
});
