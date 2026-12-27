import { DriveMenu } from "../../../components/DriveMenu";
import { MenuItem } from "../../../components/MenuItem";
import { Truncate } from "../../../components/Truncate";
import { formatDetailTime } from "../../../domain/format";
import type { ScrapeCandidate } from "../../../domain/library";
import { zhCN } from "../../../locales/zh-CN";

// reuse-ignore: joins the facts of a found work; the date comes from formatDetailTime.
export function candidateFacts(candidate: ScrapeCandidate): string {
  const timestamp = Date.parse(candidate.releaseDate);
  const date = candidate.releaseDate && Number.isFinite(timestamp)
    ? formatDetailTime(timestamp, { dateOnly: true, utc: true }) : candidate.releaseDate;
  return [candidate.maker, date, candidate.runtimeMin === null ? "" : zhCN.library.metadata.minutes(candidate.runtimeMin),
    candidate.performers.filter(Boolean).join("、")].filter(Boolean).join(" · ");
}

// reuse-ignore: a DriveMenu whose items have a line of facts; SortMenu holds choices of an order.
export function CandidateMenu({ anchor, placement = "bottom-end", candidates, onChoose, onClose }: {
  anchor: HTMLElement;
  placement?: "bottom-start" | "bottom-end";
  candidates: ScrapeCandidate[];
  onChoose: (candidate: ScrapeCandidate) => void;
  onClose: (restore: boolean) => void;
}) {
  return <DriveMenu className="mp-candidate-menu" label={zhCN.library.scrape.chooseWork} anchor={anchor} placement={placement} onClose={onClose}>
    {candidates.map((candidate) => {
      const title = candidate.title || candidate.candidateId;
      const facts = candidateFacts(candidate);
      return <MenuItem key={candidate.candidateId} aria-label={[title, facts].filter(Boolean).join(" · ")} onClick={() => onChoose(candidate)}>
        <span className="mp-candidate-content">
          <Truncate lines={2} text={title} />
          {facts && <Truncate lines={2} className="mp-candidate-facts" text={facts} />}
        </span>
      </MenuItem>;
    })}
  </DriveMenu>;
}
