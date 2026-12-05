import { Icon } from "./Icon";
import { IconButton } from "./IconButton";

export interface TrashHeaderToolsProps {
  countText: string;
  refreshLabel: string;
  emptyLabel: string;
  emptyDisabled?: boolean;
  onRefresh: () => void;
  onEmpty?: (origin: HTMLElement) => void;
}

/**
 * Trash header tools (Figma 348:8086): item count, refresh and red secondary 清空回收站.
 */
export function TrashHeaderTools({
  countText,
  refreshLabel,
  emptyLabel,
  emptyDisabled = false,
  onRefresh,
  onEmpty,
}: TrashHeaderToolsProps) {
  return (
    <div className="mp-trash-header-tools">
      <div className="mp-trash-header-tools-group">
        <span className="mp-trash-count">{countText}</span>
        <IconButton size="md" className="mp-trash-refresh mp-press" label={refreshLabel}
          onClick={onRefresh}>
          <Icon name="refresh" size={16} />
        </IconButton>
      </div>
      {onEmpty ? <>
        <span className="mp-trash-tools-separator" aria-hidden="true" />
        <button type="button" className="mp-trash-empty-btn mp-press" disabled={emptyDisabled}
          onClick={(event) => onEmpty(event.currentTarget)}>{emptyLabel}</button>
      </> : null}
    </div>
  );
}
