import { useState } from "react";
import { DriveMenu } from "../../../components/DriveMenu";
import type { LibraryEntityKind, LibraryFacetFilter, LibraryFacetValue, LibrarySort } from "../../../domain/library";
import { foldLibraryName } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

const SORTS: Array<{ value: LibrarySort; label: string }> = [
  { value: "added", label: zhCN.library.sorts.added },
  { value: "releaseDate", label: zhCN.library.sorts.releaseDate },
  { value: "code", label: zhCN.library.sorts.code },
  { value: "title", label: zhCN.library.sorts.title },
];

const PICKERS: Array<{ kind: LibraryEntityKind; label: string }> = [
  { kind: "actor", label: zhCN.library.segments.actors },
  { kind: "series", label: zhCN.library.segments.series },
  { kind: "studio", label: zhCN.library.segments.studios },
  { kind: "tag", label: zhCN.library.segments.tags },
];

export function toggleFacet(filter: LibraryFacetFilter, kind: LibraryEntityKind, entityId: number): LibraryFacetFilter {
  if (kind === "actor") {
    return { ...filter, actorIds: filter.actorIds.includes(entityId) ? filter.actorIds.filter((id) => id !== entityId) : [...filter.actorIds, entityId] };
  }
  if (kind === "tag") {
    return { ...filter, tagIds: filter.tagIds.includes(entityId) ? filter.tagIds.filter((id) => id !== entityId) : [...filter.tagIds, entityId] };
  }
  if (kind === "series") return { ...filter, seriesId: filter.seriesId === entityId ? null : entityId };
  if (kind === "studio") return { ...filter, studioId: filter.studioId === entityId ? null : entityId };
  if (kind === "label") return { ...filter, labelId: filter.labelId === entityId ? null : entityId };
  return filter;
}

function selectedIds(filter: LibraryFacetFilter, kind: LibraryEntityKind): number[] {
  if (kind === "actor") return filter.actorIds;
  if (kind === "tag") return filter.tagIds;
  if (kind === "series") return filter.seriesId === null ? [] : [filter.seriesId];
  if (kind === "studio") return filter.studioId === null ? [] : [filter.studioId];
  if (kind === "label") return filter.labelId === null ? [] : [filter.labelId];
  return [];
}

function clear(filter: LibraryFacetFilter, kind: LibraryEntityKind): LibraryFacetFilter {
  if (kind === "actor") return { ...filter, actorIds: [] };
  if (kind === "tag") return { ...filter, tagIds: [] };
  if (kind === "series") return { ...filter, seriesId: null };
  if (kind === "studio") return { ...filter, studioId: null };
  if (kind === "label") return { ...filter, labelId: null };
  return filter;
}

interface Props {
  filter: LibraryFacetFilter;
  facets: Record<string, LibraryFacetValue[]>;
  onChange: (filter: LibraryFacetFilter) => void;
  sort: LibrarySort;
  onSort: (sort: LibrarySort) => void;
  total: number;
  unscraped: number;
  failed: number;
}

