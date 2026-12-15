// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { Shelf } from "../../../src/features/library/components/Shelf";
import { PosterWall } from "../../../src/components/works/PosterWall";
import { EntitySegment } from "../../../src/features/library/components/EntitySegment";
import { TagList } from "../../../src/features/library/components/TagList";
import { WorkStills } from "../../../src/components/works/WorkStills";
import { CollectionImportDialog } from "../../../src/components/import/CollectionImportDialog";
import type { LibraryEntity, LibraryWork } from "../../../src/domain/library";
import type { DriveEntry } from "../../../src/domain/drive";
import type { WorkSummary } from "../../../src/domain/collectionWorks";

afterEach(cleanup);

const still: DriveEntry = { id: "still-1", name: "剧照.jpg", kind: "file", category: "image", sizeBytes: 1000, modifiedAt: null, starred: false };

const work = (id: string): LibraryWork => ({
  folderId: id, rootId: "root", state: "scraped", visible: true, code: `ABP-${id}`, manualCode: null,
  title: `作品 ${id}`, releaseDate: null, discoveredAtMs: 1, hasSubtitle: false, subtitleCount: 0,
});

const resume: WorkSummary = {
  folderId: "w1", coverage: "complete", isWork: true, videoCount: 1, imageCount: 0,
  subtitleCount: 0, countsTruncated: false, cover: null, firstVideoId: "video-1",
  resume: { entryId: "video-1", positionMs: 30, durationMs: 100, updatedAtMs: 5 },
};

const actor = (id: number, name: string): LibraryEntity => ({ entityId: id, kind: "actor", name, count: 3, avatarEntryId: null, recentFolderIds: [] });
const series = (id: number, name: string): LibraryEntity => ({ entityId: id, kind: "series", name, count: 3, avatarEntryId: null, recentFolderIds: [] });
const tag = (id: number, name: string): LibraryEntity => ({ entityId: id, kind: "tag", name, count: 3, avatarEntryId: null, recentFolderIds: [] });

function entitySegment(items: LibraryEntity[], kind: "actors" | "series") {
  const onOpen = vi.fn();
  render(<EntitySegment
    segment={kind} items={items} total={items.length} query="" sort="count"
    onQuery={() => {}} onSort={() => {}} loading={false} error=""
    thumbnailUrls={new Map()} coverFor={() => undefined}
    onOpen={onOpen} onOpenTag={() => {}} onRenameTag={() => {}} onDeleteTag={() => {}}
  />);
  return onOpen;
}

function posterWallProps() {
  return {
    entries: [work("w1"), work("w2")].map((item) => ({ id: item.folderId, name: item.title ?? item.folderId, kind: "folder" as const, category: "folder" as const, sizeBytes: null, modifiedAt: null, starred: false })),
    summaries: {},
    thumbnailUrls: new Map<string, string>(),
    selectedIds: [] as string[],
    onVisible: () => {},
    onOpen: vi.fn(),
    onPlay: vi.fn(),
    onSelect: vi.fn(),
    onClearSelection: vi.fn(),
    onContext: vi.fn(),
  };
}

