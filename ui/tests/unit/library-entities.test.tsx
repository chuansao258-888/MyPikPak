// @vitest-environment jsdom
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ActorGrid } from "../../src/features/library/components/ActorGrid";
import { EntityCardGrid } from "../../src/features/library/components/EntityCardGrid";
import { TagList } from "../../src/features/library/components/TagList";
import { addStylesheets } from "./stylesheet-helpers";
import { MetadataSection } from "../../src/features/library/components/MetadataSection";
import { EntitySegment } from "../../src/features/library/components/EntitySegment";
import { applyEntityToFilter, entitySegment, type LibraryEntity, type LibraryWorkDetail } from "../../src/domain/library";

const actor = (id: number, name: string, count: number, avatarEntryId: string | null = null): LibraryEntity => ({
  entityId: id, kind: "actor", name, count, avatarEntryId, recentFolderIds: [],
});

const detail: LibraryWorkDetail = {
  folderId: "work-1",
  code: "ABP-123",
  manualCode: null,
  title: "示例作品",
  originalTitle: null,
  releaseDate: "2026-10-14",
  runtimeMin: 128,
  rating: 4.5,
  plot: "简介",
  source: "dmm",
  state: "scraped",
  actors: [{ entityId: 101, name: "桜井みお", avatarEntryId: "avatar-1" }],
  directors: [{ entityId: 701, name: "監督示例", avatarEntryId: null }],
  tags: [
    { entityId: 501, name: "剧情", avatarEntryId: null },
    { entityId: 502, name: "4K", avatarEntryId: null },
  ],
  series: { entityId: 201, name: "夏の記憶", avatarEntryId: null },
  studio: { entityId: 301, name: "Moonlight", avatarEntryId: null },
  label: { entityId: 401, name: "Moonlight", avatarEntryId: null },
};

