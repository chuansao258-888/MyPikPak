import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, IconButton, useCompactViewport, useDismissOnOutsideClick } from "../../../components";
import { useFloatingPlacement } from "../../../components/floating";

/** LIB-B34/B46: the entry of an organize run in the header of 影库, and the popover with its progress. */
// reuse-ignore: a header button with a progress popover; SortMenu is a menu of options and shares only its anchor hooks
export function OrganizeProgress({ visible, label, failed, panelLabel, section, compact: headerCompact, open: openProp, onOpenChange }: {
  visible: boolean;
  label: string;
  failed: boolean;
  panelLabel: string;
  section: ReactNode;
  compact?: boolean;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const [internalOpen, setInternalOpen] = useState(false);
  const open = openProp ?? internalOpen;
  const setOpen = (value: boolean) => {
    if (openProp === undefined) setInternalOpen(value);
    onOpenChange?.(value);
  };
  const buttonRef = useRef<HTMLButtonElement>(null);
  const [anchorEl, setAnchorEl] = useState<HTMLButtonElement | null>(null);
  const setButtonRef = useCallback((node: HTMLButtonElement | null) => {
    buttonRef.current = node;
    setAnchorEl(node);
  }, []);
  const viewportCompact = useCompactViewport();
  const compact = headerCompact ?? viewportCompact;
  const panelRef = useRef<HTMLDivElement>(null);
  const floating = useFloatingPlacement({
    anchor: anchorEl,
    floatingRef: panelRef,
    placement: "bottom-end",
    offset: 4,
    margin: 8,
    open,
  });

  useDismissOnOutsideClick({
    open,
    refs: [buttonRef, panelRef],
    onDismiss: () => {
      setOpen(false);
      buttonRef.current?.focus({ preventScroll: true });
    },
  });

  useEffect(() => {
    if (open) panelRef.current?.focus({ preventScroll: true });
  }, [open]);

  if (!visible) return null;
  const icon = <Icon name={failed ? "alert" : "refresh"} size={14} />;
  return <>
    {compact ? (
      <IconButton ref={setButtonRef} size="sm" label={label}
        aria-haspopup="dialog" aria-expanded={open}
        onClick={() => setOpen(!open)}>
        {icon}
      </IconButton>
    ) : (
      <Button ref={setButtonRef} variant="secondary" size="sm" className="mp-scrape-progress-button"
        aria-haspopup="dialog" aria-expanded={open}
        onClick={() => setOpen(!open)}>
        {icon}
        <span className="mp-text-truncate" title={label}>{label}</span>
      </Button>
    )}
    {open && createPortal(
      <div ref={panelRef} role="dialog" aria-label={panelLabel} tabIndex={-1}
        className="mp-glass mp-glass-menu mp-scrape-progress-popover"
        style={floating.style}>
        {section}
      </div>,
      document.body,
    )}
  </>;
}
