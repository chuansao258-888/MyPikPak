import { useRef, useState, type CSSProperties, type RefObject } from "react";
import { Icon, IconButton } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import { PlayerVolumeControl } from "./PlayerVolumeControl";
import { formatPlayerTime, getRateLabel, getVariantLabel } from "../state/format";
import type { ExternalPlayer, PlayerMenuKind, PlayerSettingsTab, PlayerState } from "../state/types";

export interface PlayerBottomBarProps {
  playerState: PlayerState;
  controlsHidden: boolean;
  activeMenu: PlayerMenuKind;
  settingsTab: PlayerSettingsTab;
  externalPlayers: ExternalPlayer[];
  hasFullscreen: boolean;
  qualityBtnRef: RefObject<HTMLButtonElement | null>;
  rateBtnRef: RefObject<HTMLButtonElement | null>;
  subtitleBtnRef: RefObject<HTMLButtonElement | null>;
  settingsBtnRef: RefObject<HTMLButtonElement | null>;
  externalBtnRef: RefObject<HTMLButtonElement | null>;
  fullscreenBtnRef: RefObject<HTMLButtonElement | null>;
  onTogglePlayPause: () => void;
  onPrev: () => void;
  onNext: () => void;
  onSeek: (positionMs: number) => void;
  onDragChange: (dragging: boolean) => void;
  onSetVolume: (volume: number, muted: boolean) => void;
  onToggleMenu: (menu: PlayerMenuKind, tab?: PlayerSettingsTab) => void;
  onOpenExternalDialog: () => void;
  onToggleFullscreen: () => void;
  onPointerEnter: () => void;
  onPointerLeave: () => void;
}