describe("CONS-R14 click model", () => {
  it("cons_r14_cards_do_not_open_on_click", () => {
    const wall = posterWallProps();
    const wallView = render(<PosterWall {...wall} />);
    fireEvent.click(wallView.container.querySelector(".mp-work-poster-title")!);
    expect(wall.onSelect).toHaveBeenCalledTimes(1);
    expect(wall.onOpen).not.toHaveBeenCalled();
    wallView.unmount();

    const onShelfOpen = vi.fn();
    const onShelfSelect = vi.fn();
    const shelf = render(<Shelf title="继续观看" works={[work("w1")]} summaries={{ w1: resume }} onOpen={onShelfOpen} onSelect={onShelfSelect} onContext={() => {}} />);
    fireEvent.click(shelf.container.querySelector(".mp-work-poster-title")!);
    expect(onShelfSelect).toHaveBeenCalledTimes(1);
    expect(onShelfOpen).not.toHaveBeenCalled();
    shelf.unmount();

    const onEntityOpen = entitySegment([actor(101, "演员甲"), actor(102, "演员乙")], "actors");
    fireEvent.click(screen.getByRole("option", { name: /演员甲/ }));
    expect(onEntityOpen).not.toHaveBeenCalled();
    cleanup();

    const onSeriesOpen = entitySegment([series(201, "系列甲")], "series");
    fireEvent.click(screen.getByRole("option", { name: /系列甲/ }));
    expect(onSeriesOpen).not.toHaveBeenCalled();
    cleanup();

    const onTagOpen = vi.fn();
    const tags = render(<TagList items={[tag(501, "标签甲")]} onOpen={onTagOpen} onRename={() => {}} onDelete={() => {}} />);
    fireEvent.click(tags.container.querySelector(".mp-lib-tag-row")!);
    expect(onTagOpen).not.toHaveBeenCalled();
    tags.unmount();

    const onStillOpen = vi.fn();
    const stills = render(<WorkStills stills={[still]} coverId={null} thumbnails={new Map()} onOpen={onStillOpen} onSetCover={() => {}} />);
    fireEvent.click(screen.getByRole("option", { name: "剧照 剧照.jpg" }));
    expect(onStillOpen).not.toHaveBeenCalled();
    stills.unmount();
  });

  it("lur2_9_entity_card_single_click_selects_double_click_opens", () => {
    const onOpen = entitySegment([actor(101, "演员甲"), actor(102, "演员乙")], "actors");
    const first = screen.getByRole("option", { name: /演员甲/ });
    fireEvent.click(first);
    expect(first).toHaveAttribute("aria-selected", "true");
    expect(screen.getByLabelText("已选 1 项")).toBeInTheDocument();
    fireEvent.doubleClick(first);
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ entityId: 101 }));
  });

  it("lur2_r17_double_click_leaves_no_selection", () => {
    const onOpen = entitySegment([actor(101, "演员甲"), actor(102, "演员乙")], "actors");
    const first = screen.getByRole("option", { name: /演员甲/ });
    fireEvent.click(first);
    expect(screen.getByLabelText("已选 1 项")).toBeInTheDocument();
    fireEvent.doubleClick(first);
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(screen.queryByLabelText(/已选 \d+ 项/)).toBeNull();
    expect(screen.getByRole("option", { name: /演员甲/ })).toHaveAttribute("aria-selected", "false");
    expect(screen.queryByRole("button", { name: "打开" })).toBeNull();
  });

  it("lur2_r17_arrow_keys_move_roving_focus", () => {
    entitySegment([actor(101, "演员甲"), actor(102, "演员乙"), actor(103, "演员丙")], "actors");
    const first = screen.getByRole("option", { name: /演员甲/ });
    expect(first).toHaveAttribute("tabindex", "0");
    first.focus();
    fireEvent.keyDown(first, { key: "ArrowRight" });
    expect(screen.getByRole("option", { name: /演员乙/ })).toHaveAttribute("tabindex", "0");
    expect(document.activeElement).toBe(screen.getByRole("option", { name: /演员乙/ }));
    fireEvent.keyDown(document.activeElement!, { key: "Enter" });
  });

  it("lur2_9_entity_right_click_opens_menu_and_blank_click_clears", () => {
    entitySegment([series(201, "系列甲"), series(202, "系列乙")], "series");
    const first = screen.getByRole("option", { name: /系列甲/ });
    fireEvent.contextMenu(first);
    expect(first).toHaveAttribute("aria-selected", "true");
    expect(screen.getByRole("menuitem", { name: "打开" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: "复制名称" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("menuitem", { name: "复制名称" }));
    // Blank click on the grid background clears the selection.
    const grid = document.querySelector(".mp-lib-entity-grid")!;
    fireEvent.click(grid);
    expect(screen.getByRole("option", { name: /系列甲/ })).toHaveAttribute("aria-selected", "false");
  });

  it("lur2_9_shelf_card_context_menu", () => {
    const onContext = vi.fn();
    const view = render(<Shelf title="继续观看" works={[work("w1")]} summaries={{ w1: resume }} onOpen={vi.fn()} onSelect={vi.fn()} onContext={onContext} />);
    const card = view.container.querySelector(".mp-work-poster-card")!;
    fireEvent.contextMenu(card, { clientX: 40, clientY: 60 });
    expect(onContext).toHaveBeenCalledWith(expect.objectContaining({ id: "w1" }), card, 40, 60);
  });

  it("lur2_9_wall_card_selects_opens_and_clears", () => {
    const wall = posterWallProps();
    render(<PosterWall {...wall} />);
    const title = document.querySelector(".mp-work-poster-title")!;
    fireEvent.click(title);
    expect(wall.onSelect).toHaveBeenCalledWith("w1", { additive: false, range: false });
    fireEvent.doubleClick(title);
    expect(wall.onOpen).toHaveBeenCalledTimes(1);
    const article = document.querySelector<HTMLElement>(".mp-work-poster-card")!;
    fireEvent.keyDown(article, { key: "Enter" });
    expect(wall.onOpen).toHaveBeenCalledTimes(2);
    fireEvent.contextMenu(article, { clientX: 10, clientY: 12 });
    expect(wall.onContext).toHaveBeenCalled();
    const list = document.querySelector(".mp-work-poster-wall")!;
    fireEvent.pointerDown(list);
    fireEvent.pointerUp(list);
    fireEvent.click(list);
    expect(wall.onClearSelection).toHaveBeenCalled();
  });

  it("lur2_9_tag_single_click_selects_double_click_opens", () => {
    const onOpen = vi.fn();
    render(<TagList items={[tag(501, "标签甲"), tag(502, "标签乙")]} onOpen={onOpen} onRename={() => {}} onDelete={() => {}} />);
    const row = document.querySelector<HTMLElement>(".mp-lib-tag-row")!;
    fireEvent.click(row);
    expect(row).toHaveAttribute("aria-selected", "true");
    expect(onOpen).not.toHaveBeenCalled();
    fireEvent.doubleClick(row);
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ entityId: 501 }));
    fireEvent.keyDown(document.querySelector<HTMLElement>(".mp-lib-tag-row")!, { key: "Enter" });
    expect(onOpen).toHaveBeenCalledTimes(2);
    fireEvent.contextMenu(document.querySelector<HTMLElement>(".mp-lib-tag-row")!);
    expect(screen.getByRole("menuitem", { name: "打开" })).toBeInTheDocument();
    fireEvent.click(document.querySelector(".mp-lib-tag-list")!);
    expect(document.querySelector(".mp-lib-tag-row")).toHaveAttribute("aria-selected", "false");
  });

  it("lur2_9_still_single_click_selects", () => {
    const onOpen = vi.fn();
    render(<WorkStills stills={[still]} coverId={null} thumbnails={new Map()} onOpen={onOpen} onSetCover={() => {}} />);
    const option = screen.getByRole("option", { name: "剧照 剧照.jpg" });
    fireEvent.click(option);
    expect(option).toHaveAttribute("aria-selected", "true");
    expect(onOpen).not.toHaveBeenCalled();
    fireEvent.doubleClick(option);
    expect(onOpen).toHaveBeenCalledWith(still);
    fireEvent.keyDown(screen.getByRole("option", { name: "剧照 剧照.jpg" }), { key: "Enter" });
    expect(onOpen).toHaveBeenCalledTimes(2);
    fireEvent.contextMenu(screen.getByRole("option", { name: "剧照 剧照.jpg" }));
    expect(screen.getByRole("menuitem", { name: "设为封面" })).toBeInTheDocument();
    fireEvent.click(document.querySelector(".mp-work-stills")!);
    expect(screen.getByRole("option", { name: "剧照 剧照.jpg" })).toHaveAttribute("aria-selected", "false");
  });

  it("lur2_9_import_row_single_click_selects_double_click_enters", () => {
    const folderRow = { id: "folder", name: "文件夹", kind: "folder" as const, category: "folder" as const, sizeBytes: null, modifiedAt: null, starred: false, member: false };
    const fileRow = { id: "file", name: "文件.mp4", kind: "file" as const, category: "video" as const, sizeBytes: 10, modifiedAt: null, starred: false, member: false };
    const toggle = vi.fn();
    const enter = vi.fn();
    const browser = {
      path: [{ id: null, name: "全部文件" }], rows: [folderRow, fileRow], selected: new Map(), nextCursor: null,
      loadStatus: "ready" as const, appendStatus: "exhausted" as const, notice: "", focusId: "folder", scopeKey: "scope",
      setNotice: () => {}, setFocusId: () => {}, loadMore: () => {}, toggle, enter, back: () => {}, reset: () => {}, retry: () => {}, selectedParent: () => null,
    };
    render(<CollectionImportDialog open collectionName="合集" browser={browser as never} onClose={() => {}} onConfirm={() => {}} />);
    const folder = screen.getByRole("option", { name: /文件夹/ });
    fireEvent.click(folder);
    expect(toggle).toHaveBeenCalledWith(folderRow);
    expect(enter).not.toHaveBeenCalled();
    fireEvent.doubleClick(screen.getByRole("option", { name: /文件夹/ }));
    expect(enter).toHaveBeenCalledWith(folderRow);
    fireEvent.keyDown(screen.getByRole("option", { name: /文件夹/ }), { key: "Enter" });
    expect(enter).toHaveBeenCalledTimes(2);
    // Files toggle on click and stay in the list.
    fireEvent.click(screen.getByRole("option", { name: /文件\.mp4/ }));
    expect(toggle).toHaveBeenCalledWith(fileRow);
    expect(within(screen.getByRole("dialog")).getByText(/已选/)).toBeInTheDocument();
  });
});
