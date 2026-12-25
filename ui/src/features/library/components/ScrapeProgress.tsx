import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, IconButton, InlineNotice, SpaceNotice, useCompactViewport, useDismissOnOutsideClick } from "../../../components";
import { useFloatingPlacement } from "../../../components/floating";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../hooks/useScrapeJob";

const text = zhCN.library.scrape;

/** LIB2-3: the Library header entry for scrape progress. The popover lists every
 *  work of the batch / incomplete writes with its state; failed and interrupted
 *  writes can be retried or discarded here instead of reopening the panel (LIB2-4),
 *  individually or as a whole batch (H0-L01). */
export function ScrapeProgress({ job, disabled = false, compact: headerCompact, open: openProp, onOpenChange }: {
  job: ScrapeJob;
  disabled?: boolean;
  compact?: boolean;
  /** H0-L14: the ⋯ menu's 「查看未完成的写入」 opens the popover from outside. */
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
    onDismiss: () => close(true),
  });

  useEffect(() => {
    if (open) panelRef.current?.focus({ preventScroll: true });
  }, [open]);

  function close(restoreFocus: boolean) {
    setOpen(false);
    if (restoreFocus) buttonRef.current?.focus({ preventScroll: true });
  }

  if (!job.progressVisible) return null;
  const spaceCode = job.ops.map((op) => driveSpaceCode(op.error)).find((code) => code !== null) ?? null;
  const retryPreview = (folderId: string) => {
    void job.retryPreview([folderId]);
  };

  return <>
    {compact ? (
      <IconButton ref={setButtonRef} size="sm" label={job.progressLabel}
        aria-haspopup="dialog" aria-expanded={open} disabled={disabled}
        onClick={() => setOpen(!open)}>
        <Icon name={job.progressFailed ? "alert" : "refresh"} size={14} />
      </IconButton>
    ) : (
      <Button ref={setButtonRef} variant="secondary" size="sm" className="mp-scrape-progress-button"
        aria-haspopup="dialog" aria-expanded={open} disabled={disabled}
        onClick={() => setOpen(!open)}>
        <Icon name={job.progressFailed ? "alert" : "refresh"} size={14} />
        <span className="mp-text-truncate" title={job.progressLabel}>{job.progressLabel}</span>
      </Button>
    )}
    {open && createPortal(
      <div ref={panelRef} role="dialog" aria-label={text.progressPanel} tabIndex={-1}
        className="mp-glass mp-glass-menu mp-scrape-progress-popover"
        style={floating.style}>
        <strong className="mp-scrape-progress-title">{text.progressPanel}</strong>
        {job.progressError && !spaceCode && <InlineNotice tone="error" message={job.progressError} />}
        {spaceCode && <SpaceNotice code={spaceCode} labels={zhCN.driveSpace} fullWidth
          undone={zhCN.driveSpace.undone.works(job.ops.length)} />}
        <ul className="mp-scrape-progress-list">
          {job.progressRows.map((row) => <li key={row.folderId} data-state={row.state}>
            <span className="mp-scrape-progress-name mp-text-truncate" title={row.title}>{row.title}</span>
            <span className="mp-scrape-progress-state">{text.states[row.state]}</span>
            {row.opId && <>
              <Button size="sm" pending={job.busy} onClick={() => void job.retryOp(row.opId!)}>{text.retry}</Button>
              <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardOp(row.opId!)}>{text.discard}</Button>
            </>}
            {row.previewRetry && <Button size="sm" pending={job.busy} onClick={() => retryPreview(row.folderId)}>{text.retry}</Button>}
          </li>)}
        </ul>
        {job.ops.length > 0 && <div className="mp-scrape-progress-footer">
          <Button size="sm" pending={job.busy} onClick={() => void job.retryAllOps()}>{text.retryAll}</Button>
          <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardAllOps()}>{text.discardAll}</Button>
        </div>}
      </div>,
      document.body,
    )}
  </>;
}
