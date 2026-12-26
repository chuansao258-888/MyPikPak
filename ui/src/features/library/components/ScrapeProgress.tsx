import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button, Icon, IconButton, InlineNotice, ProgressBar, SpaceNotice, useCompactViewport, useDismissOnOutsideClick } from "../../../components";
import { ConfirmDialog } from "../../../components/ConfirmDialog";
import { useFloatingPlacement } from "../../../components/floating";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../hooks/useScrapeJob";

const text = zhCN.library.scrape;

/** LIB2-3: the Library header entry for scrape progress. The popover lists every
 *  work of the batch / incomplete writes with its state; failed and interrupted
 *  writes can be retried or discarded here instead of reopening the panel (LIB2-4),
 *  individually or as a whole batch (H0-L01). LIB-B33: while a look-up runs in
 *  the background it shows how far it is and offers 查看结果 / 停止. */
export function ScrapeProgress({ job, disabled = false, compact: headerCompact, open: openProp, onOpenChange, organize }: {
  job: ScrapeJob;
  disabled?: boolean;
  compact?: boolean;
  /** H0-L14: the ⋯ menu's 「查看未完成的写入」 opens the popover from outside. */
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  /** LIB-B34/B46: the organize run stands in the same popover, next to the scrape job. */
  organize?: { visible: boolean; label: string; failed: boolean; panelLabel: string; section: ReactNode };
}) {
  const [internalOpen, setInternalOpen] = useState(false);
  const open = openProp ?? internalOpen;
  const setOpen = (value: boolean) => {
    if (openProp === undefined) setInternalOpen(value);
    onOpenChange?.(value);
  };
  const [confirmStop, setConfirmStop] = useState<"stop" | "discard" | null>(null);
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

  if (!job.progressVisible && !organize?.visible) return null;
  // One button for both: what runs names it, so an old unfinished write never hides an organize run.
  const jobRuns = job.progressVisible && ((job.lookup.visible && job.lookup.running) || job.writeProgress.running);
  const named = organize?.visible && !jobRuns ? organize : null;
  const buttonLabel = named ? named.label : job.progressLabel;
  const buttonFailed = named ? named.failed : job.progressFailed;
  const panelLabel = named ? named.panelLabel : text.progressPanel;
  const spaceCode = job.ops.map((op) => driveSpaceCode(op.error)).find((code) => code !== null) ?? null;
  const retryPreview = (folderId: string) => {
    void job.retryPreview([folderId]);
  };
  const lookup = job.lookup;
  const askStop = () => {
    if (lookup.dropCount > 0) {
      setConfirmStop(lookup.running ? "stop" : "discard");
      return;
    }
    close(false);
    void job.stopPreview();
  };
  const viewResults = () => {
    close(false);
    void job.openResults();
  };
  const confirmStopNow = () => {
    setConfirmStop(null);
    close(false);
    void job.stopPreview();
  };

  return <>
    {compact ? (
      <IconButton ref={setButtonRef} size="sm" label={buttonLabel}
        aria-haspopup="dialog" aria-expanded={open} disabled={disabled}
        onClick={() => setOpen(!open)}>
        <Icon name={buttonFailed ? "alert" : "refresh"} size={14} />
      </IconButton>
    ) : (
      <Button ref={setButtonRef} variant="secondary" size="sm" className="mp-scrape-progress-button"
        aria-haspopup="dialog" aria-expanded={open} disabled={disabled}
        onClick={() => setOpen(!open)}>
        <Icon name={buttonFailed ? "alert" : "refresh"} size={14} />
        <span className="mp-text-truncate" title={buttonLabel}>{buttonLabel}</span>
      </Button>
    )}
    {open && createPortal(
      <div ref={panelRef} role="dialog" aria-label={panelLabel} tabIndex={-1}
        className="mp-glass mp-glass-menu mp-scrape-progress-popover"
        style={floating.style}>
        {lookup.visible && <section className="mp-scrape-progress-lookup">
          <strong className="mp-scrape-progress-title">
            {lookup.running ? text.lookupTitle(lookup.done, lookup.total) : text.lookupDoneTitle(lookup.done, lookup.total)}
          </strong>
          <ProgressBar value={lookup.total > 0 ? lookup.done / lookup.total : null} label={text.lookupPanel} />
          <span className="mp-scrape-progress-meta">{text.lookupMatched(lookup.matched)}</span>
          {lookup.running && <span className="mp-scrape-progress-meta">{text.lookupBackgroundHint}</span>}
          <div className="mp-scrape-progress-footer">
            <Button size="sm" variant="secondary" disabled={disabled || job.busy} onClick={askStop}>
              {lookup.running ? text.stop : text.discardResults}
            </Button>
            <Button size="sm" variant="primary" disabled={disabled || job.busy} onClick={viewResults}>{text.viewResults}</Button>
          </div>
        </section>}
        {organize?.visible && organize.section}
        {!lookup.visible && job.progressVisible && <strong className="mp-scrape-progress-title">{text.progressPanel}</strong>}
        {job.progressError && !spaceCode && <InlineNotice tone="error" message={job.progressError} />}
        {spaceCode && <SpaceNotice code={spaceCode} labels={zhCN.driveSpace} fullWidth
          undone={zhCN.driveSpace.undone.works(job.ops.length)} />}
        {job.progressRows.length > 0 && <ul className="mp-scrape-progress-list">
          {job.progressRows.map((row) => <li key={row.folderId} data-state={row.state}>
            <span className="mp-scrape-progress-name mp-text-truncate" title={row.title}>{row.title}</span>
            <span className="mp-scrape-progress-state">{text.states[row.state]}</span>
            {row.opId && <>
              <Button size="sm" pending={job.busy} onClick={() => void job.retryOp(row.opId!)}>{text.retry}</Button>
              <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardOp(row.opId!)}>{text.discard}</Button>
            </>}
            {row.previewRetry && <Button size="sm" pending={job.busy} onClick={() => retryPreview(row.folderId)}>{text.retry}</Button>}
          </li>)}
        </ul>}
        {job.progressHidden > 0 && <p className="mp-scrape-more" role="status">{text.moreWorks(job.progressHidden)}</p>}
        {job.ops.length > 0 && <div className="mp-scrape-progress-footer">
          <Button size="sm" pending={job.busy} onClick={() => void job.retryAllOps()}>{text.retryAll}</Button>
          <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardAllOps()}>{text.discardAll}</Button>
        </div>}
      </div>,
      document.body,
    )}
    <ConfirmDialog open={confirmStop !== null} tier="destructive"
      title={confirmStop === "discard" ? text.discardResultsConfirmTitle : text.stopConfirmTitle}
      body={confirmStop === "discard" ? text.discardResultsConfirmBody(lookup.dropCount) : text.stopConfirmBody(lookup.dropCount)}
      confirmLabel={confirmStop === "discard" ? text.discard : text.stop} cancelLabel={text.cancel}
      onConfirm={confirmStopNow} onClose={() => setConfirmStop(null)} />
  </>;
}
