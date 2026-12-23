import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { ComponentProps } from "react";
import { CollectionTree } from "../../src/features/collections/components/CollectionTree";
import { CollectionPageHeader } from "../../src/features/collections/components/CollectionPageHeader";
import { CollectionsPage } from "../../src/features/collections/CollectionsPage";
import { filterCollectionEntries, sortCollectionEntries, toCollectionEntry } from "../../src/features/collections/collectionItems";
import type { CollectionNode, CollectionsPort } from "../../src/domain/collections";
import type { DriveEntry } from "../../src/domain/drive";
import { ChildCollectionStrip } from "../../src/features/collections/components/ChildCollectionStrip";
import { CollectionOverview } from "../../src/features/collections/components/CollectionOverview";
import { CollectionPickerDialog } from "../../src/features/collections/components/CollectionPickerDialog";
import { createSidebarNavItems } from "../../src/app/routes";

const root: CollectionNode = { collectionId: "root", parentId: null, name: "合集根", itemCount: 2, directItemCount: 1, createdAtMs: 1, updatedAtMs: 1 };
const child: CollectionNode = { collectionId: "child", parentId: "root", name: "子合集", itemCount: 1, directItemCount: 1, createdAtMs: 2, updatedAtMs: 2 };
const grandchild: CollectionNode = { collectionId: "grandchild", parentId: "child", name: "孙合集", itemCount: 0, directItemCount: 0, createdAtMs: 3, updatedAtMs: 3 };
const file = (id: string, name: string, kind: "file" | "folder" = "file", sizeBytes: number | null = 1, modifiedAt: string | null = "2026-01-01T00:00:00Z"): DriveEntry => ({ id, name, kind, category: kind === "folder" ? "folder" : "doc", sizeBytes, modifiedAt, starred: false });

const headerProps: ComponentProps<typeof CollectionPageHeader> = {
  tree: [root, child, grandchild], activeId: "child", view: "grid", filter: "", sortField: "addedAt", sortDirection: "desc",
  includeDescendants: false, trail: [], work: null, workCount: 0, onSelect: vi.fn(), onOverview: vi.fn(), onView: vi.fn(), onFilter: vi.fn(),
  onSort: vi.fn(), onIncludeDescendants: vi.fn(), onBack: vi.fn(), onTrail: vi.fn(),
};

function treeView(overrides: Partial<ComponentProps<typeof CollectionTree>> = {}) {
  const props: ComponentProps<typeof CollectionTree> = {
    tree: [root, child, grandchild], activeId: "root", expanded: ["root", "child"], createRootRequest: 0,
    onSelect: vi.fn(), onExpanded: vi.fn(), onCreate: vi.fn(async () => root), onRename: vi.fn(async () => undefined), onDelete: vi.fn(async () => undefined),
    onMove: vi.fn(async () => undefined), onMembershipDrop: vi.fn(async () => undefined), ...overrides,
  };
  const view = render(<CollectionTree {...props} />);
  return { ...view, props };
}

function pagePort(): CollectionsPort {
  const nodes = [root, child, grandchild];
  const entries = [file("direct", "直接文件.txt"), file("nested", "子级文件.txt")];
  return {
    listTree: vi.fn(async () => nodes), create: vi.fn(async () => root), rename: vi.fn(async () => root), move: vi.fn(async () => null),
    delete: vi.fn(async () => ({ root: { id: "root", parentId: null, name: "合集根", createdAt: 1, updatedAt: 1, sortKey: 1024 }, descendants: [], items: [] })),
    restore: vi.fn(async () => null), deletePreview: vi.fn(async () => ({ descendants: 0, distinctItems: 0 })),
    listItems: vi.fn(async (input) => (input.collectionId === "root" ? (input.includeDescendants ? entries : entries.slice(0, 1)) : []).map((entry, index) => ({ entryId: entry.id, addedAtMs: index + 100, entry }))),
    setMemberships: vi.fn(async () => null), removeItems: vi.fn(async () => null), entryMemberships: vi.fn(async () => []),
  };
}

