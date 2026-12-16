import { useEffect, useMemo, useState } from "react";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";
import { formatByteSize } from "../domain/format";

export interface BatchConfirmItem {
  id: string;
  name: string;
  sizeBytes: number | null;
}

export interface BatchConfirmDialogProps {
  open: boolean;
  title: string;
  cancelLabel: string;
  confirmLabel: string;
  removeLabel: string;
  countText: (count: number) => string;
  sizeUnknownText: (count: number) => string;
  items: readonly BatchConfirmItem[];
  /** CONS-R13: T4 destructive confirm (移到回收站 / 永久删除) as a danger-tint secondary, not solid red. */
  danger?: boolean;
  /** §2.5: visible click caller passes its trigger; keyboard/programmatic callers pass null. */
  originElement?: HTMLElement | null;
  onClose: () => void;
  onConfirm: (remaining: readonly BatchConfirmItem[]) => void;
}

/**
 * Batch confirm (Figma 1136:111614): per-item × removal with live recompute of count and
 * total size; null sizes are counted honestly as unknown (DEC-119).
 */
export function BatchConfirmDialog({
  open,
  title,
  cancelLabel,
  confirmLabel,
  removeLabel,
  countText,
  sizeUnknownText,
  items,
  danger = false,
  originElement,
  onClose,
  onConfirm,
}: BatchConfirmDialogProps) {
  const [remaining, setRemaining] = useState<readonly BatchConfirmItem[]>(items);

  useEffect(() => {
    if (open) {
      setRemaining(items);
    }
  }, [open, items]);

  const summary = useMemo(() => {
    let knownTotal = 0;
    let unknown = 0;
    for (const item of remaining) {
      if (item.sizeBytes === null) {
        unknown += 1;
      } else {
        knownTotal += item.sizeBytes;
      }
    }
    const parts = [countText(remaining.length)];
    if (knownTotal > 0) {
      parts.push(formatByteSize(knownTotal, "file", ""));
    }
    if (unknown > 0) {
      parts.push(sizeUnknownText(unknown));
    }
    return parts.join(" · ");
  }, [remaining, countText, sizeUnknownText]);

  return (
    <Dialog
      open={open}
      labelledBy="batch-confirm-title"
      className={danger && items.length === 1 ? "mp-batch-confirm mp-batch-confirm--single-trash" : "mp-batch-confirm"}
      dismissOnMask
      originElement={originElement}
      onClose={onClose}
    >
      <header className="mp-dialog-header">
        <h2 id="batch-confirm-title">{title}</h2>
        <p className="mp-batch-summary">{summary}</p>
      </header>
      <div className="mp-batch-list" role="list">
        {remaining.map((item) => (
          <div key={item.id} role="listitem" className="mp-batch-item">
            <span className="mp-batch-item-name" title={item.name}>{item.name}</span>
            <span className="mp-batch-item-size">
              {item.sizeBytes === null ? "—" : formatByteSize(item.sizeBytes, "file", "")}
            </span>
            <IconButton
              size="sm"
              tone="danger"
              className="mp-press"
              label={`${removeLabel} ${item.name}`}
              onClick={() =>
                setRemaining((prev) => prev.filter((entry) => entry.id !== item.id))
              }
            >
              <Icon name="x" size={14} />
            </IconButton>
          </div>
        ))}
      </div>
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel>{cancelLabel}</Button>
        <Button
          variant={danger ? "secondary" : "primary"}
          className={danger ? "mp-btn--danger-tint" : undefined}
          disabled={remaining.length === 0}
          onClick={() => onConfirm(remaining)}
        >
          {confirmLabel}
        </Button>
      </footer>
    </Dialog>
  );
}