export function FacetBar({ filter, facets, onChange, sort, onSort, total, unscraped, failed }: Props) {
  const [sortAnchor, setSortAnchor] = useState<HTMLButtonElement | null>(null);
  const [picker, setPicker] = useState<{ kind: LibraryEntityKind; anchor: HTMLButtonElement } | null>(null);
  const [query, setQuery] = useState("");
  const chips: Array<{ value: LibraryFacetFilter["state"]; label: string; count: number }> = [
    { value: null, label: zhCN.library.facets.all, count: total },
    { value: "unscraped", label: zhCN.library.facets.unscraped, count: unscraped },
    { value: "failed", label: zhCN.library.facets.failed, count: failed },
  ];
  const sortLabel = SORTS.find((item) => item.value === sort)?.label ?? SORTS[0]!.label;
  const active = picker ? selectedIds(filter, picker.kind) : [];
  const values = picker ? facets[picker.kind] ?? [] : [];
  const fold = foldLibraryName(query);
  const visible = values.filter((value) => !fold || foldLibraryName(value.name).includes(fold));
  const close = () => { setPicker(null); setQuery(""); };
  const pickerLabel = (kind: LibraryEntityKind, label: string) => {
    const ids = selectedIds(filter, kind);
    if (ids.length === 0) return <><span>{label}</span><span className="mp-library-facet-caret" aria-hidden="true">▾</span></>;
    const names = ids.map((id) => (facets[kind] ?? []).find((value) => value.entityId === id)?.name).filter((name): name is string => Boolean(name));
    return <><span>{label}：{names.length === 1 ? names[0] : names.length || ids.length}</span><span className="mp-library-facet-x" aria-label={zhCN.library.facets.clear} onClick={(event) => { event.stopPropagation(); onChange(clear(filter, kind)); }}>×</span></>;
  };
  return (
    <div className="mp-library-facets">
      <div className="mp-library-entity-pickers" aria-label={zhCN.library.facets.filter}>
        {PICKERS.map(({ kind, label }) => <button key={kind} type="button" className={selectedIds(filter, kind).length ? "is-on" : undefined}
          aria-haspopup="menu" aria-expanded={picker?.kind === kind}
          onClick={(event) => setPicker(picker?.kind === kind ? null : { kind, anchor: event.currentTarget })}>
          {pickerLabel(kind, label)}
        </button>)}
      </div>
      <div className="mp-library-facet-end">
        <div className="mp-library-state-chips" role="group" aria-label={zhCN.library.facets.status}>
          {chips.map((chip) => <button key={chip.label} type="button" aria-pressed={filter.state === chip.value}
            className="mp-filter-chip" onClick={() => onChange({ ...filter, state: chip.value })}>
            {chip.label} {chip.count}
          </button>)}
        </div>
        <button type="button" className="mp-library-sort-pill" aria-haspopup="menu" aria-expanded={Boolean(sortAnchor)}
          onClick={(event) => setSortAnchor(event.currentTarget)}>
          {sortLabel} <span aria-hidden="true">▾</span>
        </button>
      </div>
      {picker && <DriveMenu className="mp-library-facet-menu" label={`${PICKERS.find((item) => item.kind === picker.kind)?.label ?? ""}筛选`}
        anchor={picker.anchor} position={{ left: Math.max(0, picker.anchor.getBoundingClientRect().left), top: picker.anchor.getBoundingClientRect().bottom + 4 }}
        onClose={close}>
        <div className="mp-library-facet-search">
          <input autoFocus value={query} aria-label={picker.kind === "series" ? zhCN.library.entities.search.series
            : picker.kind === "studio" ? zhCN.library.entities.search.studio
            : picker.kind === "tag" ? zhCN.library.entities.search.tag : zhCN.library.entities.search.actor}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Escape") close(); }} />
        </div>
        {visible.map((value) => <button key={value.entityId} type="button" role="menuitemcheckbox"
          aria-checked={active.includes(value.entityId)}
          onClick={() => onChange(toggleFacet(filter, picker.kind, value.entityId))}>
          <span className="mp-library-facet-check" aria-hidden="true">{active.includes(value.entityId) ? "✓" : ""}</span>
          <span>{value.name}</span>
          <em>{value.count}</em>
        </button>)}
        {visible.length === 0 && <p className="mp-library-facet-empty">{zhCN.library.facets.empty}</p>}
      </DriveMenu>}
      {sortAnchor && <DriveMenu className="mp-sort-popover" label={zhCN.library.facets.sort} anchor={sortAnchor}
        position={{ left: Math.max(0, sortAnchor.getBoundingClientRect().right - 180), top: sortAnchor.getBoundingClientRect().bottom + 4 }}
        onClose={() => setSortAnchor(null)}>
        {SORTS.map((item) => <button key={item.value} type="button" role="menuitemradio" aria-checked={sort === item.value}
          onClick={() => { onSort(item.value); setSortAnchor(null); }}>{item.label}</button>)}
      </DriveMenu>}
    </div>
  );
}