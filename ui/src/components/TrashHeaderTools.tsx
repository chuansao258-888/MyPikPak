import { Button } from "./Button";
import { Icon } from "./Icon";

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
      <span className="mp-trash-count">{countText}</span>
      <button
        type="button"
        className="mp-trash-refresh mp-press"
        aria-label={refreshLabel}
        title={refreshLabel}
        onClick={onRefresh}
      >
        <Icon name="refresh" size={16} />
      </button>
      {onEmpty ? <Button
        variant="secondary"
        className="mp-btn-danger"
        disabled={emptyDisabled}
        onClick={(event) => onEmpty(event.currentTarget)}
      >
        {emptyLabel}
      </Button> : null}
    </div>
  );
}
