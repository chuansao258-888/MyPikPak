import type { ReactNode } from "react";
import { PAGE_KEYS } from "../../../components/shortcuts";
import { ActionButton, BackButton, Checkbox, HeaderActionButton, Icon, IconButton, Input, SortMenu, ViewToggle, useCompactViewport, type CollectionViewMode } from "../../../components";
import type { CollectionNode } from "../../../domain/collections";
import type { CollectionSortDirection, CollectionSortField } from "../collectionItems";
import { ChildCollectionStrip } from "./ChildCollectionStrip";
import { collectionPath } from "../collectionPath";
import { zhCN } from "../../../locales/zh-CN";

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
  /** null on the overview until the shelves were read: the header then names the lists only. */
  workCount: number | null;
  /** LC-49/U5: false until what the header names (the lists, the open list) was read once. */
  countsKnown?: boolean;
  folderCount?: number;
  treeCollapsed?: boolean; onShowTree?: () => void;
  childPreviews?: ReadonlyMap<string, readonly string[]>;
  onImport?: () => void;
  /** L13: 新建片单 stays reachable when the tree is collapsed (compact window). */
  onNewCollection?: () => void;
  selectionSummary?: ReactNode;
  /** SEL-R2: rendered before the trailing selection summary, only on selectable views. */
  selectAll?: ReactNode;
  /** CONS-R14/LUB-CR-10: 子合集 cards share the select-then-open click model. */
  childSelectedIds?: readonly string[];
  onChildOpen?: (id: string) => void;
  onChildSelect?: (id: string, modifiers: { additive: boolean; range: boolean }) => void;
  onChildContext?: (id: string, name: string, anchor: HTMLElement, x: number, y: number) => void;
  onChildClearSelection?: () => void;
  /** CONS-R9: title-row refresh; rendered as the shared 28 px IconButton like FilesPage. */
  onRefresh?: () => void;
  refreshLabel?: string;
  /** R2: the hosted 片单 trail starts with 影库, which returns to the works wall. */
  onLibraryRoot?: () => void;
}

