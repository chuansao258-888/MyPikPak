import { useEffect, useId, useState, type ReactNode } from "react";
import { Button } from "./Button";
import { Checkbox } from "./Checkbox";
import { Dialog } from "./Dialog";
import { Icon } from "./Icon";
import { IconButton } from "./IconButton";

export type ConfirmDialogTier = "light" | "destructive" | "irreversible";

export interface ConfirmDialogItem {
  id: string;
  name: string;
  meta?: ReactNode;
  removeLabel?: string;
  onRemove?: () => void;
}

export interface ConfirmDialogProps {
  open?: boolean;
  /** light = primary confirm; destructive = danger-tint secondary; irreversible = danger-tint + explicit acknowledgement. */
  tier?: ConfirmDialogTier;
  title: ReactNode;
  body?: ReactNode;
  summary?: ReactNode;
  items?: readonly ConfirmDialogItem[];
  confirmLabel: string;
  cancelLabel: string;
  /** "alert" is the compact card; "panel" has divided header and footer, for a list in the body or a third button. */
  layout?: "alert" | "panel";
  /** One more choice between cancel and confirm; never the primary one, and it leaves the dialog open. */
  middleAction?: { label: string; onSelect: () => void };
  onConfirm: () => void;
  onClose: () => void;
  pending?: boolean;
  confirmDisabled?: boolean;
  /** Required copy for the irreversible acknowledgement checkbox. */
  acknowledgementLabel?: string;
  originElement?: HTMLElement | null;
  className?: string;
  closeDisabled?: boolean;
  dismissOnMask?: boolean;
  children?: ReactNode;
}

/**
 * R25 tiered confirmation over the shared Dialog shell. Button order is always
 * dismiss (secondary) then action (rightmost); destructive tiers use the CONS-R13
 * danger-tint secondary recipe, and irreversible actions require checking the
 * acknowledgement option before the action button enables.
 */
// reuse-ignore: UIF R25 entry point (UIF-06); BatchConfirmDialog now wraps it
export function ConfirmDialog({
  open = true,
  tier = "light",
  title,
  body,
  summary,
  items,
  confirmLabel,
  cancelLabel,
  layout = "alert",
  middleAction,
  onConfirm,
  onClose,
  pending = false,
  confirmDisabled = false,
  acknowledgementLabel,
  originElement,
  className = "",
  closeDisabled = false,
  dismissOnMask = true,
  children,
}: ConfirmDialogProps) {
  const titleId = useId();
  const [acknowledged, setAcknowledged] = useState(false);
  const irreversible = tier === "irreversible";
  const danger = tier !== "light";
  const hasItems = items !== undefined;

  useEffect(() => {
    if (open) setAcknowledged(false);
  }, [open, tier]);

  const blocked = pending || confirmDisabled || (items !== undefined && items.length === 0) || (irreversible && !acknowledged);
  const panelClass = [
    "mp-confirm-dialog",
    `mp-confirm-dialog--${tier}`,
    layout === "panel" ? "mp-confirm-dialog--panel" : hasItems ? "" : "mp-dialog-panel--alert",
    className,
  ].filter(Boolean).join(" ");

  return (
    <Dialog
      open={open}
      labelledBy={titleId}
      className={panelClass}
      dismissOnMask={dismissOnMask}
      originElement={originElement}
      pending={pending}
      closeDisabled={closeDisabled}
      onClose={onClose}
    >
      <header className="mp-dialog-header">
        <h2 id={titleId}>{title}</h2>
        {summary !== undefined ? <p className="mp-batch-summary">{summary}</p> : null}
      </header>
      {body !== undefined || children !== undefined || irreversible ? (
        <div className="mp-dialog-body">
          {body !== undefined ? (
            typeof body === "string" || typeof body === "number"
              ? <p className="mp-dialog-desc">{body}</p>
              : <div className="mp-dialog-desc">{body}</div>
          ) : null}
          {irreversible ? (
            <Checkbox
              checked={acknowledged}
              disabled={pending}
              label={acknowledgementLabel ?? confirmLabel}
              onChange={setAcknowledged}
            />
          ) : null}
          {children}
        </div>
      ) : null}
      {items !== undefined ? (
        <div className="mp-batch-list" role="list">
          {items.map((item) => (
            <div key={item.id} role="listitem" className="mp-batch-item">
              <span className="mp-batch-item-name mp-text-truncate" title={item.name}>{item.name}</span>
              <span className="mp-batch-item-size">{item.meta}</span>
              {item.onRemove ? (
                <IconButton
                  size="sm"
                  tone="danger"
                  className="mp-press"
                  disabled={pending}
                  label={item.removeLabel ?? item.name}
                  onClick={item.onRemove}
                >
                  <Icon name="x" size={14} />
                </IconButton>
              ) : null}
            </div>
          ))}
        </div>
      ) : null}
      <footer className="mp-dialog-footer">
        <Button variant="secondary" data-dialog-cancel disabled={pending}>{cancelLabel}</Button>
        {middleAction ? <Button variant="secondary" disabled={pending} onClick={middleAction.onSelect}>{middleAction.label}</Button> : null}
        <Button
          data-dialog-confirm
          variant={danger ? "dangerTint" : "primary"}
          disabled={blocked}
          aria-busy={pending || undefined}
          onClick={onConfirm}
        >
          {confirmLabel}
        </Button>
      </footer>
    </Dialog>
  );
}
