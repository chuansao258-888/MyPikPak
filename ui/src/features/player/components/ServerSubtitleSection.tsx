import { ActionButton, Button } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { InlineNotice } from "../../../components/InlineNotice";
import { zhCN } from "../../../locales/zh-CN";
import type { ServerSubtitleView } from "../hooks/useServerSubtitles";

export interface ServerSubtitleSectionProps {
  view: ServerSubtitleView;
  onSelect: (matchId: string) => void;
  onRetry: () => void;
}

export function ServerSubtitleSection({ view, onSelect, onRetry }: ServerSubtitleSectionProps) {
  if (view.status === "hidden") return null;
  return (
    <section className="mp-player-server-subtitles" aria-label={zhCN.player.serverSubtitleLabel}>
      <div className="mp-player-section-label">{zhCN.player.serverSubtitleLabel}</div>
      {view.status === "loading" ? (
        <p className="mp-player-server-subtitle-note" role="status">
          {zhCN.player.serverSubtitleLoading}
        </p>
      ) : null}
      {view.status === "error" ? (
        <div className="mp-player-field-row">
          <InlineNotice size="sm" className="mp-player-server-subtitle-error" tone="error" message={zhCN.player.serverSubtitleFailed} />
          <Button variant="secondary" size="sm" onClick={onRetry}>
            {zhCN.player.serverSubtitleRetry}
          </Button>
        </div>
      ) : null}
      {view.status === "ready" && view.matches.length === 0 ? (
        <p className="mp-player-server-subtitle-note" role="status">
          {zhCN.player.serverSubtitleEmpty}
        </p>
      ) : null}
      {view.status === "ready" && view.matches.length > 0 ? (
        <ul className="mp-player-server-subtitle-list">
          {view.matches.map((match) => (
            <li key={match.matchId}>
              <ActionButton intent="row"
                className="mp-player-menu-item"
                disabled={view.loadingMatchId !== null}
                aria-busy={view.loadingMatchId === match.matchId || undefined}
                onClick={() => onSelect(match.matchId)}
              >
                <Truncate text={match.name} className="mp-player-server-subtitle-name" />
                <span className="mp-player-server-subtitle-ext">{match.ext}</span>
              </ActionButton>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
