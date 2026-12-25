// @vitest-environment jsdom
import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PosterCard } from "../../src/components/works/PosterCard";
import { zhCN } from "../../src/locales/zh-CN";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import { SubtitleBadge, isSubtitleFile } from "../../src/features/library/components/SubtitleBadge";
import type { LibraryWorkDetail } from "../../src/domain/library";
import type { DriveEntry } from "../../src/domain/drive";
import { addStylesheets } from "./stylesheet-helpers";

const entry: DriveEntry = { id: "one", name: "ABP-123 作品", kind: "folder", category: "folder", sizeBytes: null, modifiedAt: null, starred: false };

const detail: LibraryWorkDetail = {
  folderId: "one", code: "ABP-123", manualCode: null, title: "示例作品", originalTitle: null,
  releaseDate: "2026-12-01", runtimeMin: 120, rating: 4.2, plot: null, source: "dmm", state: "scraped",
  actors: [], directors: [], tags: [], series: null, studio: null, label: null,
};

describe("LIB2-5 subtitle surfaces", () => {
  it("lib2_5_card_shows_subtitle_badge", () => {
    const view = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false} subtitleBadge={<SubtitleBadge />}
      onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    const badge = view.container.querySelector(".mp-work-poster-meta .mp-subtitle-badge");
    expect(badge?.textContent).toBe("字幕");
    view.unmount();
    const plain = render(<PosterCard labels={zhCN.shell.works.poster} entry={entry} selected={false}
      onOpen={vi.fn()} onPlay={vi.fn()} onSelect={vi.fn()} onContext={vi.fn()} />);
    expect(plain.container.querySelector(".mp-subtitle-badge")).toBeNull();
  });

  it("lib2_5_work_page_lists_subtitles", () => {
    const view = render(<MetadataSection
      detail={detail}
      subtitleCount={2}
      subtitleNames={["ABP-123.srt", "ABP-123.zh.ass"]}
      thumbnailUrls={new Map()}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn() }}
      sessionId="session"
      onOpenEntity={vi.fn()}
      onOpenTag={vi.fn()}
    />);
    const row = view.container.querySelector(".mp-lib-subtitle");
    expect(row?.querySelector(".mp-subtitle-badge")?.textContent).toBe("字幕");
    expect(row?.textContent).toContain("有（2 个）");
    expect(row?.textContent).toContain("ABP-123.srt");
    expect(row?.textContent).toContain("ABP-123.zh.ass");
    expect(isSubtitleFile("Movie.SRT")).toBe(true);
    expect(isSubtitleFile("Movie.ass")).toBe(true);
    expect(isSubtitleFile("Movie.ssa")).toBe(true);
    expect(isSubtitleFile("Movie.VTT")).toBe(true);
    expect(isSubtitleFile("Movie.srt.txt")).toBe(false);
  });

  it("UI-67 the failed download and its retry stand on one baseline", () => {
    const removeStyles = addStylesheets("features/library/library-entities.css");
    render(<MetadataSection detail={detail} subtitleCount={0} subtitleNames={[]} subtitleStatus="failed" onRetrySubtitle={vi.fn()}
      thumbnailUrls={new Map()} tagOptions={[]} port={{ tagsEdit: vi.fn() }} sessionId="session"
      onOpenEntity={vi.fn()} onOpenTag={vi.fn()} />);
    const message = screen.getByText("字幕下载失败");
    const row = message.parentElement!;
    expect(row).toContainElement(screen.getByRole("button", { name: "重试" }));
    expect(getComputedStyle(row).alignItems).toBe("baseline");
    expect(getComputedStyle(message).marginBottom).toMatch(/^0(px)?$/);
    removeStyles();
  });
});
