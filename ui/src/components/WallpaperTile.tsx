import { Icon } from "./Icon";
import { Thumb } from "./Thumb";

export interface WallpaperTileProps {
  label: string;
  selected: boolean;
  previewSrc?: string;
  isCustomAction?: boolean;
  disabled?: boolean;
  onSelect: () => void;
  className?: string;
}

/**
 * Selectable wallpaper tile (default preview or custom wallpaper picker).
 */
export function WallpaperTile({
  label,
  selected,
  previewSrc,
  isCustomAction = false,
  disabled = false,
  onSelect,
  className = "",
}: WallpaperTileProps) {
  return (
    <button
      type="button"
      className={`mp-wallpaper-tile ${selected ? "mp-wallpaper-tile--selected" : ""} ${className}`.trim()}
      aria-pressed={selected}
      disabled={disabled}
      onClick={onSelect}
    >
      <span className="mp-wallpaper-tile-thumb" aria-hidden="true">
        {previewSrc ? (
          <Thumb className="mp-thumb-contents" imgClassName="mp-wallpaper-tile-img" src={previewSrc} alt="" fade={false} loading="eager" style={{ opacity: undefined }} />
        ) : (
          <span className="mp-wallpaper-tile-placeholder">
            <Icon name={isCustomAction ? "plus" : "image"} size={20} />
          </span>
        )}
      </span>
      <span className="mp-wallpaper-tile-meta">
        <span className="mp-wallpaper-tile-label mp-text-truncate" title={label}>{label}</span>
        {selected ? (
          <span className="mp-wallpaper-tile-check" aria-hidden="true">
            <Icon name="check" size={14} />
          </span>
        ) : null}
      </span>
    </button>
  );
}
