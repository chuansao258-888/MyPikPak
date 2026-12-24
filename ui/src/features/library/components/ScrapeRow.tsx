import { useId } from "react";
import { Checkbox, Icon, Select } from "../../../components";
import type { LibraryWriteOp, ScrapeCandidate } from "../../../domain/library";
import { libraryWorkLabel } from "../domain/workLabel";
import { zhCN } from "../../../locales/zh-CN";
import type { PreviewRow, ScrapeJob } from "../hooks/useScrapeJob";

const text = zhCN.library.scrape;
/** LIB-R1-3: a write failure keeps its failing step, so an `invalid_input`
 *  from the cloud upload no longer shows the 番号 hint meant for the scrape
 *  step. Missing code stays 写入中断. */
export function reason(code: string | null, step?: LibraryWriteOp["step"]) {
  if (!code) return text.interrupted;
  switch (code) {
    case "invalid_input": return step === "upload" ? text.upload_rejected : text.invalid_input;
    case "quota_exceeded":
    case "drive_quota_exceeded": return text.quota_exceeded;
    case "network_failed": return text.network_failed;
    case "cancelled": return text.cancelled;
    case "request_conflict":
      return step === "organize" ? zhCN.files.nameTakenFolder
        : step === "rename" ? zhCN.files.nameTakenFile
          : code;
    default: return code;
  }
}

function additions(hit: ScrapeCandidate) {
  return [
    hit.tags && text.tags(hit.tags),
    hit.actors && text.actors(hit.actors),
    hit.directors && text.directors(hit.directors),
    ...hit.fields.map((field) => text.fields[field as keyof typeof text.fields]).filter(Boolean).map((name) => `+${name}`),
  ].filter(Boolean).join("，");
}

export function ScrapeRow({ row, job }: { row: PreviewRow; job: ScrapeJob }) {
  const { work, outcome, step } = row;
  const id = useId();
  const code = work.manualCode ?? work.code;
  const hit = outcome?.kind === "matched" ? outcome.value : null;
  const choices = outcome?.kind === "ambiguous" ? outcome.value : null;
  const timedOut = outcome?.kind === "failed" && outcome.value === "timeout";
  const status = step ? text.steps[step]
    : !outcome ? (row.stage === "cover" ? text.stage.cover : text.stage.metadata)
    : timedOut ? text.timeout
    : hit?.cover === "no_official_cover" ? text.noCover : text[outcome.kind];
  const selectable = job.eligible(row);
  // L18: a missing official cover is a warning state, not a success match, and
  // the badge carries an icon so the meaning never rides on colour alone.
  const noCover = !step && hit?.cover === "no_official_cover";
  const statusKey = noCover ? "no-cover" : step ?? outcome?.kind;
  return <li className="mp-scrape-row">
    <div className="mp-scrape-summary">
      <Checkbox checked={selectable && row.checked} disabled={!selectable || job.busy}
        label={code && work.title ? `${code} · ${work.title}` : libraryWorkLabel(work)}
        onChange={(checked) => job.check(checked, work.folderId)} />
      <span className="mp-scrape-badge" data-status={statusKey}>
        {noCover ? <Icon name="alert" size={12} /> : null}
        {status}
      </span>
    </div>
    {hit && !step && <small>{additions(hit)}</small>}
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
    {outcome?.kind === "failed" && !timedOut && <small>{reason(outcome.value)}</small>}
  </li>;
}
