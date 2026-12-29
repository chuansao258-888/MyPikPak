import type { ReactNode } from "react";
import { ActionButton } from "./ActionButton";
import { Button } from "./Button";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import "./styles/components/ordered-rule-list.css";

export interface OrderedRuleListItem {
  id: string;
  content: ReactNode;
  tag?: ReactNode;
  tagTone?: "keep" | "delete" | "neutral";
  className?: string;
  selected?: boolean;
  invalid?: boolean;
  actions?: ReactNode;
  details?: ReactNode;
  describedBy?: string;
}

interface OrderedRuleListProps {
  items: readonly OrderedRuleListItem[];
  ariaLabel: string;
  moveUpLabel: string;
  moveDownLabel: string;
  removeLabel: string;
  actionVariant?: "button" | "icon";
  className?: string;
  onSelect?: (id: string) => void;
  onMove: (id: string, direction: -1 | 1) => void;
  onReorder?: (fromIndex: number, toIndex: number) => void;
  onRemove: (id: string) => void;
}

// reuse-ignore: ordered editable rows include drag and reorder controls, unlike ListItem
export function OrderedRuleList({
  items,
  ariaLabel,
  moveUpLabel,
  moveDownLabel,
  removeLabel,
  actionVariant = "button",
  className = "",
  onSelect,
  onMove,
  onReorder,
  onRemove,
}: OrderedRuleListProps) {
  const control = (label: string, icon: "chevron-up" | "chevron-down" | "trash", disabled: boolean, onClick: () => void) =>
    actionVariant === "icon" ? (
      <IconButton size="sm" label={label} disabled={disabled} onClick={onClick}>
        <Icon name={icon} size={14} />
      </IconButton>
    ) : (
      <Button variant="ghost" size="sm" aria-label={label} disabled={disabled} onClick={onClick}>
        <Icon name={icon} size={14} />
      </Button>
    );

  return (
    <ol className={`mp-ordered-rule-list mp-batch-rule-list${actionVariant === "icon" ? " is-icon-actions" : ""}${className ? ` ${className}` : ""}`} aria-label={ariaLabel}>
      {items.map((item, index) => {
        const body = (
          <>
            <span className="mp-ordered-rule-index mp-batch-rule-index">{index + 1}</span>
            {item.tag ? (
              <span className={`mp-ordered-rule-tag is-${item.tagTone ?? "neutral"}`}>{item.tag}</span>
            ) : null}
            <span className="mp-ordered-rule-content">{item.content}</span>
          </>
        );
        return (
          <li
            key={item.id}
            draggable={Boolean(onReorder)}
            className={`mp-ordered-rule mp-batch-rule${item.selected ? " is-selected" : ""}${item.invalid ? " is-invalid" : ""}${item.className ? ` ${item.className}` : ""}`}
            onDragStart={onReorder ? (event) => {
              event.dataTransfer.setData("text/plain", String(index));
            } : undefined}
            onDragOver={onReorder ? (event) => event.preventDefault() : undefined}
            onDrop={onReorder ? (event) => {
              event.preventDefault();
              const from = Number(event.dataTransfer.getData("text/plain"));
              if (Number.isInteger(from)) onReorder(from, index);
            } : undefined}
          >
            <div className="mp-ordered-rule-row mp-batch-rule-row">
              {onSelect ? (
                <ActionButton
                  intent="row"
                  className="mp-batch-rule-title"
                  onClick={() => onSelect(item.id)}
                  aria-expanded={item.selected}
                  aria-describedby={item.describedBy}
                >
                  {body}
                </ActionButton>
              ) : (
                <div className="mp-ordered-rule-content-wrap">{body}</div>
              )}
              <span className="mp-ordered-rule-actions mp-batch-rule-actions">
                {item.actions}
                {control(moveUpLabel, "chevron-up", index === 0, () => onMove(item.id, -1))}
                {control(moveDownLabel, "chevron-down", index === items.length - 1, () => onMove(item.id, 1))}
                {control(removeLabel, "trash", false, () => onRemove(item.id))}
              </span>
            </div>
            {item.details}
          </li>
        );
      })}
    </ol>
  );
}
