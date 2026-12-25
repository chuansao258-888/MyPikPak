import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { Button } from "./Button";
import { PAGE_KEYS } from "./shortcuts";

export interface TrashHeaderToolsProps {
  countText: string;
  refreshLabel: string;
  emptyLabel: string;
  emptyDisabled?: boolean;
  refreshDisabled?: boolean;
  onRefresh: () => void;
  onEmpty?: (origin: HTMLElement) => void;
}

/**
 * Trash header tools: item count, refresh and the deliberate Empty Trash action.
 */
export function TrashHeaderTools({
  countText,
  refreshLabel,
  emptyLabel,
  emptyDisabled = false,
  refreshDisabled = false,
  onRefresh,
  onEmpty,
}: TrashHeaderToolsProps) {
  return (
    <div className="mp-trash-header-tools">
      <div className="mp-trash-header-tools-group">
        <span className="mp-trash-count">{countText}</span>
        <IconButton size="sm" className="mp-trash-refresh mp-glass mp-lit mp-press" label={refreshLabel} shortcut={PAGE_KEYS.refresh}
          disabled={refreshDisabled} onClick={onRefresh}>
          <Icon name="refresh" size={15} />
        </IconButton>
      </div>
      {onEmpty ? <>
        <span className="mp-trash-tools-separator" aria-hidden="true" />
        <Button variant="secondary" size="sm" className="mp-trash-empty-btn" disabled={emptyDisabled}
          onClick={(event) => onEmpty(event.currentTarget)}>{emptyLabel}</Button>
      </> : null}
    </div>
  );
}
