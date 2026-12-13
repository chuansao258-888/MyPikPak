import { Button, Checkbox } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ScrapeJob } from "../hooks/useScrapeJob";
import { reason, ScrapeRow } from "./ScrapeRow";

const text = zhCN.library.scrape;
export function IncompleteWrites({ job, folderId }: { job: ScrapeJob; folderId?: string }) {
  const ops = job.ops.filter((op) => !folderId || op.folderId === folderId);
  if (!ops.length) return null;
  const titles = new Map([...job.works, ...job.rows.map((r) => r.work)].map((w) =>
    [w.folderId, w.title ?? w.manualCode ?? w.code ?? w.folderId],
  ));
  return <section className="mp-scrape-incomplete">
    <strong>{text.incomplete}</strong>
    {ops.map((op) => <div key={op.opId}>
      <span>
        {!folderId && <b>{titles.get(op.folderId) ?? op.folderId}</b>}
        {reason(op.error)}
      </span>
      <Button size="sm" disabled={job.busy} onClick={() => void job.retryOp(op.opId)}>{text.retry}</Button>
      <Button size="sm" variant="ghost" disabled={job.busy} onClick={() => void job.discardOp(op.opId)}>{text.discard}</Button>
    </div>)}
  </section>;
}

export function ScrapePanel({ job }: { job: ScrapeJob }) {
  const ready = job.rows.filter((row) => row.outcome).length;
  const eligible = job.rows.filter(job.eligible).length;
  const failures = job.rows.filter((row) => row.outcome?.kind === "failed");
  return <div className="mp-scrape-dock">
    <aside className="mp-scrape-panel" aria-label={text.panel} onKeyDown={(event) => {
      if (event.key === "Escape" && !event.defaultPrevented) job.cancelPreview();
    }}>
      <header>
        <h2>{text.panel}</h2>
        <span role="status">{text.progress(ready, job.rows.length)}</span>
        {job.rows.length > 0 && <Checkbox label={text.selectAll} disabled={!eligible || job.busy}
          checked={eligible > 0 && job.selected.length === eligible} onChange={(checked) => job.check(checked)} />}
      </header>
      <div className="mp-scrape-scroll">
        <IncompleteWrites job={job} />
        <ul>{job.rows.map((row) => <ScrapeRow key={row.work.folderId} job={job} row={row} />)}</ul>
        {failures.length > 0 && ready === job.rows.length &&
          <Button size="sm" disabled={job.busy} onClick={() => void job.startPreview(failures.map((row) => row.work))}>{text.retry}</Button>}
      </div>
      {job.error && <p role="alert" className="mp-library-error">{job.error}</p>}
      <footer>
        {job.rows.length > 0 && <><Checkbox label={text.overwrite} checked={job.overwrite} disabled={job.busy} onChange={job.setOverwrite} />
        <span>{text.selected(job.selected.length)}</span></>}
        <div>
          {job.cursor && <Button disabled={job.busy || ready !== job.rows.length} onClick={() => void job.startPreview(undefined, job.cursor)}>{text.next}</Button>}
          <Button onClick={job.cancelPreview}>{job.busy ? text.close : text.cancel}</Button>
          {job.rows.length > 0 && <Button variant="primary" disabled={job.busy || !job.selected.length} onClick={() => void job.commitSelected()}>
            {job.busy ? text.writing : text.commit}
          </Button>}
        </div>
      </footer>
    </aside>
  </div>;
}
