import type { LibraryFacetFilter } from "../../../domain/library";
export function FacetBar({ filter, onChange }: { filter: LibraryFacetFilter; onChange: (filter: LibraryFacetFilter) => void }) {
  const chips: { value: LibraryFacetFilter["state"]; label: string }[] = [{ value: null, label: "全部" }, { value: "unscraped", label: "未刮削" }, { value: "failed", label: "失败" }];
  return <div className="mp-library-facets">
    <div className="mp-library-entity-pickers" aria-label="作品筛选"><button type="button" disabled>演员</button><button type="button" disabled>系列</button><button type="button" disabled>厂商</button><button type="button" disabled>标签</button></div>
    <div className="mp-library-state-chips" role="group" aria-label="刮削状态">{chips.map((chip) => <button key={chip.label} type="button" aria-pressed={filter.state === chip.value} className="mp-filter-chip" onClick={() => onChange({ ...filter, state: chip.value })}>{chip.label}</button>)}</div>
  </div>;
}
