import { useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import type { LibraryFacetFilter, LibrarySort } from "../../../domain/library";

const SORTS: Array<{ value: LibrarySort; label: string }> = [
  { value: "added", label: "最近加入" },
  { value: "releaseDate", label: "发行日期" },
  { value: "code", label: "番号" },
  { value: "title", label: "标题" },
];

// LIB-B04: entity pickers render but stay empty until LIB-1b.
const ENTITY_PICKERS = ["演员", "系列", "厂商", "标签"];

interface Props {
  filter: LibraryFacetFilter;
  onChange: (filter: LibraryFacetFilter) => void;
  sort: LibrarySort;
  onSort: (sort: LibrarySort) => void;
  total: number;
  unscraped: number;
  failed: number;
}

export function FacetBar({ filter, onChange, sort, onSort, total, unscraped, failed }: Props) {
  const [sortAnchor, setSortAnchor] = useState<HTMLButtonElement | null>(null);
  const chips: Array<{ value: LibraryFacetFilter["state"]; label: string; count: number }> = [
    { value: null, label: "全部", count: total },
    { value: "unscraped", label: "未刮削", count: unscraped },
    { value: "failed", label: "失败", count: failed },
  ];
  const sortLabel = SORTS.find((item) => item.value === sort)?.label ?? "最近加入";
  return (
    <div className="mp-library-facets">
      <div className="mp-library-entity-pickers" aria-label="作品筛选">
        {ENTITY_PICKERS.map((label) => (
          <button key={label} type="button" disabled>
            {label}
          </button>
        ))}
      </div>
      <div className="mp-library-facet-end">
        <div className="mp-library-state-chips" role="group" aria-label="刮削状态">
          {chips.map((chip) => (
            <button
              key={chip.label}
              type="button"
              aria-pressed={filter.state === chip.value}
              className="mp-filter-chip"
              onClick={() => onChange({ ...filter, state: chip.value })}
            >
              {chip.label} {chip.count}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="mp-library-sort-pill"
          aria-haspopup="menu"
          aria-expanded={Boolean(sortAnchor)}
          onClick={(event) => setSortAnchor(event.currentTarget)}
        >
          {sortLabel} <span aria-hidden="true">▾</span>
        </button>
      </div>
      {sortAnchor && (
        <DriveMenu
          className="mp-sort-popover"
          label="作品排序"
          anchor={sortAnchor}
          position={{
            left: Math.max(0, sortAnchor.getBoundingClientRect().right - 180),
            top: sortAnchor.getBoundingClientRect().bottom + 4,
          }}
          onClose={() => setSortAnchor(null)}
        >
          {SORTS.map((item) => (
            <button
              key={item.value}
              type="button"
              role="menuitemradio"
              aria-checked={sort === item.value}
              onClick={() => {
                onSort(item.value);
                setSortAnchor(null);
              }}
            >
              {item.label}
            </button>
          ))}
        </DriveMenu>
      )}
    </div>
  );
}
