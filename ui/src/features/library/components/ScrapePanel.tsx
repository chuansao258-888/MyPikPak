import { useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Button, Checkbox, Icon, IconButton, InlineNotice, KeepAliveActiveContext, OverlayScrim, SpaceNotice } from "../../../components";
import { useRowPitch } from "../../../components/useRowPitch";
import { OPEN_OVERLAY_SELECTOR, usePageEscapeFallback } from "../../../components/useBlankClickClear";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { libraryWorkLabel } from "../domain/workLabel";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../hooks/useScrapeJob";
import { reason, rowFailed, ScrapeRow } from "./ScrapeRow";

const text = zhCN.library.scrape;
const SCRAPE_ROW_HEIGHT = 118;

/** L17: rows whose bottom edge falls below the list's visible area. */
export function hiddenRowCount(rows: ReadonlyArray<{ top: number; bottom: number }>, viewport: { bottom: number }): number {
  return rows.filter((row) => row.bottom > viewport.bottom + 1).length;
}

export function IncompleteWrites({ job, folderId }: { job: ScrapeJob; folderId?: string }) {
  const ops = job.ops.filter((op) => (!folderId || op.folderId === folderId) && !job.isWriting(op));
  if (!ops.length) return null;
  const titles = new Map([...job.works, ...job.rows.map((r) => r.work)].map((w) =>
    [w.folderId, libraryWorkLabel(w)],
  ));
  return <section className="mp-scrape-incomplete" data-testid="incomplete-writes">
    <strong>{text.incomplete}</strong>
    {ops.map((op) => <IncompleteWrite key={op.opId} job={job} op={op}
      title={folderId ? null : titles.get(op.folderId) ?? zhCN.library.unnamedWork} />)}
  </section>;
}

/** UI-79: the text over the whole card, its buttons in one row below; the card is the only surface. */
// reuse-ignore: renders SpaceNotice for a lack of space; it only lays its parts out with 重试 and 放弃
function IncompleteWrite({ job, op, title }: { job: ScrapeJob; op: ScrapeJob["ops"][number]; title: string | null }) {
  const space = driveSpaceCode(op.error);
  const layout = (message: string, viewSpace?: ReactNode) => <>
    <p>{message}</p>
    <div className="mp-scrape-incomplete-actions">
      {viewSpace}
      <Button size="sm" pending={job.busy} onClick={() => void job.retryOp(op.opId)}>{text.retry}</Button>
      <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardOp(op.opId)}>{text.discard}</Button>
    </div>
  </>;
  return <div className="mp-scrape-incomplete-item">
    {title && <b>{title}</b>}
    {space
      ? <SpaceNotice code={space} labels={zhCN.driveSpace} undone={zhCN.driveSpace.undone.works(1)}>{layout}</SpaceNotice>
      : layout(job.retrying === op.opId && !op.error ? text.writing : reason(op.error, op.step))}
  </div>;
}

/** UI-77: on the page level like every floating surface: inside the content panel its glass could blur
 *  neither the wallpaper nor the page. It leaves with its page and comes back where its list stood. */
export function ScrapePanel({ job, area }: { job: ScrapeJob; area?: RefObject<HTMLElement | null> }) {
  const active = useContext(KeepAliveActiveContext);
  const listTop = useRef(0);
  return active ? createPortal(<ScrapeDock job={job} area={area} listTop={listTop} />, document.body) : null;
}

