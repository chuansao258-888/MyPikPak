import { Button, Radio } from "../../../components";
import { targetLanguageName } from "../subtitleAi/languages";
import { zhCN } from "../../../locales/zh-CN";
import type { SubtitleCandidates } from "../state/types";

const labels = zhCN.player.subtitleSourceLabels;

interface Props {
  data: SubtitleCandidates;
  failedSelection: { id: string | null } | null;
  onSelect: (id: string | null) => void;
  onPickSubtitle: () => void;
  onRetryServerSubtitles: () => void;
}

export function SubtitleCandidateGroups({
  data, failedSelection, onSelect, onPickSubtitle, onRetryServerSubtitles,
}: Props) {
  const off = !data.groups.some(({ items }) => items.some(({ selected }) => selected));
  return (
    <>
      <div className="mp-player-radio-group" role="radiogroup" aria-label={zhCN.player.subtitleSelectLabel}>
        <Radio name="player-subtitle-track" label={zhCN.player.subtitleOff} checked={off} onChange={() => onSelect(null)} />
        {failedSelection && failedSelection.id === null ? <p role="status">{zhCN.player.subtitleFailedTitle}</p> : null}
        {data.groups.map(({ source, items }) => {
          if (items.length === 0 && source !== "server" && source !== "local") return null;
          return (
          <div key={source} role="group" className="mp-player-subtitle-group" aria-label={labels[source]}>
            <div className="mp-player-section-label">{labels[source]}</div>
            {items.map((item) => (
              <div key={item.candidateId}>
                <Radio
                  name="player-subtitle-track"
                  label={source === "ai" && item.lang ? zhCN.player.subtitleAi.candidate(targetLanguageName(item.lang)) : item.label}
                  checked={item.selected}
                  disabled={Boolean(item.notice)}
                  onChange={() => onSelect(item.candidateId)}
                />
                {item.notice || failedSelection?.id === item.candidateId ? (
                  <p role="status" className="mp-player-subtitle-notice">{item.notice ?? zhCN.player.subtitleFailedTitle}</p>
                ) : null}
              </div>
            ))}
            {source === "server" ? (
              <Button variant="secondary" size="sm" onClick={onRetryServerSubtitles}>{zhCN.player.refreshServerSubtitles}</Button>
            ) : null}
            {source === "local" ? (
              <Button variant="secondary" size="sm" onClick={onPickSubtitle}>
                {zhCN.player.subtitlePickLocal}
              </Button>
            ) : null}
          </div>
          );
        })}
      </div>
    </>
  );
}
