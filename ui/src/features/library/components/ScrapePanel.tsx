import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { Button, Checkbox, Icon, IconButton, InlineNotice, OverlayScrim, SpaceNotice } from "../../../components";
import { useRowPitch } from "../../../components/useRowPitch";
import { useVirtualRows } from "../../../components/useVirtualRows";
import { libraryWorkLabel } from "../domain/workLabel";
import { driveSpaceCode } from "../../../domain/driveSpace";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../hooks/useScrapeJob";
import { reason, ScrapeRow } from "./ScrapeRow";

const text = zhCN.library.scrape;
const SCRAPE_ROW_HEIGHT = 118;

/** L17: rows whose bottom edge falls below the list's visible area. */
export function hiddenRowCount(rows: ReadonlyArray<{ top: number; bottom: number }>, viewport: { bottom: number }): number {
  return rows.filter((row) => row.bottom > viewport.bottom + 1).length;
}

export function IncompleteWrites({ job, folderId }: { job: ScrapeJob; folderId?: string }) {
  const ops = job.ops.filter((op) => !folderId || op.folderId === folderId);
  if (!ops.length) return null;
  const titles = new Map([...job.works, ...job.rows.map((r) => r.work)].map((w) =>
    [w.folderId, libraryWorkLabel(w)],
  ));
  return <section className="mp-scrape-incomplete" data-testid="incomplete-writes">
    <strong>{text.incomplete}</strong>
    {ops.map((op) => {
      const space = driveSpaceCode(op.error);
      return <div key={op.opId}>
        <span>
          {!folderId && <b>{titles.get(op.folderId) ?? zhCN.library.unnamedWork}</b>}
          {space
            ? <SpaceNotice code={space} labels={zhCN.driveSpace} size="sm"
              undone={zhCN.driveSpace.undone.works(1)} />
            : reason(op.error, op.step)}
        </span>
        <Button size="sm" pending={job.busy} onClick={() => void job.retryOp(op.opId)}>{text.retry}</Button>
        <Button size="sm" variant="ghost" pending={job.busy} onClick={() => void job.discardOp(op.opId)}>{text.discard}</Button>
      </div>;
    })}
  </section>;
}

