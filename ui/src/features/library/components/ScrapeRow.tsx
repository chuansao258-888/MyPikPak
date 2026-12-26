import { useId } from "react";
import { Button, Checkbox, Icon, Select, Spinner } from "../../../components";
import { libraryWorkLabel } from "../domain/workLabel";
import { zhCN } from "../../../locales/zh-CN";
import type { PreviewRow, ScrapeJob } from "../scrapeJob";
import { additions, rowFailed, scrapeResult } from "./scrapeResult";

export { reason, rowFailed } from "./scrapeResult";

const text = zhCN.library.scrape;
export function ScrapeRow({ row, job }: { row: PreviewRow; job: ScrapeJob }) {
  const { work, outcome, step, detail } = row;
  const id = useId();
  const code = detail?.code || work.manualCode || work.code || null;
  const title = detail?.title || work.title || null;
  const { hit, status, statusKey, noCover, javDbCover, why, matchingCover } = scrapeResult(row, job.overwrite);
  const choices = outcome?.kind === "ambiguous" ? outcome.value : null;
  const selectable = job.eligible(row);
  const label = code && title ? `${code} · ${title}` : title || libraryWorkLabel(work);
  const detailLine = detail
    ? [detail.performers.filter(Boolean).join("、"), detail.releaseDate].filter(Boolean).join(" · ")
    : "";
  const failed = rowFailed(row);
  return <li className="mp-scrape-row">
    <div className="mp-scrape-poster" aria-hidden={matchingCover ? undefined : true}>
      {matchingCover
        ? <Spinner size="sm" label={text.stage.coverMatching} />
        : <Icon name="folder" size={20} />}
    </div>
    <div className="mp-scrape-body">
      <div className="mp-scrape-summary">
        {failed
          ? <span className="mp-scrape-title mp-text-truncate" title={label}>{label}</span>
          : <Checkbox checked={selectable && row.checked} disabled={!selectable || job.busy}
            label={label}
            onChange={(checked) => job.check(checked, work.folderId)} />}
      </div>
      <div className="mp-scrape-status">
        <span className="mp-scrape-badge" data-status={statusKey}>
          {noCover ? <Icon name="alert" size={12} /> : null}
          {status}
        </span>
        {javDbCover && <span className="mp-scrape-badge" data-status="source" data-cover-source={hit?.cover}>{javDbCover}</span>}
        {why && <span className="mp-scrape-reason">{why}</span>}
      </div>
      {detailLine && <p className="mp-scrape-detail mp-text-truncate" title={detailLine}>{detailLine}</p>}
      {hit && !step && <small>{additions(hit, job.overwrite)}</small>}
      {choices && <div inert={row.choosing || job.busy}>
        <label className="mp-sr-only" htmlFor={id}>{text.choose}</label>
        <Select id={id} value="" onChange={(value) => {
          const choice = choices.find((item) => item.candidateId === value);
          if (choice) void job.chooseCandidate(row, choice);
        }}>
        <option value="" disabled>{text.choose}</option>
        {choices.map((choice) => <option key={choice.candidateId} value={choice.candidateId}>
          {choice.title || choice.candidateId}
        </option>)}
        </Select>
      </div>}
    </div>
    {failed && !step && <Button size="sm" pending={job.busy} onClick={() => void job.retryPreview([work.folderId])}>{text.retry}</Button>}
  </li>;
}
