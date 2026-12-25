import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { Button, Dialog, Icon, NoticeCard, Radio } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { formatPlayerTime } from "../state/format";
import type { ExternalPlayer, PlayerState } from "../state/types";

export const RESUME_NOTICE_TIMEOUT_MS = 8000;

export interface PlayerOverlaysProps {
  playerState: PlayerState;
  recoveredNotice: boolean;
  actionNotice: string | null;
  boundary: "first" | "last" | null;
  qualityFallbackOpen: boolean;
  subtitleFailedOpen: boolean;
  externalDialogOpen: boolean;
  externalPlayers: ExternalPlayer[];
  externalBtnRef: RefObject<HTMLButtonElement | null>;
  onRestartFromBeginning: () => void;
  onDismissResumeNotice: () => void;
  onRefreshStream: () => void;
  onReconnectStream: () => void;
  onDismissQualityFallback: () => void;
  onDismissSubtitleFailed: () => void;
  onDismissBoundary: () => void;
  onStepPrev: () => void;
  onStepNext: () => void;
  onCloseExternalDialog: () => void;
  onConfirmExternalPlayer: (playerId: string) => void;
}

export function PlayerOverlays({
  playerState,
  recoveredNotice,
  actionNotice,
  boundary,
  qualityFallbackOpen,
  subtitleFailedOpen,
  externalDialogOpen,
  externalPlayers,
  externalBtnRef,
  onRestartFromBeginning,
  onDismissResumeNotice,
  onRefreshStream,
  onReconnectStream,
  onDismissQualityFallback,
  onDismissSubtitleFailed,
  onDismissBoundary,
  onStepPrev,
  onStepNext,
  onCloseExternalDialog,
  onConfirmExternalPlayer,
}: PlayerOverlaysProps) {
  const resumeFromMs = playerState.resumeFromMs ?? 0;
  const showResumeNotice = resumeFromMs > 0;
  const [resumePaused, setResumePaused] = useState(false);
  const resumeTimerRef = useRef<number | null>(null);
  const [selectedExternalId, setSelectedExternalId] = useState<string>("");

  useEffect(() => {
    if (externalDialogOpen && externalPlayers.length > 0) {
      setSelectedExternalId(externalPlayers[0]!.id);
    }
  }, [externalDialogOpen, externalPlayers]);

  const clearResumeTimer = useCallback(() => {
    if (resumeTimerRef.current !== null) {
      window.clearTimeout(resumeTimerRef.current);
      resumeTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    clearResumeTimer();
    if (!showResumeNotice || resumePaused) return;
    resumeTimerRef.current = window.setTimeout(() => {
      resumeTimerRef.current = null;
      onDismissResumeNotice();
    }, RESUME_NOTICE_TIMEOUT_MS);
    return clearResumeTimer;
  }, [showResumeNotice, resumePaused, clearResumeTimer, onDismissResumeNotice]);

  return (
    <>
      {recoveredNotice ? (
        <div className="mp-viewer-recovered-pill" role="status">
          <Icon name="check" size={16} />
          <span>{zhCN.player.recoveredText}</span>
        </div>
      ) : null}

      {actionNotice ? (
        <div className="mp-viewer-recovered-pill" role="status">
          <span>{actionNotice}</span>
        </div>
      ) : null}

      {showResumeNotice ? (
        <div
          className="mp-player-resume-pill"
          role="status"
          onMouseEnter={() => setResumePaused(true)}
          onMouseLeave={() => setResumePaused(false)}
          onFocus={() => setResumePaused(true)}
          onBlur={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
              setResumePaused(false);
            }
          }}
        >
          <span>{zhCN.player.resumeNotice(formatPlayerTime(resumeFromMs, playerState.durationMs))}</span>
          <Button variant="primary" size="sm" onClick={onRestartFromBeginning}>
            {zhCN.player.restartFromBeginning}
          </Button>
        </div>
      ) : null}

      {playerState.phase === "reconnecting" ? (
        <div className="mp-player-failure-card mp-player-failure-card--compact" role="status">
          <p className="mp-player-failure-desc">{zhCN.player.reconnectingText}</p>
        </div>
      ) : null}

      {playerState.phase === "failed" && !qualityFallbackOpen && !subtitleFailedOpen ? (
        <NoticeCard
          className="mp-player-failure-card"
          tone="error"
          message={(
            <>
              <h2 className="mp-player-failure-title">
                {playerState.failureKind === "link_expired"
                  ? zhCN.player.linkExpiredTitle
                  : playerState.failureKind === "network_failed"
                    ? zhCN.player.networkFailedTitle
                    : zhCN.viewer.loadFailedTitle}
              </h2>
              <p className="mp-player-failure-desc">
                {playerState.failureKind === "link_expired"
                  ? zhCN.player.linkExpiredDesc
                  : playerState.failureKind === "network_failed"
                    ? zhCN.player.networkFailedDesc
                    : zhCN.viewer.loadFailedDesc}
              </p>
            </>
          )}
          action={(
            <div className="mp-player-failure-actions">
              {playerState.failureKind === "network_failed" ? (
                <Button variant="primary" onClick={onReconnectStream}>
                  {zhCN.player.networkFailedRetry}
                </Button>
              ) : (
                <Button variant="primary" onClick={onRefreshStream}>
                  {zhCN.player.linkExpiredRetry}
                </Button>
              )}
            </div>
          )}
        />
      ) : null}

      {qualityFallbackOpen ? (
        <NoticeCard
          className="mp-player-failure-card"
          tone="error"
          message={(
            <>
              <h2 className="mp-player-failure-title">{zhCN.player.qualityFallbackTitle}</h2>
              <p className="mp-player-failure-desc">{zhCN.player.qualityFallbackDesc}</p>
            </>
          )}
          action={(
            <div className="mp-player-failure-actions">
              <Button variant="primary" onClick={onDismissQualityFallback}>
                {zhCN.player.qualityFallbackConfirm}
              </Button>
            </div>
          )}
        />
      ) : null}

      {subtitleFailedOpen ? (
        <NoticeCard
          className="mp-player-failure-card"
          tone="error"
          message={(
            <>
              <h2 className="mp-player-failure-title">{zhCN.player.subtitleFailedTitle}</h2>
              <p className="mp-player-failure-desc">{zhCN.player.subtitleFailedDesc}</p>
            </>
          )}
          action={(
            <div className="mp-player-failure-actions">
              <Button variant="primary" onClick={onDismissSubtitleFailed}>
                {zhCN.player.subtitleFailedConfirm}
              </Button>
            </div>
          )}
        />
      ) : null}

      {boundary ? (
        <div className="mp-player-failure-card" role="status">
          <h2 className="mp-player-failure-title">
            {boundary === "first" ? zhCN.viewer.boundaryFirstTitle : zhCN.viewer.boundaryLastTitle}
          </h2>
          <p className="mp-player-failure-desc">{zhCN.viewer.boundaryDesc}</p>
          <div className="mp-player-failure-actions">
            <Button variant="primary" onClick={onDismissBoundary}>
              {zhCN.viewer.backToCurrent}
            </Button>
            <Button variant="secondary" onClick={boundary === "first" ? onStepNext : onStepPrev}>
              {boundary === "first" ? zhCN.viewer.nextItem : zhCN.viewer.prevItem}
            </Button>
          </div>
        </div>
      ) : null}

      <Dialog
        open={externalDialogOpen}
        labelledBy="mp-player-external-title"
        className="mp-player-external-dialog"
        originElement={externalBtnRef.current}
        onClose={onCloseExternalDialog}
      >
        <div className="mp-dialog-header">
          <h2 id="mp-player-external-title">{zhCN.player.externalDialogTitle}</h2>
          <p className="mp-dialog-desc">{zhCN.player.externalDialogDesc}</p>
        </div>
        <div className="mp-dialog-body">
          <div className="mp-player-radio-group" role="radiogroup" aria-label={zhCN.player.externalDialogTitle}>
            {externalPlayers.map((ep) => (
              <Radio
                key={ep.id}
                name="external-player-choice"
                label={ep.name}
                checked={selectedExternalId === ep.id}
                onChange={() => setSelectedExternalId(ep.id)}
              />
            ))}
          </div>
        </div>
        <div className="mp-dialog-footer">
          <Button variant="secondary" onClick={onCloseExternalDialog}>
            {zhCN.player.externalDialogCancel}
          </Button>
          <Button
            data-dialog-confirm
            variant="primary"
            disabled={!selectedExternalId}
            onClick={() => {
              if (!selectedExternalId) return;
              onConfirmExternalPlayer(selectedExternalId);
              onCloseExternalDialog();
            }}
          >
            {zhCN.player.externalDialogConfirm}
          </Button>
        </div>
      </Dialog>
    </>
  );
}
