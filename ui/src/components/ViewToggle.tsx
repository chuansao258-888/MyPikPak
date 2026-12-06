import { Icon } from "./Icon";
import { usePointerSpecular } from "./usePointerSpecular";

export type ViewToggleMode = "grid" | "list";

export interface ViewToggleProps {
  viewMode: ViewToggleMode;
  gridLabel: string;
  listLabel: string;
  onChange: (mode: ViewToggleMode) => void;
}

/** Shared icon-only control for switching between grid and list views. */
export function ViewToggle({ viewMode, gridLabel, listLabel, onChange }: ViewToggleProps) {
  const specular = usePointerSpecular<HTMLDivElement>();
  return <div className="mp-view-toggle mp-lit" role="group" aria-label={`${gridLabel} / ${listLabel}`}
    onPointerEnter={specular.onPointerEnter} onPointerMove={specular.onPointerMove}>
    <button type="button" className="mp-view-toggle-btn" aria-label={gridLabel} aria-pressed={viewMode === "grid"} onClick={() => onChange("grid")}><Icon name="grid" size={20} /></button>
    <button type="button" className="mp-view-toggle-btn" aria-label={listLabel} aria-pressed={viewMode === "list"} onClick={() => onChange("list")}><Icon name="list" size={20} /></button>
  </div>;
}