export function PlayerBottomBar({
  playerState,
  controlsHidden,
  activeMenu,
  settingsTab,
  externalPlayers,
  hasFullscreen,
  qualityBtnRef,
  rateBtnRef,
  subtitleBtnRef,
  settingsBtnRef,
  externalBtnRef,
  fullscreenBtnRef,
  onTogglePlayPause,
  onPrev,
  onNext,
  onSeek,
  onDragChange,
  onSetVolume,
  onToggleMenu,
  onOpenExternalDialog,
  onToggleFullscreen,
  onPointerEnter,
  onPointerLeave,
}: PlayerBottomBarProps) {
  const [dragPosMs, setDragPosMs] = useState<number | null>(null);
  const draggingRef = useRef(false);

  const durationMs = Math.max(0, playerState.durationMs);
  const displayPosMs = dragPosMs ?? playerState.positionMs;
  const pct = durationMs > 0 ? Math.max(0, Math.min(100, (displayPosMs / durationMs) * 100)) : 0;
  const currentVariant = playerState.variants.find((v) => v.id === playerState.variantId);
  const hasQuality = playerState.variants.length > 0 && Boolean(currentVariant);
  const variantText = currentVariant ? getVariantLabel(currentVariant.label) : "—";
  const hasRate = playerState.rate !== null;
  const rateText = getRateLabel(playerState.rate);
  const isPlaying = playerState.phase === "playing";
  const hiddenTabIndex = controlsHidden ? -1 : undefined;

  return (
    <div
      className={`mp-player-bottom-bar${controlsHidden ? " mp-player-bottom-bar--hidden" : ""}`}
      inert={controlsHidden || undefined}
      aria-hidden={controlsHidden || undefined}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
    >
      <div className="mp-player-progress-row">
        <span className="mp-player-time-slot" data-testid="player-current-time">
          {formatPlayerTime(displayPosMs, durationMs)}
        </span>
        <input
          type="range"
          className="mp-player-progress-slider"
          aria-label={zhCN.player.seekLabel}
          min={0}
          max={durationMs}
          step={1000}
          value={Math.min(displayPosMs, durationMs)}
          aria-valuemin={0}
          aria-valuemax={durationMs}
          aria-valuenow={Math.min(displayPosMs, durationMs)}
          aria-valuetext={formatPlayerTime(displayPosMs, durationMs)}
          tabIndex={hiddenTabIndex}
          style={{ "--mp-slider-pct": `${pct}%` } as CSSProperties}
          onPointerDown={(e) => {
            draggingRef.current = true;
            onDragChange(true);
            setDragPosMs(Number(e.currentTarget.value));
          }}
          onChange={(e) => {
            const next = Number(e.currentTarget.value);
            if (draggingRef.current) {
              setDragPosMs(next);
            } else {
              onSeek(next);
            }
          }}
          onPointerUp={(e) => {
            if (!draggingRef.current) return;
            draggingRef.current = false;
            onDragChange(false);
            const target = Number(e.currentTarget.value);
            setDragPosMs(null);
            onSeek(target);
          }}
          onPointerCancel={() => {
            draggingRef.current = false;
            onDragChange(false);
            setDragPosMs(null);
          }}
        />
        <span className="mp-player-time-slot mp-player-time-slot--end" data-testid="player-duration-time">
          {formatPlayerTime(durationMs, durationMs)}
        </span>
      </div>

      <div className="mp-player-controls-row">
        <div className="mp-player-left-group">
          <div className="mp-player-transport-group">
            <IconButton appearance="overlay" label={zhCN.player.prevItem}
              className="mp-player-icon-btn mp-player-transport-btn"
              tabIndex={hiddenTabIndex}
              onClick={onPrev}
            >
              <Icon name="skip-back" size={18} />
            </IconButton>
            <IconButton appearance="overlay" label={isPlaying ? zhCN.player.pause : zhCN.player.play}
              className="mp-player-icon-btn mp-player-transport-btn mp-player-play-btn"
              tabIndex={hiddenTabIndex}
              onClick={onTogglePlayPause}
            >
              <Icon name={isPlaying ? "pause" : "play"} size={20} />
            </IconButton>
            <IconButton appearance="overlay" label={zhCN.player.nextItem}
              className="mp-player-icon-btn mp-player-transport-btn"
              tabIndex={hiddenTabIndex}
              onClick={onNext}
            >
              <Icon name="skip-forward" size={18} />
            </IconButton>
          </div>
          <PlayerVolumeControl
            volume={playerState.volume}
            muted={playerState.muted}
            tabIndex={hiddenTabIndex}
            onSetVolume={onSetVolume}
            onDragChange={onDragChange}
          />
        </div>

        <div className="mp-player-right-group">
          <button
            ref={qualityBtnRef}
            type="button"
            className="mp-player-text-btn mp-player-quality-btn"
            aria-label={`${zhCN.player.qualityButtonLabel} ${variantText}`}
            aria-haspopup="menu"
            aria-expanded={activeMenu === "quality"}
            disabled={!hasQuality}
            tabIndex={hiddenTabIndex}
            onClick={() => onToggleMenu(activeMenu === "quality" ? null : "quality")}
          >
            {variantText}
          </button>
          <button
            ref={rateBtnRef}
            type="button"
            className="mp-player-text-btn mp-player-rate-btn"
            aria-label={`${zhCN.player.rateButtonLabel} ${rateText}`}
            aria-haspopup="menu"
            aria-expanded={activeMenu === "rate"}
            disabled={!hasRate}
            tabIndex={hiddenTabIndex}
            onClick={() => onToggleMenu(activeMenu === "rate" ? null : "rate")}
          >
            {rateText}
          </button>
          <IconButton appearance="overlay" label={zhCN.player.subtitleButtonLabel}
            className="mp-player-icon-btn mp-player-subtitle-btn"
            aria-haspopup="dialog"
            aria-expanded={activeMenu === "settings" && settingsTab === "subtitle"}
            tabIndex={hiddenTabIndex}
            onClick={(event) => {
              subtitleBtnRef.current = event.currentTarget;
              onToggleMenu(
                activeMenu === "settings" && settingsTab === "subtitle" ? null : "settings",
                "subtitle",
              );
            }}
          >
            <Icon name="captions" size={18} />
          </IconButton>
          <IconButton appearance="overlay" label={zhCN.player.settingsButtonLabel}
            className="mp-player-icon-btn mp-player-settings-btn"
            aria-haspopup="dialog"
            aria-expanded={activeMenu === "settings" && settingsTab === "sound"}
            tabIndex={hiddenTabIndex}
            onClick={(event) => {
              settingsBtnRef.current = event.currentTarget;
              onToggleMenu(
                activeMenu === "settings" && settingsTab === "sound" ? null : "settings",
                "sound",
              );
            }}
          >
            <Icon name="settings" size={18} />
          </IconButton>
          {externalPlayers.length > 0 ? (
            <IconButton appearance="overlay" label={zhCN.player.externalPlayerButton}
              className="mp-player-icon-btn mp-player-external-btn"
              aria-haspopup="dialog"
              tabIndex={hiddenTabIndex}
              onClick={(event) => { externalBtnRef.current = event.currentTarget; onOpenExternalDialog(); }}
            >
              <Icon name="external-link" size={18} />
            </IconButton>
          ) : null}
          {hasFullscreen ? (
            <IconButton appearance="overlay" label={playerState.fullscreen ? zhCN.player.exitFullscreen : zhCN.player.enterFullscreen}
              className="mp-player-icon-btn mp-player-fullscreen-btn"
              aria-pressed={Boolean(playerState.fullscreen)}
              tabIndex={hiddenTabIndex}
              onClick={(event) => { fullscreenBtnRef.current = event.currentTarget; onToggleFullscreen(); }}
            >
              <Icon name={playerState.fullscreen ? "minimize" : "maximize"} size={18} />
            </IconButton>
          ) : null}
        </div>
      </div>
    </div>
  );
}
