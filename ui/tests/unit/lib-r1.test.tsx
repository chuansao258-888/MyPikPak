import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { firstRowMaxHeight, rowPitchChanged } from "../../src/components/useRowPitch";
import { WorkPage } from "../../src/components/works/WorkPage";
import type { DriveEntry, WorkDetail } from "../../src/components/works/types";
import { reason } from "../../src/features/library/components/ScrapeRow";
import { zhCN } from "../../src/locales/zh-CN";

const folder: DriveEntry = { id: "work", name: "示例作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };
const video: DriveEntry = { id: "video-1", name: "第一集.mp4", kind: "file", category: "video", sizeBytes: 1000, modifiedAt: null, starred: false };

function detailWithCover(cover: WorkDetail["cover"]): WorkDetail {
  return { folderId: "work", coverage: "complete", cover, totalSizeBytes: 1000, videos: [{ entry: video, subtitleEntryIds: [], history: null }], stills: [], subfolders: [], others: [], alsoIn: [] };
}

function renderPage(detail: WorkDetail | null, onOpenStill: (entry: DriveEntry) => void) {
  return render(<WorkPage
    labels={zhCN.shell.works.workPage}
    folder={folder}
    detail={detail}
    thumbnails={new Map()}
    onPlay={() => {}}
    onReveal={() => {}}
    onDownload={() => {}}
    onAdd={() => {}}
    onOpenStill={onOpenStill}
    onSetCover={() => {}}
    onRemove={() => {}}
    onAlsoIn={() => {}}
  />);
}

describe("LIB-R1", () => {
  it("lib_r1_1_row_pitch_uses_tallest_card_in_row", () => {
    // Only the first rendered row counts; a taller card on a later row is ignored.
    expect(firstRowMaxHeight([
      { top: 0, height: 100 },
      { top: 0, height: 140 },
      { top: 0, height: 120 },
      { top: 240, height: 999 },
      { top: 240, height: 999 },
    ])).toBe(140);
    expect(firstRowMaxHeight([])).toBe(0);
  });

  it("lib_r1_1_row_pitch_ignores_subpixel_changes", () => {
    expect(rowPitchChanged(240, 240.4)).toBe(false);
    expect(rowPitchChanged(240, 239.6)).toBe(false);
    expect(rowPitchChanged(240, 241)).toBe(true);
    expect(rowPitchChanged(240, 239)).toBe(true);
  });

  it("lib_r1_2_cover_click_opens_viewer", () => {
    const onOpenStill = vi.fn();
    renderPage(detailWithCover({ entryId: "cover-1", modifiedAt: null, source: "auto" }), onOpenStill);
    const cover = screen.getByRole("button", { name: "查看封面" });
    fireEvent.click(cover);
    expect(onOpenStill).toHaveBeenCalledTimes(1);
    expect(onOpenStill.mock.calls[0]![0]).toMatchObject({ id: "cover-1", category: "image" });
  });

  it("lib_r1_2_no_cover_not_clickable", () => {
    const onOpenStill = vi.fn();
    const view = renderPage(detailWithCover(null), onOpenStill);
    expect(screen.queryByRole("button", { name: "查看封面" })).toBeNull();
    const cover = view.container.querySelector(".mp-work-cover");
    expect(cover?.tagName).toBe("DIV");
    if (cover) fireEvent.click(cover);
    expect(onOpenStill).not.toHaveBeenCalled();
  });

  it("lib_r1_3_upload_invalid_input_reason", () => {
    expect(reason("invalid_input", "upload")).toBe(zhCN.library.scrape.upload_rejected);
    // the scrape/code step keeps the 番号 hint
    expect(reason("invalid_input", "organize")).toBe(zhCN.library.scrape.invalid_input);
    expect(reason("invalid_input")).toBe(zhCN.library.scrape.invalid_input);
  });

  it("lib_r1_3_missing_code_still_interrupted", () => {
    expect(reason(null, "upload")).toBe(zhCN.library.scrape.interrupted);
    expect(reason(null)).toBe(zhCN.library.scrape.interrupted);
  });

  it("lib_r1_3_request_conflict_in_folder_and_rename_steps", () => {
    expect(reason("request_conflict", "organize")).toBe(zhCN.files.nameTakenFolder);
    expect(reason("request_conflict", "rename")).toBe(zhCN.files.nameTakenFile);
    expect(reason("request_conflict", "upload")).toBe("request_conflict");
  });
});
