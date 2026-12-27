// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryEntity, LibraryEntityPage, LibraryFacetValue, LibraryPort, LibraryTagGroup } from "../../src/domain/library";
import { FacetBar } from "../../src/features/library/components/FacetBar";
import { TagList } from "../../src/features/library/components/TagList";
import { useEntities } from "../../src/features/library/hooks/useEntities";
import { useFacets } from "../../src/features/library/hooks/useFacets";
import { EMPTY_LIBRARY_FILTER } from "../../src/features/library/hooks/useWorkRoute";
import { groupTags } from "../../src/features/library/state/tagGroups";

afterEach(cleanup);

const tag = (entityId: number, name: string, group?: LibraryTagGroup | null, count = 1): LibraryEntity => ({
  entityId, kind: "tag", name, group, count, avatarEntryId: null, recentFolderIds: [],
});

const facet = (entityId: number, name: string, group?: LibraryTagGroup | null): LibraryFacetValue => ({
  entityId, name, group, count: 1, avatarEntryId: null,
});

const tagList = (items: LibraryEntity[], onRename = vi.fn()) => render(<TagList
  items={items} onOpen={vi.fn()} onRename={onRename} onDelete={vi.fn()}
/>);

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

describe("LC-92 tag groups", () => {
  it("lc92_r3_groups_in_the_order_of_javlibrary", () => {
    const groups: Array<[LibraryTagGroup, string]> = [
      ["kind", "单体作品"], ["body", "长腿"], ["costume", "制服"], ["character", "偶像"],
      ["theme", "温泉"], ["medium", "4K"], ["play", "第一人称"], ["act", "中出"],
    ];
    tagList([tag(90, "自定义", null), ...groups.map(([group, name], index) => tag(index + 1, name, group))]);
    const rendered = screen.getAllByRole("group");
    expect(rendered.map((group) => group.getAttribute("aria-label"))).toEqual([
      "主题", "角色", "服装", "体型", "行为", "玩法", "类别", "媒体", "其他",
    ]);
    expect(screen.getAllByRole("listbox")).toHaveLength(1);
    const headings = Array.from(document.querySelectorAll(".mp-lib-tag-group-heading"));
    expect(headings).toHaveLength(9);
    expect(headings.map((heading) => heading.querySelector(".mp-lib-tag-group-name")?.textContent)).toEqual([
      "主题", "角色", "服装", "体型", "行为", "玩法", "类别", "媒体", "其他",
    ]);
    expect(headings.every((heading) => heading.querySelector(".mp-lib-tag-group-count")?.textContent === "1")).toBe(true);
  });

  it("lc92_r3_own_tags_stand_last_under_other", () => {
    const items = [
      tag(11, "自己的甲", undefined),
      tag(1, "温泉", "theme"),
      tag(12, "自己的乙", null),
      tag(2, "4K", "medium"),
    ];
    const grouped = groupTags(items);
    expect(grouped.map((group) => group.key)).toEqual(["theme", "medium", "other"]);
    expect(grouped.at(-1)?.items.map((item) => item.name)).toEqual(["自己的甲", "自己的乙"]);
    tagList(items);
    const groups = screen.getAllByRole("group");
    expect(groups.at(-1)).toHaveAttribute("aria-label", "其他");
    expect(within(groups.at(-1)!).getAllByRole("option").map((row) => row.textContent)).toEqual([
      "自己的甲1 部作品", "自己的乙1 部作品",
    ]);
  });

  it("lc92_r3_an_empty_group_is_not_shown", () => {
    const items = [tag(1, "温泉", "theme"), tag(2, "4K", "medium")];
    expect(groupTags(items).map((group) => group.key)).toEqual(["theme", "medium"]);
    tagList(items);
    expect(screen.getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["主题", "媒体"]);
    cleanup();
    tagList([tag(3, "偶像", "character")]);
    expect(screen.getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["角色"]);
    expect(screen.queryByRole("heading")).toBeNull();
  });

  it("lc92_r3_arrow_keys_cross_the_groups", () => {
    const onRename = vi.fn();
    tagList([tag(3, "偶像", "character"), tag(1, "温泉", "theme"), tag(2, "旅行", "theme")], onRename);
    const rows = () => Array.from(document.querySelectorAll<HTMLElement>(".mp-lib-tag-row"));
    expect(rows().map((row) => row.textContent)).toEqual(["温泉1 部作品", "旅行1 部作品", "偶像1 部作品"]);
    expect(rows().filter((row) => row.tabIndex === 0)).toHaveLength(1);
    rows()[0]!.focus();
    fireEvent.keyDown(rows()[0]!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(rows()[1]);
    fireEvent.keyDown(rows()[1]!, { key: "ArrowDown" });
    expect(document.activeElement).toBe(rows()[2]);
    expect(rows()[2]!.tabIndex).toBe(0);
    fireEvent.keyDown(rows()[2]!, { key: "ArrowUp" });
    expect(document.activeElement).toBe(rows()[1]);
    fireEvent.keyDown(rows()[1]!, { key: "ArrowLeft" });
    expect(document.activeElement).toBe(rows()[0]);
    fireEvent.keyDown(rows()[0]!, { key: "ArrowRight" });
    expect(document.activeElement).toBe(rows()[1]);
    fireEvent.keyDown(rows()[2]!, { key: " " });
    expect(rows()[2]).toHaveAttribute("aria-selected", "true");
    fireEvent.keyDown(rows()[2]!, { key: "F2" });
    expect(onRename).toHaveBeenCalledWith(expect.objectContaining({ entityId: 3 }), rows()[2]);
    fireEvent.contextMenu(rows()[2]!, { clientX: 20, clientY: 30 });
    expect(screen.getByRole("menuitem", { name: "打开" })).toBeInTheDocument();
  });

  it("lc92_r3_all_pages_are_read_for_tags", async () => {
    const second = deferred<LibraryEntityPage>();
    const entitiesPage = vi.fn()
      .mockResolvedValueOnce({ items: [tag(1, "甲", "theme"), tag(2, "乙", "character")], nextCursor: "page-2", total: 5 })
      .mockReturnValueOnce(second.promise)
      .mockResolvedValueOnce({ items: [tag(5, "戊", null)], nextCursor: null, total: null });
    const port = { entitiesPage } as unknown as LibraryPort;
    const { result, unmount } = renderHook(() => useEntities(port, "s", "tag"));
    await waitFor(() => expect(result.current.items).toHaveLength(2));
    expect(entitiesPage).toHaveBeenNthCalledWith(1, expect.objectContaining({ kind: "tag", limit: 500 }));
    await waitFor(() => expect(entitiesPage).toHaveBeenCalledTimes(2));
    expect(entitiesPage).toHaveBeenNthCalledWith(2, expect.objectContaining({ cursor: "page-2", limit: 500 }));
    await act(async () => {
      second.resolve({ items: [tag(3, "丙", "costume"), tag(4, "丁", "body")], nextCursor: "page-3", total: null });
      await second.promise;
    });
    await waitFor(() => expect(result.current.items).toHaveLength(5));
    expect(entitiesPage).toHaveBeenNthCalledWith(3, expect.objectContaining({ cursor: "page-3", limit: 500 }));
    expect(result.current.items.map((item) => item.entityId)).toEqual([1, 2, 3, 4, 5]);
    expect(result.current.total).toBe(5);
    expect(result.current.nextCursor).toBeNull();
    unmount();

    const actorPage = vi.fn(async () => ({ items: [tag(9, "演员", null)], nextCursor: "more", total: 2 }));
    const actorPort = { entitiesPage: actorPage } as unknown as LibraryPort;
    renderHook(() => useEntities(actorPort, "s", "actor"));
    await waitFor(() => expect(actorPage).toHaveBeenCalledTimes(1));
    expect(actorPage).toHaveBeenCalledWith(expect.objectContaining({ kind: "actor", limit: 200 }));
    await act(async () => { await Promise.resolve(); });
    expect(actorPage).toHaveBeenCalledTimes(1);
  });

  it("lc92_r3_the_picker_has_the_groups", async () => {
    const values = Array.from({ length: 200 }, (_, index) =>
      facet(501 + index, `标签 ${index + 1}`, index % 2 === 0 ? "theme" : "medium"));
    const view = render(<FacetBar filter={{ ...EMPTY_LIBRARY_FILTER }} facets={{ tag: values }}
      onChange={vi.fn()} sort="added" onSort={vi.fn()} total={200} unscraped={0} failed={0} subtitled={0} />);
    fireEvent.click(screen.getByRole("button", { name: /^标签/ }));
    expect(screen.getAllByRole("menuitemcheckbox")).toHaveLength(200);
    const menu = screen.getByRole("menu");
    expect(within(menu).getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["主题", "媒体"]);
    const search = screen.getByRole("textbox", { name: "搜索标签" });
    fireEvent.change(search, { target: { value: "制服" } });
    view.rerender(<FacetBar filter={{ ...EMPTY_LIBRARY_FILTER }} facets={{ tag: [facet(901, "制服", "costume")] }}
      onChange={vi.fn()} sort="added" onSort={vi.fn()} total={1} unscraped={0} failed={0} subtitled={0} />);
    expect(within(menu).getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["服装"]);
    expect(within(menu).getByRole("heading", { name: "服装" })).toBeInTheDocument();

    const facets = vi.fn(async () => []);
    renderHook(() => useFacets({ facets } as unknown as LibraryPort, "s", EMPTY_LIBRARY_FILTER, { kind: "tag", query: "" }));
    await waitFor(() => expect(facets).toHaveBeenCalledWith(expect.objectContaining({ kind: "tag", limit: 200 })));
  });

  it("lc92_r4_a_renamed_tag_moves_to_its_group", () => {
    const original = [tag(3, "自建标签", null), tag(1, "温泉", "theme"), tag(2, "偶像", "character")];
    const view = tagList(original);
    expect(screen.getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["主题", "角色", "其他"]);
    expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual(["温泉1 部作品", "偶像1 部作品", "自建标签1 部作品"]);
    view.rerender(<TagList items={[tag(3, "制服", "costume"), tag(1, "温泉", "theme"), tag(2, "偶像", "character")]}
      onOpen={vi.fn()} onRename={vi.fn()} onDelete={vi.fn()} />);
    expect(screen.getAllByRole("group").map((group) => group.getAttribute("aria-label"))).toEqual(["主题", "角色", "服装"]);
    expect(screen.getAllByRole("option").map((row) => row.textContent)).toEqual(["温泉1 部作品", "偶像1 部作品", "制服1 部作品"]);
  });
});