export function CollectionPageHeader({ hostedInLibrary = false, tree, activeId, view, filter, sortField, sortDirection, includeDescendants, onView, onFilter, onSort, onIncludeDescendants, onSelect, onOverview, onBack, trail, onTrail, work, workCount, countsKnown = true, folderCount = 0, children, treeCollapsed, onShowTree, childPreviews, onImport, onNewCollection, selectionSummary, selectAll, childSelectedIds, onChildOpen, onChildSelect, onChildContext, onChildClearSelection, onRefresh, refreshLabel, onLibraryRoot }: Props) {
  const t = zhCN.common.collectionsHeader;
  const compact = useCompactViewport();
  const sortOptions: Array<{ value: string; label: string }> = [
    { value: "addedAt-desc", label: t.sortOptions.addedNewest },
    { value: "addedAt-asc", label: t.sortOptions.addedOldest },
    { value: "name-asc", label: t.sortOptions.nameAsc },
    { value: "name-desc", label: t.sortOptions.nameDesc },
    { value: "size-asc", label: t.sortOptions.sizeAsc },
    { value: "size-desc", label: t.sortOptions.sizeDesc },
    { value: "modifiedAt-desc", label: t.sortOptions.modifiedNewest },
    { value: "modifiedAt-asc", label: t.sortOptions.modifiedOldest },
  ];
  const sort = (value: string) => { const [field, direction] = value.split("-") as [CollectionSortField, CollectionSortDirection]; onSort(field, direction); };
  const path = collectionPath(tree, activeId);
  const workOpen = Boolean(work);
  const showControls = Boolean(activeId && !trail.length && !workOpen);
  const showViewToggle = Boolean(activeId && !workOpen);
  const title = trail.at(-1)?.name ?? path.at(-1)?.name ?? t.title(hostedInLibrary);
  const childNodes = activeId ? tree.filter((node) => node.parentId === activeId) : [];
  const meta = !activeId
    ? workCount === null
      ? t.listCount(tree.filter((node) => node.parentId === null).length)
      : t.rootCount(tree.filter((node) => node.parentId === null).length, workCount)
    : trail.length
      ? t.folderCount(folderCount)
      : !workCount && childNodes.length > 0
        ? t.childCount(childNodes.length)
        : t.itemCount(workCount ?? 0);
  // LIB-B28: the hosted surface keeps the page's only h1 in the library header.
  const Title = hostedInLibrary ? "h2" : "h1";
  return <header className="mp-cinema-header">
    <div className="mp-work-route-bar">
      {activeId && <BackButton label={zhCN.common.back} onClick={onBack} />}
      {treeCollapsed && <ActionButton intent="link" className="mp-collection-show-tree" aria-label={`${t.showTree}（${t.treeShortcut}）`} aria-expanded="false" aria-controls="mp-collection-tree-panel" onClick={onShowTree}><Icon name="collection" size={16} />{t.showTree}</ActionButton>}
      {treeCollapsed && onNewCollection && <HeaderActionButton className="mp-collection-new" onClick={onNewCollection}><Icon name="plus" size={16} />{t.newCollection}</HeaderActionButton>}
      <nav className="mp-collection-breadcrumb" aria-label={t.breadcrumb}>
        {hostedInLibrary && onLibraryRoot && <>
          <ActionButton intent="link" className="mp-collection-library-root mp-text-truncate" title={zhCN.library.title} aria-label={t.libraryRoot} onClick={onLibraryRoot}>{zhCN.library.title}</ActionButton>
          <span aria-hidden="true"> / </span>
        </>}
        <ActionButton intent="link" className="mp-text-truncate" title={t.overview(hostedInLibrary)} aria-current={!activeId ? "page" : undefined} onClick={onOverview}>{t.overview(hostedInLibrary)}</ActionButton>
        {path.map((node, index) => <span key={node.collectionId}><span aria-hidden="true"> / </span><ActionButton intent="link" className="mp-text-truncate" title={node.name} aria-current={!trail.length && !workOpen && index === path.length - 1 ? "page" : undefined} onClick={() => onSelect(node.collectionId)}>{node.name}</ActionButton></span>)}
        {trail.map((entry, index) => <span key={entry.id}><span aria-hidden="true"> / </span><ActionButton intent="link" className="mp-text-truncate" title={entry.name} aria-current={!workOpen && index === trail.length - 1 ? "page" : undefined} onClick={() => onTrail(index)}>{entry.name}</ActionButton></span>)}
        {work && <span><span aria-hidden="true"> / </span><ActionButton intent="link" className="mp-text-truncate" title={work.name} aria-current="page" onClick={() => onTrail(trail.length)}>{work.name}</ActionButton></span>}
      </nav>
    </div>
    {!workOpen && <div className="mp-cinema-title"><Title tabIndex={-1} className="mp-text-truncate" title={title}>{title}</Title>
      {countsKnown && <span className="mp-cinema-meta">{meta}</span>}
      {/* BRW-B22-R2: the summary lives in the title row (like PageHeader's rightSlot), so selecting never moves the list.
          SEL-R2: 全选 joins the same pushed group, before the summary; the 40px title row already fits the 36px button. */}
      {/* CONS-R9: refresh is a title-row tool in the same centred group (tools → 全选 → summary). */}
      {(selectAll || (onRefresh && refreshLabel)) ? <div className="mp-header-end">
        {onRefresh && refreshLabel && <IconButton size="sm" className="mp-glass mp-lit mp-press" label={refreshLabel} shortcut={PAGE_KEYS.refresh} onClick={onRefresh}><Icon name="refresh" size={15} /></IconButton>}
        {selectAll}{selectionSummary}</div> : selectionSummary}
      {showViewToggle && <div className="mp-cinema-view-toggle">
        <ViewToggle viewMode={view} gridLabel={zhCN.common.gridView} listLabel={zhCN.common.listView} onChange={onView} />
      </div>}
    </div>}
    {showControls && <div className="mp-collection-local-controls">
      <Input aria-label={t.filterLabel} placeholder={t.filterPlaceholder} value={filter} onChange={(event) => onFilter(event.target.value)} />
      <SortMenu label={t.sort} value={`${sortField}-${sortDirection}`} options={sortOptions} compact={compact} onChange={sort} />
      <Checkbox checked={includeDescendants} onChange={onIncludeDescendants} label={t.includeDescendants} />
      {onImport ? <HeaderActionButton className="mp-collection-import-trigger" onClick={onImport}><Icon name="plus" size={16} />{t.importAction(hostedInLibrary)}</HeaderActionButton> : null}
    </div>}
    {showControls && <ChildCollectionStrip hostedInLibrary={hostedInLibrary} children={tree.filter((node) => node.parentId === activeId)} allNodes={tree} previews={childPreviews}
      onOpen={onChildOpen ?? onSelect} selectedIds={childSelectedIds} onSelect={onChildSelect} onContext={onChildContext}
      onClearSelection={onChildClearSelection} />}
    {children}
  </header>;
}