describe("COL-2.2 collection hierarchy", () => {
  it("col_2h_indent_capped_at_level_4", () => {
    const nodes = Array.from({ length: 6 }, (_, index): CollectionNode => ({ collectionId: `n${index}`, parentId: index ? `n${index - 1}` : null, name: `层级 ${index + 1}`, itemCount: index === 0 ? 1 : 0, directItemCount: 0, createdAtMs: index, updatedAtMs: index }));
    render(<CollectionTree tree={nodes} activeId="n0" expanded={nodes.map((node) => node.collectionId)} createRootRequest={0} onSelect={() => {}} onExpanded={() => {}} onCreate={async () => root} onRename={async () => undefined} onDelete={async () => undefined} onMove={async () => {}} onMembershipDrop={async () => {}} />);
    const rows = screen.getAllByRole("treeitem").map((item) => item.querySelector<HTMLElement>(".mp-collection-tree-row")!.style.getPropertyValue("--tree-indent-px"));
    expect(rows[0]).toBe("0px");
    expect(rows[3]).toBe(rows[4]); expect(rows[4]).toBe(rows[5]); expect(rows[3]).toBe("36px");
    expect(screen.getByRole("treeitem", { name: "层级 2" }).querySelector('[data-icon="collection"]')).toBeInTheDocument();
    expect(screen.getByRole("treeitem", { name: "层级 2" })).not.toHaveTextContent("0");
  });

  it("col_2h_child_card_mosaic_max_3", () => {
    const thumbnails = new Map([["child", ["a", "b", "c", "d"] as const]]);
    render(<ChildCollectionStrip children={[child]} previews={thumbnails} onOpen={() => {}} />);
    const card = screen.getByRole("button", { name: /子合集/ });
    expect(card.querySelectorAll(".mp-collection-card-mosaic img")).toHaveLength(3);
    expect(card.children[0]).toHaveAttribute("data-icon", "collection");
    expect(card.children[1]).toHaveClass("mp-collection-card-copy");
    expect(card.children[1]).toHaveTextContent("子合集");
    expect(card.children[1]).toHaveTextContent("0 个子合集 · 1 个项目");
    expect(card.children[2]).toHaveClass("mp-collection-card-mosaic");
  });

  it("col_2h_overview_card_keeps_copy_between_icon_and_mosaic", () => {
    const posters = [toCollectionEntry(file("poster-1", "海报 1.jpg")), toCollectionEntry(file("poster-2", "海报 2.jpg"))];
    render(<CollectionOverview roots={[root]} allNodes={[root, child]} shelves={new Map([["root", { count: 2, posters }]])} thumbnails={new Map(posters.map(({ id }) => [id, `https://preview.invalid/${id}.jpg`]))} onOpen={() => {}} />);
    const card = screen.getByRole("button", { name: /合集根/ });
    expect(card.children[0]).toHaveClass("mp-cinema-fan");
    expect(card.children[1]).toHaveClass("mp-collection-card-copy");
    expect(card.children[1]).toHaveTextContent("合集根");
    expect(card.children[1]).toHaveTextContent("1 个子合集，2 部作品");
  });

  it("col_2h_collection_icon_used_everywhere", async () => {
    const port = pagePort();
    render(<><CollectionTree tree={[root, child]} activeId="root" expanded={["root"]} createRootRequest={0} onSelect={() => {}} onExpanded={() => {}} onCreate={async () => root} onRename={async () => undefined} onDelete={async () => undefined} onMove={async () => {}} onMembershipDrop={async () => {}} /><CollectionPageHeader {...headerProps} treeCollapsed onShowTree={() => {}} /><CollectionOverview roots={[root]} allNodes={[root, child]} onOpen={() => {}} /><ChildCollectionStrip children={[child]} onOpen={() => {}} /><CollectionPickerDialog port={port} sessionId="icon" entryIds={[]} onClose={() => {}} /></>);
    // Every surface that names a collection carries the icon itself.
    const carriers = [screen.getByRole("treeitem", { name: "合集根" }), document.querySelector(".mp-collection-show-tree"),
      document.querySelector(".mp-child-collection-card")];
    for (const carrier of carriers) expect(carrier?.querySelector('[data-icon="collection"]')).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole("dialog").querySelector('[data-icon="collection"]')).toBeInTheDocument());
    const icon = document.querySelector<SVGElement>('[data-icon="collection"]')!;
    expect(icon).toHaveAttribute("viewBox", "0 0 24 24");
    expect(icon.querySelectorAll("path")).toHaveLength(2);
    expect(icon.querySelectorAll("rect")).toHaveLength(1);
    expect(icon.querySelectorAll("[opacity], [fill]")).toHaveLength(0);
    expect(icon).toHaveAttribute("stroke-width", "1.8");
    const navigation = createSidebarNavItems({ activePage: "collections", canListFacet: false, hasTransfers: false, transferBadge: 0, showTrash: false, canListShares: false, hasCollections: true, onFiles: vi.fn(), onTransfers: vi.fn(), onTrash: vi.fn(), onNavigate: vi.fn() });
    expect(navigation.find((item) => item.id === "collections")?.icon).toBe("collection");
  });

  it("col_2d_tree_aria_and_roving_tabindex", () => {
    treeView({ expanded: ["root"] });
    const tree = screen.getByRole("tree", { name: "合集树" });
    const rootItem = screen.getByRole("treeitem", { name: "合集根" });
    const childItem = screen.getByRole("treeitem", { name: "子合集" });
    expect(tree).toBeVisible(); expect(rootItem).toHaveAttribute("aria-level", "1"); expect(rootItem).toHaveAttribute("aria-expanded", "true");
    expect(childItem).toHaveAttribute("aria-level", "2"); expect(rootItem).toHaveAttribute("aria-selected", "true");
    expect(screen.getAllByRole("treeitem").filter((item) => item.getAttribute("tabindex") === "0")).toHaveLength(1);
  });

  it("col_2d_tree_keyboard", async () => {
    const initial = treeView({ expanded: [] }); const props = initial.props;
    const rootItem = screen.getByRole("treeitem", { name: "合集根" });
    act(() => { rootItem.focus(); fireEvent.keyDown(rootItem, { key: "ArrowRight" }); });
    expect(props.onExpanded).toHaveBeenCalledWith(["root"]);
    initial.unmount();
    const expanded = treeView({ expanded: ["root", "child"] });
    const activeRoot = screen.getByRole("treeitem", { name: "合集根" }); act(() => { activeRoot.focus(); fireEvent.keyDown(activeRoot, { key: "ArrowRight" }); });
    expect(screen.getByRole("treeitem", { name: "子合集" })).toHaveFocus();
    const key = (name: string, value: string) => { const item = screen.getByRole("treeitem", { name }); act(() => { item.focus(); fireEvent.keyDown(item, { key: value }); }); };
    key("合集根", "ArrowDown"); expect(screen.getByRole("treeitem", { name: "子合集" })).toHaveFocus();
    key("子合集", "ArrowUp"); expect(screen.getByRole("treeitem", { name: "合集根" })).toHaveFocus();
    key("子合集", "ArrowRight"); expect(expanded.props.onExpanded).not.toHaveBeenCalled(); expect(screen.getByRole("treeitem", { name: "孙合集" })).toHaveFocus();
    key("孙合集", "ArrowRight"); expect(screen.getByRole("treeitem", { name: "孙合集" })).toHaveFocus();
    key("孙合集", "ArrowLeft"); expect(screen.getByRole("treeitem", { name: "子合集" })).toHaveFocus();
    key("子合集", "ArrowLeft"); expect(expanded.props.onExpanded).toHaveBeenCalledWith(["root"]);
    expanded.unmount();
    const collapsedChild = treeView({ expanded: ["root"] });
    const childOnly = screen.getByRole("treeitem", { name: "子合集" }); childOnly.focus(); fireEvent.keyDown(childOnly, { key: "ArrowLeft" }); expect(screen.getByRole("treeitem", { name: "合集根" })).toHaveFocus();
    collapsedChild.unmount();
    const collapsed = treeView({ expanded: [] });
    const collapsedRoot = screen.getByRole("treeitem", { name: "合集根" }); act(() => { collapsedRoot.focus(); fireEvent.keyDown(collapsedRoot, { key: "ArrowLeft" }); }); expect(collapsedRoot).toHaveFocus();
    fireEvent.keyDown(collapsedRoot, { key: "Enter" }); fireEvent.keyDown(collapsedRoot, { key: " " });
    expect(collapsed.props.onSelect).toHaveBeenCalledTimes(2);
    fireEvent.keyDown(collapsedRoot, { key: "Home" }); fireEvent.keyDown(collapsedRoot, { key: "End" });
    collapsed.unmount();
    const expandedAgain = treeView({ expanded: ["root", "child"] });
    fireEvent.keyDown(screen.getByRole("treeitem", { name: "合集根" }), { key: "End" }); expect(screen.getByRole("treeitem", { name: "孙合集" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("treeitem", { name: "孙合集" }), { key: "Home" }); expect(screen.getByRole("treeitem", { name: "合集根" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("treeitem", { name: "合集根" }), { key: "F2" }); expect(await screen.findByRole("textbox", { name: "合集新名称" })).toBeVisible();
    fireEvent.keyDown(screen.getByRole("textbox", { name: "合集新名称" }), { key: "Escape" });
    fireEvent.keyDown(screen.getByRole("treeitem", { name: "合集根" }), { key: "Delete" }); await waitFor(() => expect(expandedAgain.props.onDelete).toHaveBeenCalledWith("root"));
  });

  it("col_2d_focus_after_delete_and_move", async () => {
    const { props } = treeView({ tree: [root, { ...child, collectionId: "sibling", parentId: null, name: "旁边合集" }], expanded: [] });
    const rootItem = screen.getByRole("treeitem", { name: "合集根" }); act(() => { rootItem.focus(); fireEvent.keyDown(rootItem, { key: "Delete" }); });
    await waitFor(() => expect(screen.getByRole("treeitem", { name: "旁边合集" })).toHaveFocus());
    fireEvent.mouseOver(screen.getByRole("treeitem", { name: "合集根" })); fireEvent.click(screen.getByRole("button", { name: "合集根 操作" })); fireEvent.click(screen.getByRole("menuitem", { name: "移动到…" }));
    fireEvent.click(screen.getByRole("combobox", { name: "目标合集" }));
    fireEvent.click(screen.getByRole("option", { name: "旁边合集" }));
    fireEvent.click(screen.getByRole("button", { name: "移动" }));
    await waitFor(() => expect(props.onMove).toHaveBeenCalledWith("root", "sibling", null));
    await waitFor(() => expect(screen.getByRole("treeitem", { name: "合集根" })).toHaveFocus());
  });

  it("col_2d_failed_move_stays_in_the_dialog_with_error_and_retry", async () => {
    const onMove = vi.fn()
      .mockRejectedValueOnce(new Error("move failed"))
      .mockResolvedValueOnce(undefined);
    treeView({ tree: [root, { ...child, collectionId: "sibling", parentId: null, name: "旁边合集" }], expanded: [], onMove });
    const rootItem = screen.getByRole("treeitem", { name: "合集根" });
    fireEvent.mouseOver(rootItem); fireEvent.click(screen.getByRole("button", { name: "合集根 操作" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "移动到…" }));
    fireEvent.click(screen.getByRole("combobox", { name: "目标合集" }));
    fireEvent.click(screen.getByRole("option", { name: "旁边合集" }));
    fireEvent.click(screen.getByRole("button", { name: "移动" }));

    expect(await screen.findByText("移动失败，请重试")).toBeVisible();
    expect(screen.getByRole("dialog", { name: "移动到…" })).toBeVisible();
    expect(onMove).toHaveBeenCalledTimes(1);
    expect(onMove).toHaveBeenCalledWith("root", "sibling", null);
    expect(screen.getByRole("combobox", { name: "目标合集" })).toHaveTextContent("旁边合集");

    fireEvent.click(screen.getByRole("button", { name: "移动" }));
    await waitFor(() => expect(onMove).toHaveBeenCalledTimes(2));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "移动到…" })).toBeNull());
  });

  it("col_2e_breadcrumb", () => {
    const select = vi.fn();
    const overview = vi.fn();
    render(<CollectionPageHeader {...headerProps} activeId="grandchild" onSelect={select} onOverview={overview} />);
    const path = within(document.querySelector<HTMLElement>(".mp-collection-breadcrumb")!);
    fireEvent.click(path.getByRole("button", { name: "合集根" }));
    expect(select).toHaveBeenCalledWith("root");
    expect(path.getByRole("button", { name: "孙合集" })).toHaveAttribute("aria-current", "page");
    expect(path.getByRole("button", { name: "子合集" })).not.toHaveAttribute("aria-current");
    fireEvent.click(path.getAllByRole("button")[0]!);
    expect(overview).toHaveBeenCalledOnce();
  });

  it("col_2e_filter_by_name", () => {
    const entries = [file("1", "旅行照片"), file("2", "家庭Video"), file("3", "照片备份")];
    expect(filterCollectionEntries(entries, "  照片 ").map((entry) => entry.id)).toEqual(["1", "3"]);
    expect(filterCollectionEntries(entries, "VIDEO").map((entry) => entry.id)).toEqual(["2"]);
  });

  it("col_2e_sort_each_field_with_ties_and_nulls", () => {
    const entries = [file("b", "Beta", "file", null, null), file("a", "Alpha", "file", 10), file("folder", "Folder", "folder", null), file("c", "Alpha", "file", 10)];
    const added = new Map([["a", 5], ["b", 5], ["c", 2]]);
    expect(sortCollectionEntries(entries, "name", "asc", added).map((entry) => entry.id)).toEqual(["a", "c", "b", "folder"]);
    expect(sortCollectionEntries(entries, "size", "asc", added).map((entry) => entry.id)).toEqual(["folder", "a", "c", "b"]);
    expect(sortCollectionEntries(entries, "modifiedAt", "desc", added).map((entry) => entry.id).at(-1)).toBe("b");
    expect(sortCollectionEntries(entries, "addedAt", "desc", added).map((entry) => entry.id).slice(0, 2)).toEqual(["a", "b"]);
  });

  it("col_2e_view_mode_persists", async () => {
    const originalWidth = window.innerWidth;
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
    try {
      localStorage.clear(); const port = pagePort(); const props = { port, sessionId: "s", accountLabel: "acct", drivePort: {}, onPublishFeedback: vi.fn() };
      const first = render(<CollectionsPage {...props} />); const tree = await screen.findByRole("tree", { name: "合集树" }); fireEvent.click(tree.querySelector(".mp-collection-tree-name")!); fireEvent.click(screen.getByRole("button", { name: "网格视图" }));
      fireEvent.click(screen.getByRole("button", { name: "合集排序" }));
      fireEvent.click(screen.getByRole("menuitemradio", { name: "名称（升序）" }));
      expect(screen.getByRole("button", { name: "合集排序" })).toHaveTextContent("名称（升序）");
      expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true"); first.unmount();
      const second = render(<CollectionsPage {...props} />); fireEvent.click((await screen.findByRole("tree", { name: "合集树" })).querySelector(".mp-collection-tree-name")!); expect(await screen.findByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
      expect(await screen.findByRole("button", { name: "合集排序" })).toHaveTextContent("名称（升序）");
      second.rerender(<CollectionsPage {...props} accountLabel="acct2" />);
      expect(await screen.findByRole("button", { name: "合集排序" })).toHaveTextContent("加入时间（新到旧）");
      fireEvent.click(screen.getByRole("button", { name: "列表视图" }));
      second.rerender(<CollectionsPage {...props} />);
      expect(await screen.findByRole("button", { name: "合集排序" })).toHaveTextContent("名称（升序）");
      expect(screen.getByRole("button", { name: "网格视图" })).toHaveAttribute("aria-pressed", "true");
      second.rerender(<CollectionsPage {...props} accountLabel="acct2" />);
      expect(await screen.findByRole("button", { name: "合集排序" })).toHaveTextContent("加入时间（新到旧）");
      expect(screen.getByRole("button", { name: "列表视图" })).toHaveAttribute("aria-pressed", "true");
    } finally {
      Object.defineProperty(window, "innerWidth", { configurable: true, value: originalWidth });
    }
  });

  it("col_2c_parent_shows_children_and_toggle", async () => {
    localStorage.clear(); const port = pagePort(); render(<CollectionsPage port={port} sessionId="s" accountLabel="acct" drivePort={{}} onPublishFeedback={vi.fn()} />);
    fireEvent.click((await screen.findByRole("tree", { name: "合集树" })).querySelector(".mp-collection-tree-name")!); expect(screen.getByRole("region", { name: "子合集" })).toBeVisible();
    fireEvent.click(screen.getByLabelText("包含子合集内容")); await waitFor(() => expect(port.listItems).toHaveBeenCalledWith(expect.objectContaining({ collectionId: "root", includeDescendants: true })));
  });

  it("col_2e_added_at_column", async () => {
    localStorage.clear(); const port = pagePort(); render(<CollectionsPage port={port} sessionId="s" accountLabel="acct" drivePort={{}} onPublishFeedback={vi.fn()} />);
    fireEvent.click((await screen.findByRole("tree", { name: "合集树" })).querySelector(".mp-collection-tree-name")!); fireEvent.click(screen.getByRole("button", { name: "列表视图" })); expect(await screen.findByText("加入时间")).toBeVisible();
  });

  it("col_2f_drag_within_collections_adds_or_moves", () => {
    const { props } = treeView({ expanded: ["root"] }); const item = screen.getByRole("button", { name: "子合集" });
    const dataTransfer = { setData: vi.fn(), getData: vi.fn(() => JSON.stringify({ kind: "entries", entryIds: ["file-1"] })), types: ["application/x-mypikpak-collection"], effectAllowed: "" };
    fireEvent.dragOver(item, { dataTransfer, clientY: 1 }); fireEvent.drop(item, { dataTransfer, shiftKey: false });
    expect(props.onMembershipDrop).toHaveBeenCalledWith(["file-1"], "child", false);
    fireEvent.dragOver(item, { dataTransfer, clientY: 1 });
    const shiftedDrop = new Event("drop", { bubbles: true, cancelable: true }); Object.defineProperty(shiftedDrop, "dataTransfer", { value: dataTransfer }); Object.defineProperty(shiftedDrop, "shiftKey", { value: true }); act(() => { item.dispatchEvent(shiftedDrop); });
    expect(props.onMembershipDrop).toHaveBeenCalledWith(["file-1"], "child", true);
  });

  it("hides empty-collection banner when sub-collections exist and shows child count", async () => {
    localStorage.clear();
    const port = { ...pagePort(), listItems: vi.fn(async () => []) };
    render(<CollectionsPage port={port} sessionId="s" accountLabel="acct" drivePort={{}} onPublishFeedback={vi.fn()} />);
    const tree = await screen.findByRole("tree", { name: "合集树" });
    fireEvent.click(tree.querySelector(".mp-collection-tree-name")!);
    await waitFor(() => expect(screen.getByRole("region", { name: "子合集" })).toBeVisible());
    expect(screen.queryByText("这个合集还是空的")).not.toBeInTheDocument();
    expect(screen.getByText("1 个子合集")).toBeVisible();
    // Navigating into a leaf sub-collection with 0 items and 0 children still shows the empty state.
    fireEvent.doubleClick(screen.getByRole("button", { name: /子合集/ }));
    await waitFor(() => expect(screen.getByRole("button", { name: /孙合集/ })).toBeVisible());
    expect(screen.queryByText("这个合集还是空的")).not.toBeInTheDocument();
    fireEvent.doubleClick(screen.getByRole("button", { name: /孙合集/ }));
    await waitFor(() => expect(screen.getByText("这个合集还是空的")).toBeVisible());
  });
});