// reuse-ignore: the panel's own frame; it shares useVirtualRows with FileList, not its cards, selection or motion
function ScrapeDock({ job, area, listTop }: {
  job: ScrapeJob; area?: RefObject<HTMLElement | null>; listTop: RefObject<number>;
}) {
  const rows = job.shown;
  const ready = rows.filter((row) => row.outcome).length;
  const eligible = rows.filter(job.eligible).length;
  const failures = rows.filter((row) => row.outcome?.kind === "failed" || row.outcome?.kind === "not_found");
  const missing = failures.some((row) => row.outcome?.kind === "not_found");
  const nothingToWrite = rows.every(rowFailed);
  const dock = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [hidden, setHidden] = useState(0);
  const rowHeight = useRowPitch({ listRef: list, cardSelector: ".mp-scrape-row", initial: SCRAPE_ROW_HEIGHT });
  const { startIndex, endIndex, visibleEndIndex, spacerStyle } = useVirtualRows({
    itemCount: rows.length,
    viewMode: "list",
    containerRef: scroll,
    listBodyRef: list,
    rowHeight,
    scrollSelector: ".mp-scrape-scroll",
    overscanViewport: true,
  });

  // N4: the dock covers the scroller of the library, below its header.
  useLayoutEffect(() => {
    const node = dock.current;
    const host = area?.current;
    if (!node || !host) return;
    const place = () => {
      const box = host.getBoundingClientRect();
      node.style.setProperty("--mp-scrape-top", `${box.top}px`);
      node.style.setProperty("--mp-scrape-left", `${box.left}px`);
      node.style.setProperty("--mp-scrape-width", `${box.width}px`);
      node.style.setProperty("--mp-scrape-height", `${box.height}px`);
    };
    place();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(place) : null;
    observer?.observe(host);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
    };
  }, [area]);

  useLayoutEffect(() => {
    if (scroll.current) scroll.current.scrollTop = listTop.current;
    // The button that opened the panel is gone; Tab and Esc go on from the panel.
    if (document.activeElement === document.body) panel.current?.focus({ preventScroll: true });
  }, [listTop]);

  // UI-82: the focus can lie on the body, after 重试 took its button away.
  usePageEscapeFallback((event) => {
    if (document.querySelector(OPEN_OVERLAY_SELECTOR)) return;
    event.preventDefault();
    job.closePanel();
  }, true);

  // L17: keep "还有 N 项" truthful while the list scrolls or the panel resizes.
  useEffect(() => {
    setHidden(rows.length === 0 ? 0 : Math.max(0, rows.length - 1 - visibleEndIndex));
  }, [rows.length, visibleEndIndex]);

  const renderedRows = endIndex >= startIndex ? rows.slice(startIndex, endIndex + 1) : [];
  return <div className="mp-scrape-dock" ref={dock}>
    <OverlayScrim mode="clear" className="mp-scrape-scrim" onDismiss={() => job.closePanel()} />
    <aside ref={panel} tabIndex={-1} data-focus-sink className="mp-scrape-panel mp-glass-menu" aria-label={text.panel} onKeyDown={(event) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      job.closePanel();
    }}>
      <header>
        <h2>{text.panel}</h2>
        <span role="status">{rows.length > 0 ? text.progress(job.shownCount.done, job.shownCount.total) : ""}</span>
        {eligible > 0 && rows.length > 1 && <Checkbox label={text.selectAll} disabled={job.busy}
          checked={job.selected.length === eligible} onChange={(checked) => job.check(checked)} />}
        <IconButton size="sm" label={text.close} onClick={job.closePanel}><Icon name="x" size={16} /></IconButton>
      </header>
      <div className="mp-scrape-scroll" ref={scroll} onScroll={(event) => { listTop.current = event.currentTarget.scrollTop; }}>
        <div>
          <IncompleteWrites job={job} folderId={job.single ?? undefined} />
          <ul ref={list as unknown as RefObject<HTMLUListElement>} style={spacerStyle} data-choices={nothingToWrite ? "none" : undefined}>{renderedRows.map((row) => <ScrapeRow key={row.work.folderId} job={job} row={row} />)}</ul>
        </div>
      </div>
      {hidden > 0 && <p className="mp-scrape-more" role="status">{text.more(hidden)}</p>}
      {failures.length > 1 && ready === rows.length && <div className="mp-scrape-retry-all">
        <span>{missing ? text.unmatchedCount(failures.length) : text.failedCount(failures.length)}</span>
        <Button size="sm" pending={job.busy} onClick={() => void job.retryPreview(failures.map((row) => row.work.folderId))}>{text.retryAll}</Button>
      </div>}
      {job.error && <InlineNotice tone="error" message={job.error} />}
      <footer>
        {!nothingToWrite && <div className="mp-scrape-options">
          <Checkbox label={text.overwrite} checked={job.overwrite} disabled={job.busy} onChange={job.setOverwrite} />
          <Checkbox label={text.withSubtitles} checked={job.withSubtitles} disabled={job.busy} onChange={job.setWithSubtitles} />
        </div>}
        <div className="mp-scrape-actions">
          {!nothingToWrite && <span>{text.selected(job.selected.length)}</span>}
          <Button size="sm" onClick={job.closePanel}>{job.busy || nothingToWrite ? text.close : text.cancel}</Button>
          {!nothingToWrite && <Button size="sm" variant="primary" pending={job.busy} disabled={!job.selected.length} onClick={() => void job.commitSelected()}>
            {job.busy ? text.writing : text.commit}
          </Button>}
        </div>
      </footer>
    </aside>
  </div>;
}
