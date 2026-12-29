import type { KeyboardEvent, MouseEvent, ReactNode } from "react";
import { Icon } from "./Icon";
import { SelectionCircle } from "./SelectionCircle";
import type { EntryCategory } from "./FileCard";

export interface TaskRowProps {
  taskId: string;
  name: string;
  failureReason?: string;
  category: EntryCategory;
  metaText: string;
  state: string;
  selected?: boolean;
  /** Caller-owned accessible name for the selection badge (locale `selectItem`). */
  selectItemLabel?: (name: string) => string;
  /** Expanded folder row with an inline sub-panel below it (LUP-B30). */
  expanded?: boolean;
  onSelect?: (taskId: string, additive: boolean, range?: boolean) => void;
  onDoubleClick?: (taskId: string) => void;
  onActivate?: (taskId: string) => void;
  onContextMenu?: (taskId: string, anchor: HTMLElement, x: number, y: number) => void;
  onArrowNav: (currentId: string, direction: "next" | "prev") => void;
  itemRef?: (el: HTMLElement | null) => void;
  trailing: ReactNode;
  actions?: ReactNode;
}

/**
 * Shared TaskRow (Figma 493:3616, DEC-081): fixed 56 px row, top inset separator,
 * 200 px right status column; no pointer specular on frequent list items.
 */
export function TaskRow({
  taskId,
  name,
  failureReason,
  category,
  metaText,
  state,
  selected,
  expanded,
  selectItemLabel,
  onSelect,
  onDoubleClick,
  onActivate,
  onContextMenu,
  onArrowNav,
  itemRef,
  trailing,
  actions,
}: TaskRowProps) {
  const handleClick = (event: MouseEvent<HTMLDivElement>) => {
    if ((event.target as HTMLElement).closest("button")) return;
    onSelect?.(taskId, event.ctrlKey || event.metaKey, event.shiftKey);
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === " " && onSelect) {
      event.preventDefault();
      onSelect(taskId, true);
    } else if (event.key === "Enter" && onActivate) {
      event.preventDefault();
      onActivate(taskId);
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      onArrowNav(taskId, "next");
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      onArrowNav(taskId, "prev");
    }
  };

  return (
    <div
      ref={itemRef}
      role={onSelect ? "option" : "listitem"}
      tabIndex={0}
      aria-selected={onSelect ? Boolean(selected) : undefined}
      data-task-id={taskId}
      data-state={state}
      data-expanded={expanded ? "true" : undefined}
      className="mp-task-row"
      onClick={handleClick}
      onDoubleClick={onDoubleClick ? (event) => {
        if ((event.target as HTMLElement).closest("button")) return;
        onDoubleClick(taskId);
      } : undefined}
      onKeyDown={handleKeyDown}
      onContextMenu={onContextMenu ? (event) => { event.preventDefault(); onContextMenu(taskId, event.currentTarget, event.clientX, event.clientY); } : undefined}
    >
      <span className="mp-selection-tile">
        <span className={`mp-task-tile mp-tile-${category}`} aria-hidden="true">
          <Icon name={category} size={16} />
        </span>
        {onSelect ? <SelectionCircle
          badge
          entryId={taskId}
          name={name}
          label={selectItemLabel ? selectItemLabel(name) : name}
          selected={Boolean(selected)}
          onSelect={(id, modifiers) => onSelect(id, true, modifiers.range)}
        /> : null}
      </span>
      <span className="mp-task-info">
        <span className="mp-task-name mp-text-truncate" title={name}>{name}</span>
        {/* UX-13a: the fixed 56 px (windowed) row fits two lines, so a failure reason
            takes the meta line's place; size/direction stay in the tooltip and for screen readers. */}
        {failureReason ? (
          <>
            <span className="mp-task-failure mp-text-truncate" title={`${failureReason}\n${metaText}`}>{failureReason}</span>
            <span className="mp-task-meta mp-sr-only">{metaText}</span>
          </>
        ) : (
          <span className="mp-task-meta mp-text-truncate" title={metaText}>{metaText}</span>
        )}
      </span>
      <span className="mp-task-trailing">{trailing}</span>
      {actions ? <span className="mp-task-actions">{actions}</span> : null}
    </div>
  );
}