export function ScrapePanel({ job }: { job: ScrapeJob }) {
  const ready = job.rows.filter((row) => row.outcome).length;
  const eligible = job.rows.filter(job.eligible).length;
  const failures = job.rows.filter((row) => row.outcome?.kind === "failed" || row.outcome?.kind === "not_found");
  const dock = useRef<HTMLDivElement>(null);
  const scroll = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [hidden, setHidden] = useState(0);
  const rowHeight = useRowPitch({ listRef: list, cardSelector: ".mp-scrape-row", initial: SCRAPE_ROW_HEIGHT });
  const { startIndex, endIndex, visibleEndIndex, spacerStyle } = useVirtualRows({
    itemCount: job.rows.length,
    viewMode: "list",
    containerRef: scroll,
    listBodyRef: list,
    rowHeight,
    scrollSelector: ".mp-scrape-scroll",
    overscanViewport: true,
  });

  // L16/N4: the drawer opens under the whole pinned block (title row + filter
  // row), and its scrim covers the content column from there to the panel
  // bottom. Both geometries are measured from the live layout: the scrim is an
  // absolute child of the sticky dock (a fixed child would be anchored to the
  // glass content panel, which forms its containing block), so its offsets are
  // taken relative to the dock instead of the viewport.
  useLayoutEffect(() => {
    const node = dock.current;
    const page = node?.closest<HTMLElement>(".mp-library-page");
    const sticky = page?.querySelector<HTMLElement>(".mp-library-sticky");
    if (!node || !page || !sticky) return;
    const place = () => {
      const pageRect = page.getBoundingClientRect();
      const stickyRect = sticky.getBoundingClientRect();
      const top = stickyRect.bottom - pageRect.top + 8;
      node.style.setProperty("--mp-scrape-top", `${Math.max(0, Math.round(top))}px`);
      // The panel fills the scrollport from the sticky block bottom to its lower
      // edge (the floating ball is hidden while the drawer is open).
      node.style.setProperty("--mp-scrape-max", `${Math.max(260, Math.round(page.clientHeight - top - 24))}px`);
      const dockRect = node.getBoundingClientRect();
      // UI-43: the scrim covers the page without its scrollbar, so it never widens the page.
      node.style.setProperty("--mp-scrape-scrim-left", `${Math.round(pageRect.left + page.clientLeft - dockRect.left)}px`);
      node.style.setProperty("--mp-scrape-scrim-width", `${page.clientWidth}px`);
      node.style.setProperty("--mp-scrape-scrim-height", `${Math.max(0, Math.round(pageRect.bottom - dockRect.top))}px`);
    };
    place();
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(place) : null;
    observer?.observe(sticky);
    observer?.observe(page);
    window.addEventListener("resize", place);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", place);
    };
  }, []);

  // L17: keep "还有 N 项" truthful while the list scrolls or the panel resizes.
  useEffect(() => {
    setHidden(job.rows.length === 0 ? 0 : Math.max(0, job.rows.length - 1 - visibleEndIndex));
  }, [job.rows.length, visibleEndIndex]);

  const renderedRows = endIndex >= startIndex ? job.rows.slice(startIndex, endIndex + 1) : [];
  return <div className="mp-scrape-dock" ref={dock}>
    <div className="mp-scrape-dock-layer">
      <OverlayScrim mode="column" className="mp-scrape-scrim" onDismiss={() => job.closePanel()} />
    </div>
    <aside className="mp-scrape-panel mp-glass-menu" aria-label={text.panel} onKeyDown={(event) => {
      if (event.key === "Escape" && !event.defaultPrevented) job.closePanel();
    }}>
      <header>
        <h2>{text.panel}</h2>
        <span role="status">{text.progress(job.lookup.done, job.lookup.total)}</span>
        {job.rows.length > 0 && <Checkbox label={text.selectAll} disabled={!eligible || job.busy}
          checked={eligible > 0 && job.selected.length === eligible} onChange={(checked) => job.check(checked)} />}
        <IconButton size="sm" label={text.close} onClick={job.closePanel}><Icon name="x" size={16} /></IconButton>
      </header>
      <div className="mp-scrape-scroll" ref={scroll}>
        <IncompleteWrites job={job} />
        <ul ref={list as unknown as RefObject<HTMLUListElement>} style={spacerStyle}>{renderedRows.map((row) => <ScrapeRow key={row.work.folderId} job={job} row={row} />)}</ul>
        {failures.length > 0 && ready === job.rows.length &&
          <Button size="sm" pending={job.busy} onClick={() => void job.retryPreview(failures.map((row) => row.work.folderId))}>{text.retryAll}</Button>}
      </div>
      {hidden > 0 && <p className="mp-scrape-more" role="status">{text.more(hidden)}</p>}
      {job.error && <InlineNotice tone="error" message={job.error} />}
      <footer>
        {job.rows.length > 0 && <><Checkbox label={text.overwrite} checked={job.overwrite} disabled={job.busy} onChange={job.setOverwrite} />
        <span>{text.selected(job.selected.length)}</span></>}
        <div>
          <Button size="sm" onClick={job.closePanel}>{job.busy ? text.close : text.cancel}</Button>
          {job.rows.length > 0 && <Checkbox label={text.withSubtitles} checked={job.withSubtitles} disabled={job.busy} onChange={job.setWithSubtitles} />}
          {job.rows.length > 0 && <Button size="sm" variant="primary" pending={job.busy} disabled={!job.selected.length} onClick={() => void job.commitSelected()}>
            {job.busy ? text.writing : text.commit}
          </Button>}
        </div>
      </footer>
    </aside>
  </div>;
}
