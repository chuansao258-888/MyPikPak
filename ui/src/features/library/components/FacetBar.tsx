import { useEffect, useRef, useState } from "react";
import { FilterChip, FilterChips, Input, MenuTrigger, MenuItem, SortMenu, useCompactViewport } from "../../../components";
import { DriveMenu } from "../../../components/DriveMenu";
import type { LibraryEntityKind, LibraryFacetFilter, LibraryFacetValue, LibrarySort } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";
import { groupTags } from "../state/tagGroups";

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

const MENU_GAP = 4;
const MENU_MARGIN = 8;

/**
 * L02: place the facet picker inside the viewport. Below the trigger when the
 * measured menu fits, above it when only that side has room, and clamped to the
 * viewport edges otherwise (the menu itself scrolls past `max-height`).
 */
/** H0-L34: the picker search names what it searches (placeholder + accessible name). */
function facetSearchLabel(kind: string): string {
  const search = zhCN.library.entities.search;
  return kind === "series" ? search.series : kind === "studio" ? search.studio : kind === "tag" ? search.tag : search.actor;
}

export function clampFacetMenuPosition(
  anchor: { top: number; bottom: number; left: number },
  menu: { width: number; height: number },
  viewport: { width: number; height: number },
): { left: number; top: number } {
  const left = Math.max(MENU_MARGIN, Math.min(anchor.left, viewport.width - menu.width - MENU_MARGIN));
  const below = anchor.bottom + MENU_GAP;
  const above = anchor.top - MENU_GAP - menu.height;
  const top = below + menu.height <= viewport.height - MENU_MARGIN
    ? below
    : above >= MENU_MARGIN
      ? above
      : Math.max(MENU_MARGIN, viewport.height - MENU_MARGIN - menu.height);
  return { left, top };
}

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

/** CONS-R9: sort collapses to the shared 32 px icon below 1120 px. */
interface Props {
  filter: LibraryFacetFilter;
  facets: Record<string, LibraryFacetValue[]>;
  onChange: (filter: LibraryFacetFilter) => void;
  sort: LibrarySort;
  onSort: (sort: LibrarySort) => void;
  /** U5: null while no read of this session has given the number; the chip then shows its name only. */
  total: number | null;
  unscraped: number | null;
  failed: number | null;
  subtitled: number | null;
  onPickerSearch?: (kind: LibraryEntityKind | null, query: string) => void;
}

