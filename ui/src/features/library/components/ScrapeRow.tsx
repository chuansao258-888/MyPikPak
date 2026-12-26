import { useId } from "react";
import { Button, Checkbox, Icon, Select, Spinner } from "../../../components";
import type { LibraryWriteOp, ScrapeCandidate } from "../../../domain/library";
import { DRIVE_SPACE_MESSAGE_KEYS } from "../../../domain/driveSpace";
import { libraryWorkLabel } from "../domain/workLabel";
import { resolveMessage, zhCN } from "../../../locales/zh-CN";
import type { PreviewRow, ScrapeJob } from "../scrapeJob";

const text = zhCN.library.scrape;
/** UI-22: write-op codes resolve through the shared error table; an unknown
 *  code gets the general write sentence, never the code. */
const WRITE_ERROR_KEYS: Record<string, string> = {
  ...DRIVE_SPACE_MESSAGE_KEYS,
  drive_not_found: "drive.not_found",
  drive_load_failed: "drive.load_failed",
  rate_limited: "ipc.rate_limited",
  storage_failed: "transfer.storage_failed",
};

/** LIB-R1-3: a write failure keeps its failing step, so an `invalid_input`
 *  from the cloud upload no longer shows the 番号 hint meant for the scrape
 *  step. Missing code stays 写入中断. */
export function reason(code: string | null, step?: LibraryWriteOp["step"]) {
  if (!code) return text.interrupted;
  switch (code) {
    case "invalid_input": return step === "upload" ? text.upload_rejected : text.invalid_input;
    case "network_failed": return text.network_failed;
    case "scrape_source_unavailable":
    case "library.scrape.source_unavailable": return text.source_unavailable;
    case "cancelled": return text.cancelled;
    case "request_conflict":
      return step === "organize" ? zhCN.files.nameTakenFolder
        : step === "rename" ? zhCN.files.nameTakenFile
          : resolveMessage("library.write.failed");
    default: return resolveMessage(WRITE_ERROR_KEYS[code] ?? (code.includes(".") ? code : "library.write.failed"));
  }
}

/** COV-2: the two answers that bring no picture. */
function withoutCover(cover: ScrapeCandidate["cover"] | undefined) {
  return cover === "no_official_cover" || cover === "cover_unreachable";
}

/** LC-63: a write also adds the cover when the folder has none or 覆盖已有封面 is on.
 *  COV-2 e: 覆盖已有封面 never applies to a marked JavDB cover. */
function additions(hit: ScrapeCandidate, overwriteCover: boolean) {
  const fields = overwriteCover && !withoutCover(hit.cover) && hit.cover !== "jav_db_marked" ? new Set([...hit.fields, "cover"]) : hit.fields;
  return [
    hit.tags && text.tags(hit.tags),
    hit.actors && text.actors(hit.actors),
    hit.directors && text.directors(hit.directors),
    ...[...fields].map((field) => text.fields[field as keyof typeof text.fields]).filter(Boolean).map((name) => `+${name}`),
  ].filter(Boolean).join("，");
}

/** UI-77: such a row has nothing to choose; it shows no check box. */
export function rowFailed(row: PreviewRow) {
  return row.step ? row.step === "failed" : row.refused !== undefined || row.outcome?.kind === "failed" || row.outcome?.kind === "not_found";
}

export function ScrapeRow({ row, job }: { row: PreviewRow; job: ScrapeJob }) {
  const { work, outcome, step, detail } = row;
  const id = useId();
  const code = detail?.code || work.manualCode || work.code || null;
  const title = detail?.title || work.title || null;
  const hit = outcome?.kind === "matched" ? outcome.value : null;
  const choices = outcome?.kind === "ambiguous" ? outcome.value : null;
  const timedOut = outcome?.kind === "failed" && outcome.value === "timeout";
  const settled = Boolean(outcome);
  const pendingDetail = !settled && !detail && !row.stage;
  const refused = !step && row.refused !== undefined;
  const status = step ? text.steps[step]
    : refused ? text.writeRefused
    : !outcome ? (pendingDetail ? text.waiting : text.searching)
    : timedOut ? text.timeout
    : hit?.cover === "no_official_cover" ? text.noCover
    : hit?.cover === "cover_unreachable" ? text.coverUnreachable : text[outcome.kind];
  const selectable = job.eligible(row);
  // L18: a missing cover is a warning state, not a success match, and the badge
  // carries an icon so the meaning never rides on colour alone.
  const noCover = !step && !refused && withoutCover(hit?.cover);
  const statusKey = refused ? "failed" : noCover ? "no-cover" : step ?? outcome?.kind ?? (pendingDetail ? "waiting" : "searching");
  // LC-45 / COV-2 e: a JavDB cover shows its source in the preview before writing.
  // R5-9: only when its picture will be written, i.e. the additions name the cover.
  const writesCover = Boolean(hit && (hit.fields.includes("cover") || (job.overwrite && hit.cover === "jav_db_clean")));
  const javDbCover = !writesCover || step || refused ? "" : hit?.cover === "jav_db_clean" ? text.javDbCover
    : hit?.cover === "jav_db_marked" ? text.javDbMarked : "";
  const label = code && title ? `${code} · ${title}` : title || libraryWorkLabel(work);
  const detailLine = detail
    ? [detail.performers.filter(Boolean).join("、"), detail.releaseDate].filter(Boolean).join(" · ")
    : "";
  const stageLine = !settled && !step
    ? row.stage === "cover"
      ? (detail ? text.stage.coverMatching : text.stage.cover)
      : row.stage === "metadata" || !detail
        ? text.stage.metadata
        : text.stage.coverMatching
    : "";
  const failed = rowFailed(row);
  const why = stageLine || (refused ? row.refused ? reason(row.refused) : resolveMessage("library.write.failed") : "") || (outcome?.kind === "failed" && !timedOut && !step
    ? row.refusedBy ? text.refused(text.sources[row.refusedBy]) : reason(outcome.value) : "")
    || (noCover ? hit?.cover === "cover_unreachable" ? text.coverUnreachableWhy : text.noCoverWhy : "");
  const matchingCover = !settled && (row.stage === "cover" || Boolean(detail));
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
