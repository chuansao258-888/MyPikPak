import { useContext, useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Button, Checkbox, Icon, IconButton, InlineNotice, KeepAliveActiveContext, OverlayScrim, SpaceNotice } from "../../../components";
import { OPEN_OVERLAY_SELECTOR, usePageEscapeFallback } from "../../../components/useBlankClickClear";
import type { LibraryWriteOp } from "../../../domain/library";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../scrapeJob";
import { reason, rowFailed, ScrapeRow } from "./ScrapeRow";
import { needsCheck } from "./scrapeResult";
import { SiteCheckNotice } from "./SiteCheckNotice";

const text = zhCN.library.scrape;

export function IncompleteWrites({ job, folderId }: { job: ScrapeJob; folderId: string }) {
  const ops = job.unfinished.filter((op) => op.folderId === folderId);
  if (!ops.length) return null;
  return <section className="mp-scrape-incomplete" data-testid="incomplete-writes">
    <strong>{text.incomplete}</strong>
    {ops.map((op) => <IncompleteWrite key={op.opId} job={job} op={op} />)}
  </section>;
}

/** UI-79: the text over the whole card, its buttons in one row below; the card is the only surface. */
// reuse-ignore: renders SpaceNotice for a lack of space; it only lays its parts out with 重试 and 放弃
function IncompleteWrite({ job, op }: { job: ScrapeJob; op: LibraryWriteOp }) {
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
    {space
      ? <SpaceNotice code={space} labels={zhCN.driveSpace} undone={zhCN.driveSpace.undone.works(1)}>{layout}</SpaceNotice>
      : layout(job.retrying === op.opId && !op.error ? text.writing : reason(op.error, op.step))}
  </div>;
}

/** UI-77: on the page level like every floating surface: inside the content panel its glass could blur
 *  neither the wallpaper nor the page. It leaves with its page and comes back where its list stood. */
export function ScrapePanel({ job, folderId, area }: { job: ScrapeJob; folderId: string; area?: RefObject<HTMLElement | null> }) {
  const active = useContext(KeepAliveActiveContext);
  const listTop = useRef(0);
  return active ? createPortal(<ScrapeDock job={job} folderId={folderId} area={area} listTop={listTop} />, document.body) : null;
}

/** LIB-B76 / R5-7: one work only, also when its row is gone. A work that is being written shows how far it is. */
function rowOf(job: ScrapeJob, folderId: string) {
  const row = job.rows.find((item) => item.work.folderId === folderId);
  if (row) return row;
  const written = job.writes.get(folderId)?.row;
  return written && { ...written, step: written.step ?? "organize" as const };
}

function ScrapeDock({ job, folderId, area, listTop }: {
  job: ScrapeJob; folderId: string; area?: RefObject<HTMLElement | null>; listTop: RefObject<number>;
}) {
  const row = rowOf(job, folderId);
  const chosen = row !== undefined && row.checked && job.eligible(row);
  const check = row !== undefined && needsCheck(row);
  const siteCheckNeeded = job.siteCheckNeeded ?? false;
  const showSiteCheck = Boolean(check || (siteCheckNeeded && job.rows.length));
  const nothingToWrite = !row || rowFailed(row) || check;
  const dock = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLElement>(null);
  const scroll = useRef<HTMLDivElement>(null);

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

  return <div className="mp-scrape-dock" ref={dock}>
    <OverlayScrim mode="clear" className="mp-scrape-scrim" onDismiss={() => job.closePanel()} />
    <aside ref={panel} tabIndex={-1} data-focus-sink className="mp-scrape-panel mp-glass-menu" aria-label={text.panel} onKeyDown={(event) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      job.closePanel();
    }}>
      <header>
        <h2>{text.panel}</h2>
        <span role="status">{row ? text.progress(row.outcome ? 1 : 0, 1) : ""}</span>
        <IconButton size="sm" label={text.close} onClick={job.closePanel}><Icon name="x" size={16} /></IconButton>
      </header>
      <div className="mp-scrape-scroll" ref={scroll} onScroll={(event) => { listTop.current = event.currentTarget.scrollTop; }}>
        <div>
          <IncompleteWrites job={job} folderId={folderId} />
          {showSiteCheck && <SiteCheckNotice count={check ? 1 : 0} needed={siteCheckNeeded}
            state={job.siteCheck ?? "idle"} onOpen={job.openSiteCheck ?? (() => undefined)} />}
          <ul data-choices={nothingToWrite ? "none" : undefined}>{row && <ScrapeRow job={job} row={row} />}</ul>
        </div>
      </div>
      {job.error && <InlineNotice tone="error" message={job.error} />}
      <footer>
        {!nothingToWrite && <div className="mp-scrape-options">
          <Checkbox label={text.overwrite} checked={job.overwrite} disabled={job.busy} onChange={job.setOverwrite} />
          <Checkbox label={text.withSubtitles} checked={job.withSubtitles} disabled={job.busy} onChange={job.setWithSubtitles} />
        </div>}
        <div className="mp-scrape-actions">
          {!nothingToWrite && <span>{text.selected(chosen ? 1 : 0)}</span>}
          <Button size="sm" onClick={job.closePanel}>{job.busy || nothingToWrite ? text.close : text.cancel}</Button>
          {!nothingToWrite && <Button size="sm" variant="primary" pending={job.busy} disabled={!chosen} onClick={() => void job.commitWorks([folderId])}>
            {job.busy ? text.writing : text.commit}
          </Button>}
        </div>
      </footer>
    </aside>
  </div>;
}