describe("LIB-1c entity surfaces", () => {
  it("lib_b06_actor_grid_counts_and_initials", () => {
    const view = render(<ActorGrid
      items={[actor(1, "桜井みお", 48, "avatar-1"), actor(2, "白石ゆな", 41)]}
      thumbnailUrls={new Map([["avatar-1", "blob:avatar"]])}
      onOpen={vi.fn()}
    />);
    expect(screen.getByText("48 部作品")).toBeTruthy();
    expect(screen.getByText("41 部作品")).toBeTruthy();
    expect(view.container.querySelector(".mp-lib-avatar img")?.getAttribute("src")).toBe("blob:avatar");
    const initials = [...view.container.querySelectorAll(".mp-lib-avatar")].map((node) => node.textContent);
    expect(initials).toContain("白");
  });

  it("UI-32 counts an entity once, and the found count only appears while filtering", () => {
    const base = {
      segment: "actors" as const,
      items: [actor(1, "甲", 7), actor(2, "乙", 3)],
      total: 2,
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
    const view = render(<EntitySegment {...base} query="" />);
    expect(view.container.querySelector(".mp-library-entity-total")).toBeNull();
    expect(screen.queryByText("共 2 项")).toBeNull();
    view.unmount();
    const filtered = render(<EntitySegment {...base} query="甲" />);
    expect(filtered.getByText("找到 2 项")).toBeInTheDocument();
    filtered.unmount();
  });

  it("lib_b06_entity_page_prefilters", () => {
    expect(applyEntityToFilter({ query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }, "actor", 7)).toMatchObject({ actorIds: [7] });
    expect(applyEntityToFilter({ query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }, "series", 8)).toMatchObject({ seriesId: 8 });
    expect(applyEntityToFilter({ query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }, "studio", 9)).toMatchObject({ studioId: 9 });
    expect(applyEntityToFilter({ query: "", actorIds: [], tagIds: [], directorIds: [], seriesId: null, studioId: null, labelId: null, state: null, subtitle: null }, "tag", 10)).toMatchObject({ tagIds: [10] });
  });

  // CONS-R14/R10: a single click selects the tag row; double-click opens it.
  it("lib_b06_tag_single_click_selects_double_click_opens", () => {
    const onOpen = vi.fn();
    render(<TagList
      items={[{ entityId: 501, kind: "tag", name: "剧情", count: 12, avatarEntryId: null, recentFolderIds: [] }]}
      onOpen={onOpen} onRename={vi.fn()} onDelete={vi.fn()}
    />);
    const row = screen.getByRole("option", { name: /剧情/ });
    fireEvent.click(row);
    expect(onOpen).not.toHaveBeenCalled();
    expect(row).toHaveAttribute("aria-selected", "true");
    fireEvent.doubleClick(row);
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ entityId: 501 }));
  });

  it("ui71_tag_row_truncates_long_name_and_keeps_count_single_line_with_gap", () => {
    const removeStyles = addStylesheets("components/works/truncate.css", "features/library/library-entities.css");
    try {
      const longName = "这是一个非常非常长的标签名称用来验证单行省略不会挤压作品计数";
      const tagView = render(<TagList
        items={[{ entityId: 601, kind: "tag", name: longName, count: 128, avatarEntryId: null, recentFolderIds: [] }]}
        onOpen={vi.fn()} onRename={vi.fn()} onDelete={vi.fn()}
      />);
      const row = tagView.container.querySelector<HTMLElement>(".mp-lib-tag-row")!;
      const name = tagView.container.querySelector<HTMLElement>(".mp-lib-tag-row-name")!;
      const count = tagView.container.querySelector<HTMLElement>(".mp-lib-tag-row-count")!;
      expect(name).toHaveAttribute("title", longName);
      expect(getComputedStyle(row).gap).toBe("8px");
      expect(getComputedStyle(name).overflow).toBe("hidden");
      expect(getComputedStyle(name).textOverflow).toBe("ellipsis");
      expect(getComputedStyle(name).whiteSpace).toBe("nowrap");
      expect(getComputedStyle(count).flexShrink).toBe("0");
      expect(getComputedStyle(count).whiteSpace).toBe("nowrap");
      tagView.unmount();

      const seriesView = render(<EntityCardGrid
        items={[{ entityId: 701, kind: "series", name: longName, count: 42, avatarEntryId: null, recentFolderIds: [] }]}
        coverFor={() => undefined} onOpen={vi.fn()}
      />);
      const cardName = seriesView.container.querySelector<HTMLElement>(".mp-lib-entity-card-name")!;
      const cardCount = seriesView.container.querySelector<HTMLElement>(".mp-lib-entity-count")!;
      expect(cardName).toHaveAttribute("title", longName);
      expect(getComputedStyle(cardName).overflow).toBe("clip visible");
      expect(getComputedStyle(cardName).textOverflow).toBe("ellipsis");
      expect(getComputedStyle(cardName).whiteSpace).toBe("nowrap");
      expect(getComputedStyle(cardCount).whiteSpace).toBe("nowrap");
      seriesView.unmount();
    } finally {
      removeStyles();
    }
  });

  it("lib_b06_back_navigation", () => {
    // LUR2-4/R6/R15: back is stack-based now; the kind→segment mapping drives
    // the highlighted segment and the 导演 trail level.
    expect(entitySegment("actor")).toBe("actors");
    expect(entitySegment("series")).toBe("series");
    expect(entitySegment("studio")).toBe("studios");
    expect(entitySegment("label")).toBe("studios");
    expect(entitySegment("tag")).toBe("tags");
    expect(entitySegment("director")).toBeNull();
  });

  it("lib_b07_metadata_section_links", () => {
    const onOpenEntity = vi.fn();
    const onOpenTag = vi.fn();
    render(<MetadataSection
      detail={detail}
      subtitleCount={0}
      subtitleNames={[]}
      thumbnailUrls={new Map()}
      tagOptions={[]}
      port={{ tagsEdit: vi.fn(async () => ({ tags: [], opIds: [] })) }}
      sessionId="s"
      onOpenEntity={onOpenEntity}
      onOpenTag={onOpenTag}
    />);
    // LUR2-3/R16: 番号/发行日期/时长 are plain text, not buttons.
    expect(screen.getByText("ABP-123")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "ABP-123" })).toBeNull();
    expect(screen.getByText("2026-10-14")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "2026-10-14" })).toBeNull();
    expect(screen.getByText("128 分钟")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "128 分钟" })).toBeNull();
    fireEvent.click(screen.getAllByRole("button", { name: "Moonlight" })[0]!);
    expect(onOpenEntity).toHaveBeenCalledWith("studio", expect.objectContaining({ entityId: 301 }));
    fireEvent.click(screen.getByRole("button", { name: "夏の記憶" }));
    expect(onOpenEntity).toHaveBeenCalledWith("series", expect.objectContaining({ entityId: 201 }));
    fireEvent.click(screen.getByRole("button", { name: "剧情" }));
    expect(onOpenTag).toHaveBeenCalledWith(expect.objectContaining({ entityId: 501 }));
  });

  it("lc145_entity_card_fan_renders_only_covered_slots_with_data_sheets", () => {
    const coverMap = new Map([
      ["f1", "blob:1"],
      ["f2", "blob:2"],
      ["f3", "blob:3"],
    ]);
    const makeEntity = (id: number, name: string, recentFolderIds: string[]): LibraryEntity => ({
      entityId: id, kind: "series", name, count: recentFolderIds.length, avatarEntryId: null, recentFolderIds,
    });
    const { container } = render(<EntityCardGrid
      items={[
        makeEntity(1, "空封面", []),
        makeEntity(2, "缺封面", ["missing-1", "missing-2"]),
        makeEntity(3, "单封面", ["f1", "missing-1"]),
        makeEntity(4, "双封面", ["f1", "missing-1", "f2"]),
        makeEntity(5, "三封面", ["f1", "f2", "f3", "missing-1"]),
      ]}
      coverFor={(id) => coverMap.get(id)}
      onOpen={vi.fn()}
    />);
    const fans = [...container.querySelectorAll<HTMLElement>(".mp-lib-fan")];
    expect(fans.map((fan) => fan.dataset.sheets)).toEqual(["0", "0", "1", "2", "3"]);
    expect(fans[0]!.querySelectorAll(".mp-lib-fan-slot")).toHaveLength(1);
    expect(fans[0]!.querySelector(".mp-lib-fan-fallback")?.textContent).toBe("空");
    expect(fans[1]!.querySelectorAll(".mp-lib-fan-slot")).toHaveLength(1);
    expect(fans[1]!.querySelector(".mp-lib-fan-fallback")?.textContent).toBe("缺");
    expect(fans[2]!.querySelectorAll(".mp-lib-fan-slot")).toHaveLength(1);
    expect(fans[2]!.querySelectorAll("img")).toHaveLength(1);
    expect(fans[3]!.querySelectorAll(".mp-lib-fan-slot")).toHaveLength(2);
    expect(fans[3]!.querySelectorAll("img")).toHaveLength(2);
    expect(fans[4]!.querySelectorAll(".mp-lib-fan-slot")).toHaveLength(3);
    expect(fans[4]!.querySelectorAll("img")).toHaveLength(3);
  });
});