export function FacetBar({ filter, facets, onChange, sort, onSort, total, unscraped, failed, subtitled, onPickerSearch }: Props) {
  const compact = useCompactViewport();
  const [picker, setPicker] = useState<{ kind: LibraryEntityKind; anchor: HTMLButtonElement } | null>(null);
  const [query, setQuery] = useState("");
  const [workQuery, setWorkQuery] = useState(filter.query);
  useEffect(() => { setWorkQuery(filter.query); }, [filter.query]);
  // A render of the page must not start the 150 ms again.
  const latest = useRef({ filter, onChange });
  useEffect(() => { latest.current = { filter, onChange }; });
  useEffect(() => {
    if (workQuery === filter.query) return;
    const timer = window.setTimeout(() => latest.current.onChange({ ...latest.current.filter, query: workQuery }), 150);
    return () => window.clearTimeout(timer);
  }, [workQuery, filter.query]);
  const chips: Array<{ value: LibraryFacetFilter["state"]; label: string; count: number | null }> = [
    { value: null, label: zhCN.library.facets.all, count: total },
    { value: "unscraped", label: zhCN.library.facets.unscraped, count: unscraped },
    { value: "failed", label: zhCN.library.facets.failed, count: failed },
  ];
  const subtitleOn = filter.subtitle === true;
  const active = picker ? selectedIds(filter, picker.kind) : [];
  const values = picker ? facets[picker.kind] ?? [] : [];
  const visible = values;
  const grouped = picker?.kind === "tag" ? groupTags(visible) : null;
  useEffect(() => {
    if (!onPickerSearch) return;
    if (!picker) { onPickerSearch(null, ""); return; }
    const timer = window.setTimeout(() => onPickerSearch(picker.kind, query), 150);
    return () => window.clearTimeout(timer);
  }, [onPickerSearch, picker?.kind, query]);
  const close = (restoreFocus = false) => {
    if (restoreFocus) picker?.anchor.focus({ preventScroll: true });
    setPicker(null);
    setQuery("");
  };
  const pickerLabel = (kind: LibraryEntityKind, label: string) => {
    const ids = selectedIds(filter, kind);
    if (ids.length === 0) return <span>{label}</span>;
    const names = ids.map((id) => (facets[kind] ?? []).find((value) => value.entityId === id)?.name).filter((name): name is string => Boolean(name));
    return <><span>{label}：{names.length === 1 ? names[0] : names.length || ids.length}</span><span className="mp-library-facet-x" aria-label={zhCN.library.facets.clear} onClick={(event) => { event.stopPropagation(); onChange(clear(filter, kind)); }}>×</span></>;
  };
  const facetItem = (value: LibraryFacetValue) => <MenuItem key={value.entityId} role="menuitemcheckbox"
    checked={active.includes(value.entityId)}
    onClick={() => { close(true); onChange(toggleFacet(filter, picker!.kind, value.entityId)); }}>
    <span className="mp-library-facet-check" aria-hidden="true">{active.includes(value.entityId) ? "✓" : ""}</span>
    <span className="mp-text-truncate" title={value.name}>{value.name}</span>
    <em>{value.count}</em>
  </MenuItem>;
  return (
    <div className="mp-library-facets">
      <Input className="mp-library-entity-search" value={workQuery} maxLength={100}
        placeholder={zhCN.library.workSearch} aria-label={zhCN.library.workSearch}
        onChange={(event) => setWorkQuery(event.target.value)}
        onKeyDown={(event) => { if (event.key === "Escape" && workQuery) { event.stopPropagation(); setWorkQuery(""); } }} />
      <div className="mp-library-entity-pickers" aria-label={zhCN.library.facets.filter}>
        {PICKERS.map(({ kind, label }) => <MenuTrigger key={kind}
          active={selectedIds(filter, kind).length > 0}
          expanded={picker?.kind === kind}
          className="mp-library-entity-picker"
          onClick={(event) => setPicker(picker?.kind === kind ? null : { kind, anchor: event.currentTarget })}>
          {pickerLabel(kind, label)}
        </MenuTrigger>)}
      </div>
      <div className="mp-library-facet-end">
        <FilterChips ariaLabel={zhCN.library.facets.status} className="mp-library-state-chips">
          {chips.map((chip) => <FilterChip key={chip.label} selected={filter.state === chip.value}
            onClick={() => onChange({ ...filter, state: chip.value })}>
            {chip.label}{chip.count === null ? "" : ` ${chip.count}`}
          </FilterChip>)}
          <FilterChip key="subtitle" selected={subtitleOn}
            onClick={() => onChange({ ...filter, subtitle: subtitleOn ? null : true })}>
            {zhCN.library.facets.subtitle}{subtitled === null ? "" : ` ${subtitled}`}
          </FilterChip>
        </FilterChips>
        <SortMenu label={zhCN.library.facets.sort} value={sort} options={SORTS} compact={compact} onChange={onSort} />
      </div>
      {picker && <DriveMenu className="mp-library-facet-menu" label={zhCN.library.ui.facetMenuLabel(PICKERS.find((item) => item.kind === picker.kind)?.label ?? "")}
        anchor={picker.anchor} placement="bottom-start" offset={MENU_GAP} margin={MENU_MARGIN}
        onClose={close}>
        <div className="mp-library-facet-search">
          <Input autoFocus value={query} placeholder={facetSearchLabel(picker.kind)} aria-label={facetSearchLabel(picker.kind)}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => { if (event.key === "Escape") close(true); }} />
        </div>
        {grouped ? grouped.map((group) => {
          const label = zhCN.library.tagGroups[group.key];
          return <div key={group.key} className="mp-library-facet-group" role="group" aria-label={label}>
            <h2 className="mp-library-facet-group-heading mp-text-truncate" title={label}>{label}</h2>
            {group.items.map(facetItem)}
          </div>;
        }) : visible.map(facetItem)}
        {visible.length === 0 && <p className="mp-library-facet-none">{zhCN.library.facets.empty}</p>}
      </DriveMenu>}
    </div>
  );
}
