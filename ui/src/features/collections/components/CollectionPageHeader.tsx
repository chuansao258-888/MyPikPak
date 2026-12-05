import type { ReactNode } from "react";
import { Icon, PageHeader, type CollectionViewMode } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";
import type { CollectionSortDirection, CollectionSortField } from "../collectionItems";
import { CollectionBreadcrumb } from "./CollectionBreadcrumb";
import { ChildCollectionStrip } from "./ChildCollectionStrip";

interface Props {
  tree: CollectionNode[]; activeId: string | null; view: CollectionViewMode; visibleCount: number;
  filter: string; sortField: CollectionSortField; sortDirection: CollectionSortDirection; includeDescendants: boolean;
  onView: (view: CollectionViewMode) => void; onFilter: (value: string) => void;
  onSort: (field: CollectionSortField, direction: CollectionSortDirection) => void;
  onIncludeDescendants: (value: boolean) => void; onSelect: (id: string) => void; children?: ReactNode;
}

export function CollectionPageHeader({ tree, activeId, view, visibleCount, filter, sortField, sortDirection, includeDescendants, onView, onFilter, onSort, onIncludeDescendants, onSelect, children }: Props) {
  const sort = (value: string) => { const [field, direction] = value.split("-") as [CollectionSortField, CollectionSortDirection]; onSort(field, direction); };
  return <>
    <PageHeader title={activeId ? <CollectionBreadcrumb tree={tree} activeId={activeId} onSelect={onSelect} /> : "合集"}
      meta={activeId ? `${visibleCount} 个项目 · 本地合集` : "本地多级合集，不修改云盘目录结构"}
      controls={<div className="mp-view-toggle mp-lit">
        <button type="button" className="mp-view-toggle-btn" aria-label="网格视图" aria-pressed={view === "grid"} onClick={() => onView("grid")}><Icon name="grid" size={16} /></button>
        <button type="button" className="mp-view-toggle-btn" aria-label="列表视图" aria-pressed={view === "list"} onClick={() => onView("list")}><Icon name="list" size={16} /></button>
      </div>} />
    {activeId && <div className="mp-collection-local-controls">
      <input aria-label="在合集中筛选" placeholder="筛选名称" value={filter} onChange={(event) => onFilter(event.target.value)} />
      <label>排序<select aria-label="合集排序" value={`${sortField}-${sortDirection}`} onChange={(event) => sort(event.target.value)}>
        <option value="addedAt-desc">加入时间（新到旧）</option><option value="addedAt-asc">加入时间（旧到新）</option><option value="name-asc">名称（升序）</option><option value="name-desc">名称（降序）</option><option value="size-asc">大小（升序）</option><option value="size-desc">大小（降序）</option><option value="modifiedAt-desc">修改时间（新到旧）</option><option value="modifiedAt-asc">修改时间（旧到新）</option>
      </select></label>
      <label><input type="checkbox" checked={includeDescendants} onChange={(event) => onIncludeDescendants(event.target.checked)} />包含子合集内容</label>
    </div>}
    {activeId && <ChildCollectionStrip children={tree.filter((node) => node.parentId === activeId)} onOpen={onSelect} />}
    {children}
  </>;
}
