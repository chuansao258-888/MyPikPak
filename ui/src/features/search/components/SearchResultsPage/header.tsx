import {
  Button,
  ContentHeaderTools,
  FilterChips,
  InlineNotice,
  PageHeader,
  SelectionSummary,
  type CollectionViewMode,
} from "../../../../components";
import { DriveSort, type DriveSortDirection, type DriveSortField } from "../../../files";
import { zhCN } from "../../../../locales/zh-CN";
import type { SearchPageState, SearchFilter, SearchIndexStatus } from "../../state/types";

const CHIP_ORDER: SearchFilter[] = ["starred", "audio", "image", "video", "folder", "shared", "uploaded"];

interface SearchResultsHeaderProps {
  state: SearchPageState;
  indexStatus: SearchIndexStatus | null;
  onRebuild(): void;
  onCancelRebuild(): void;
  onFilterChange(filter: SearchFilter | null): void;
  sort: { sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean };
  onChangeSort?: (patch: Partial<{ sortField: DriveSortField; sortDirection: DriveSortDirection; foldersFirst: boolean }>) => void;
  viewMode: CollectionViewMode;
  onChannelViewMode?: (mode: CollectionViewMode) => void;
  onClearSelection: () => void;
}

export function SearchResultsHeader({
  state,
  indexStatus,
  onRebuild,
  onCancelRebuild,
  onFilterChange,
  sort,
  onChangeSort,
  viewMode,
  onChannelViewMode,
  onClearSelection,
}: SearchResultsHeaderProps) {
  const coverageLabel = state.coverage.source === "server" ? zhCN.search.coverageServer : null;
  const building = indexStatus?.phase === "building";
  const failed = indexStatus?.phase === "failed";
  const failedReason = indexStatus?.lastError
    ? (zhCN.search.indexErrorReasons[indexStatus.lastError] ?? indexStatus.lastError)
    : zhCN.search.indexErrorUnknown;
  const resolvedSort = sort;
  const isDefaultModifiedDescSort = resolvedSort.sortField === "modifiedAt" && resolvedSort.sortDirection === "desc";
  const showSortFallbackNotice = !state.sortApplied && !isDefaultModifiedDescSort;
  const chips = CHIP_ORDER.filter((chip) => (indexStatus?.supportedFilters ?? CHIP_ORDER).includes(chip));

  return (
    <>
      <PageHeader
        pinned
        title={zhCN.search.resultsTitle(state.keyword)}
        metaState={state.loadStatus === "loading" ? "loading" : state.loadStatus === "error" ? "failed" : "ready"}
        rightSlot={<SelectionSummary count={state.selectedIds.length}
          text={zhCN.files.selectionCountText(state.selectedIds.length)} clearLabel={zhCN.bubble.clearSelection}
          onClear={onClearSelection} />}
        tools={<ContentHeaderTools sortControl={onChangeSort ? (
          <DriveSort compact={false} query={{ ...resolvedSort, filterCategory: "all" }} onChange={onChangeSort} />
        ) : undefined} viewMode={viewMode}
          labels={{
            title: zhCN.search.resultsTitle(state.keyword), breadcrumbNavLabel: zhCN.files.breadcrumbNavLabel,
            collapsedAncestorsLabel: zhCN.files.collapsedAncestorsLabel, collapsedMenuLabel: zhCN.files.collapsedMenuLabel,
            gridViewLabel: zhCN.files.gridViewLabel, listViewLabel: zhCN.files.listViewLabel,
          }}
          onChangeViewMode={(mode) => onChannelViewMode?.(mode)} />}
        filters={<FilterChips ariaLabel={zhCN.search.filterAriaLabel}>
          <button type="button" className="mp-filter-chip mp-press" aria-pressed={state.filter === null}
            onClick={() => onFilterChange(null)}>
            {zhCN.search.filterAll}
          </button>
          {chips.map((chip) => (
            <button type="button" key={chip} className="mp-filter-chip mp-press" aria-pressed={state.filter === chip}
              onClick={() => onFilterChange(state.filter === chip ? null : chip)}>
              {zhCN.search.filters[chip]}
            </button>
          ))}
        </FilterChips>}
      />
      {coverageLabel || building || failed || showSortFallbackNotice ? (
        <div className="mp-search-results-meta">
          {coverageLabel ? <span className="mp-search-coverage-tag" data-coverage={state.coverage.completeness}>{coverageLabel}</span> : null}
          {showSortFallbackNotice ? <p className="mp-search-history-empty">结果较多，已按修改时间排列</p> : null}
          {building ? (
            <InlineNotice
              tone="info"
              message={zhCN.search.indexBuildingBanner(indexStatus?.indexedEntries ?? 0, indexStatus?.scannedDirectories ?? 0)}
              action={<Button variant="secondary" size="sm" onClick={onCancelRebuild}>{zhCN.search.cancelBuild}</Button>}
            />
          ) : failed ? (
            <InlineNotice
              tone="error"
              message={zhCN.search.indexFailedBanner(failedReason)}
              action={<Button variant="secondary" size="sm" onClick={onRebuild}>{zhCN.search.retryBuild}</Button>}
            />
          ) : null}
        </div>
      ) : null}
    </>
  );
}
