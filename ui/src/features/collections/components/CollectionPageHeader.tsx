import type { ReactNode } from "react";
import { Icon, IconButton, type CollectionViewMode } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";
import type { CollectionSortDirection, CollectionSortField } from "../collectionItems";
import { ChildCollectionStrip } from "./ChildCollectionStrip";
import { collectionPath } from "../collectionPath";

interface Props {
  hostedInLibrary?: boolean;
  tree: CollectionNode[]; activeId: string | null; view: CollectionViewMode;
  filter: string; sortField: CollectionSortField; sortDirection: CollectionSortDirection; includeDescendants: boolean;
  onView: (view: CollectionViewMode) => void; onFilter: (value: string) => void;
  onSort: (field: CollectionSortField, direction: CollectionSortDirection) => void;
  onIncludeDescendants: (value: boolean) => void; onSelect: (id: string) => void; children?: ReactNode;
  onOverview: () => void; onBack: () => void;
  trail: readonly { id: string; name: string }[]; onTrail: (index: number) => void;
  work: { id: string; name: string } | null;
  workCount: number;
  folderCount?: number;
  treeCollapsed?: boolean; onShowTree?: () => void;
  childPreviews?: ReadonlyMap<string, readonly string[]>;
  onImport?: () => void;
  selectionSummary?: ReactNode;
  /** SEL-R2: rendered before the trailing selection summary, only on selectable views. */
  selectAll?: ReactNode;
  /** CONS-R9: title-row refresh; rendered as the shared 28 px IconButton like FilesPage. */
  onRefresh?: () => void;
  refreshLabel?: string;
}

export function CollectionPageHeader({ hostedInLibrary = false, tree, activeId, view, filter, sortField, sortDirection, includeDescendants, onView, onFilter, onSort, onIncludeDescendants, onSelect, onOverview, onBack, trail, onTrail, work, workCount, folderCount = 0, children, treeCollapsed, onShowTree, childPreviews, onImport, selectionSummary, selectAll, onRefresh, refreshLabel }: Props) {
  const sort = (value: string) => { const [field, direction] = value.split("-") as [CollectionSortField, CollectionSortDirection]; onSort(field, direction); };
  const path = collectionPath(tree, activeId);
  const workOpen = Boolean(work);
  const showControls = Boolean(activeId && !trail.length && !workOpen);
  const showViewToggle = Boolean(activeId && !workOpen);
  const title = trail.at(-1)?.name ?? path.at(-1)?.name ?? (hostedInLibrary ? "片单" : "我的影库");
  const childNodes = activeId ? tree.filter((node) => node.parentId === activeId) : [];
  const meta = !activeId
    ? `${tree.filter((node) => node.parentId === null).length} 个${hostedInLibrary ? "片单" : "合集"}，${workCount} 部作品`
    : trail.length
      ? `${folderCount} 个项目`
      : workCount === 0 && childNodes.length > 0
        ? `${childNodes.length} 个子合集`
        : `${workCount} 项`;
  return <header className="mp-cinema-header">
    <div className="mp-work-route-bar">
      {activeId && <button type="button" className="mp-cinema-back" aria-label="返回" onClick={onBack}><Icon name="chevron-left" size={16} /></button>}
      {treeCollapsed && <button type="button" className="mp-collection-show-tree" aria-label={`${hostedInLibrary ? "显示片单树" : "显示合集树"}（Ctrl+Shift+B）`} aria-expanded="false" aria-controls="mp-collection-tree-panel" onClick={onShowTree}><Icon name="collection" size={16} />{hostedInLibrary ? "显示片单树" : "显示合集树"}</button>}
      <nav className="mp-collection-breadcrumb" aria-label="合集路径">
        <button type="button" aria-current={!activeId ? "page" : undefined} onClick={onOverview}>{hostedInLibrary ? "全部片单" : "全部合集"}</button>
        {path.map((node, index) => <span key={node.collectionId}><span aria-hidden="true"> / </span><button type="button" aria-current={!trail.length && !workOpen && index === path.length - 1 ? "page" : undefined} onClick={() => onSelect(node.collectionId)}>{node.name}</button></span>)}
        {trail.map((entry, index) => <span key={entry.id}><span aria-hidden="true"> / </span><button type="button" aria-current={!workOpen && index === trail.length - 1 ? "page" : undefined} onClick={() => onTrail(index)}>{entry.name}</button></span>)}
        {work && <span><span aria-hidden="true"> / </span><button type="button" aria-current="page" onClick={() => onTrail(trail.length)}>{work.name}</button></span>}
      </nav>
    </div>
    {!workOpen && <div className="mp-cinema-title"><h1 tabIndex={-1} title={title}>{title}</h1>
      <span className="mp-cinema-meta">{meta}</span>
      {/* BRW-B22-R2: the summary lives in the title row (like PageHeader's rightSlot), so selecting never moves the list.
          SEL-R2: 全选 joins the same pushed group, before the summary; the 40px title row already fits the 36px button. */}
      {/* CONS-R9: refresh is a title-row tool in the same centred group (tools → 全选 → summary). */}
      {(selectAll || (onRefresh && refreshLabel)) ? <div className="mp-header-end" style={{ marginInlineStart: "auto", alignSelf: "center", display: "inline-flex", alignItems: "center", gap: 8 }}>
        {onRefresh && refreshLabel && <IconButton size="sm" className="mp-glass mp-lit mp-press" label={refreshLabel} onClick={onRefresh}><Icon name="refresh" size={15} /></IconButton>}
        {selectAll}{selectionSummary}</div> : selectionSummary}
      {showViewToggle && <div className="mp-view-toggle mp-cinema-view-toggle mp-lit" style={selectAll || (onRefresh && refreshLabel) ? { marginInlineStart: 0 } : undefined}>
        <IconButton size="sm" className="mp-view-toggle-btn" label="网格视图" aria-pressed={view === "grid"} onClick={() => onView("grid")}>海报</IconButton>
        <IconButton size="sm" className="mp-view-toggle-btn" label="列表视图" aria-pressed={view === "list"} onClick={() => onView("list")}>列表</IconButton>
      </div>}
    </div>}
    {showControls && <div className="mp-collection-local-controls">
      <input aria-label="在合集中筛选" placeholder="筛选名称" value={filter} onChange={(event) => onFilter(event.target.value)} />
      <label>排序<select aria-label="合集排序" value={`${sortField}-${sortDirection}`} onChange={(event) => sort(event.target.value)}>
        <option value="addedAt-desc">加入时间（新到旧）</option><option value="addedAt-asc">加入时间（旧到新）</option><option value="name-asc">名称（升序）</option><option value="name-desc">名称（降序）</option><option value="size-asc">大小（升序）</option><option value="size-desc">大小（降序）</option><option value="modifiedAt-desc">修改时间（新到旧）</option><option value="modifiedAt-asc">修改时间（旧到新）</option>
      </select></label>
      <label><input type="checkbox" checked={includeDescendants} onChange={(event) => onIncludeDescendants(event.target.checked)} />包含子合集内容</label>
      {onImport ? <button type="button" className="mp-btn mp-btn--secondary mp-btn--sm mp-lit mp-press mp-collection-import-trigger" onClick={onImport}><Icon name="plus" size={16} />导入…</button> : null}
    </div>}
    {showControls && <ChildCollectionStrip children={tree.filter((node) => node.parentId === activeId)} allNodes={tree} previews={childPreviews} onOpen={onSelect} />}
    {children}
  </header>;
}
