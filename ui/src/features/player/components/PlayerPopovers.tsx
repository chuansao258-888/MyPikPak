import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type RefObject } from "react";
import { Button, Icon, Radio, Select, Slider, Toggle } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";
import type { ServerSubtitleView } from "../hooks/useServerSubtitles";
import { ServerSubtitleSection } from "./ServerSubtitleSection";
import { SubtitleCandidateGroups } from "./SubtitleCandidateGroups";
import type { useSubtitleCandidates } from "../hooks/useSubtitleCandidates";
import { getRateLabel, getVariantLabel, PLAYBACK_RATES_DESC } from "../state/format";
import type {
  PlaybackRate,
  PlayerMenuKind,
  PlayerSettingsTab,
  PlayerState,
  SubtitleStyle,
} from "../state/types";

export interface PlayerPopoversProps {
  activeMenu: PlayerMenuKind;
  settingsTab: PlayerSettingsTab;
  playerState: PlayerState;
  subtitleStyleSupported: boolean;
  subtitleStyle: SubtitleStyle;
  qualityBtnRef: RefObject<HTMLButtonElement | null>;
  rateBtnRef: RefObject<HTMLButtonElement | null>;
  subtitleBtnRef: RefObject<HTMLButtonElement | null>;
  settingsBtnRef: RefObject<HTMLButtonElement | null>;
  onCloseMenu: () => void;
  onChangeTab: (tab: PlayerSettingsTab) => void;
  onSwitchVariant: (variantId: string) => void;
  onSetRate: (rate: PlaybackRate) => void;
  onSelectTrack: (kind: "audio" | "subtitle", trackId: string | null) => void;
  onPickSubtitle: () => void;
  serverSubtitles: ServerSubtitleView;
  subtitleCandidates: ReturnType<typeof useSubtitleCandidates>;
  onSelectServerSubtitle: (matchId: string) => void;
  onRetryServerSubtitles: () => void;
  onSetVolume: (volume: number, muted: boolean) => void;
  onUpdateSubtitleStyle: (style: SubtitleStyle) => void;
}

export function PlayerPopovers({
  activeMenu,
  settingsTab,
  playerState,
  subtitleStyleSupported,
  subtitleStyle,
  qualityBtnRef,
  rateBtnRef,
  subtitleBtnRef,
  settingsBtnRef,
  onCloseMenu,
  onChangeTab,
  onSwitchVariant,
  onSetRate,
  onSelectTrack,
  onPickSubtitle,
  serverSubtitles,
  subtitleCandidates,
  onSelectServerSubtitle,
  onRetryServerSubtitles,
  onSetVolume,
  onUpdateSubtitleStyle,
}: PlayerPopoversProps) {
  const popoverRef = useRef<HTMLDivElement>(null);
  const [anchorPos, setAnchorPos] = useState<{ left: number; bottom: number } | null>(null);

  const getTriggerElement = (): HTMLButtonElement | null => {
    if (activeMenu === "quality") return qualityBtnRef.current;
    if (activeMenu === "rate") return rateBtnRef.current;
    if (activeMenu === "settings") {
      return settingsTab === "subtitle"
        ? (subtitleBtnRef.current ?? settingsBtnRef.current)
        : (settingsBtnRef.current ?? subtitleBtnRef.current);
    }
    return null;
  };

  useLayoutEffect(() => {
    if (!activeMenu) {
      setAnchorPos(null);
      return;
    }
    const trigger = getTriggerElement();
    const pop = popoverRef.current;
    if (!trigger || !pop) return;
    const tRect = trigger.getBoundingClientRect();
    const pRect = pop.getBoundingClientRect();
    const popWidth = pRect.width || (activeMenu === "settings" ? 300 : 180);
    const vw = window.innerWidth || document.documentElement.clientWidth;
    const vh = window.innerHeight || document.documentElement.clientHeight;
    const centeredLeft = tRect.left + tRect.width / 2 - popWidth / 2;
    const clampedLeft = Math.max(8, Math.min(centeredLeft, vw - popWidth - 8));
    const bottom = Math.max(8, vh - tRect.top + 8);
    setAnchorPos({ left: Math.round(clampedLeft), bottom: Math.round(bottom) });
  }, [activeMenu, settingsTab]);

  useEffect(() => {
    if (!activeMenu) return;
    const firstFocusable = popoverRef.current?.querySelector<HTMLElement>(
      'button:not([disabled]), [role="menuitemradio"]:not([disabled]), input:not([disabled])',
    );
    firstFocusable?.focus();

    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (
        popoverRef.current?.contains(target) ||
        qualityBtnRef.current?.contains(target) ||
        rateBtnRef.current?.contains(target) ||
        subtitleBtnRef.current?.contains(target) ||
        settingsBtnRef.current?.contains(target)
      ) {
        return;
      }
      if (target instanceof Element && target.closest('[role="listbox"]')) {
        return;
      }
      onCloseMenu();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        const trigger = getTriggerElement();
        onCloseMenu();
        trigger?.focus();
      }
    };

    document.addEventListener("pointerdown", handlePointerDown, true);
    document.addEventListener("keydown", handleKeyDown, true);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown, true);
      document.removeEventListener("keydown", handleKeyDown, true);
    };
  }, [activeMenu, settingsTab, onCloseMenu, qualityBtnRef, rateBtnRef, subtitleBtnRef, settingsBtnRef]);

  if (!activeMenu) return null;

  const anchorStyle: CSSProperties | undefined = anchorPos
    ? { left: `${anchorPos.left}px`, bottom: `${anchorPos.bottom}px`, right: "auto" }
    : undefined;

  if (activeMenu === "quality") {
    return (
      <div
        ref={popoverRef}
        role="menu"
        aria-label={zhCN.player.qualityTitle}
        className="mp-player-popover mp-player-popover--quality"
        style={anchorStyle}
      >
        <div className="mp-player-popover-title">{zhCN.player.qualityTitle}</div>
        {playerState.variants.map((variant) => {
          const checked = variant.id === playerState.variantId;
          return (
            <button
              key={variant.id}
              type="button"
              role="menuitemradio"
              aria-checked={checked}
              aria-disabled={!variant.selectable || undefined}
              disabled={!variant.selectable}
              className={`mp-player-menu-item${checked ? " mp-player-menu-item--active" : ""}`}
              onClick={() => {
                if (!variant.selectable) return;
                onSwitchVariant(variant.id);
                const trigger = qualityBtnRef.current;
                onCloseMenu();
                trigger?.focus();
              }}
            >
              <span className="mp-player-menu-check" aria-hidden="true">
                {checked ? <Icon name="check" size={14} /> : null}
              </span>
              <span>{getVariantLabel(variant.label)}</span>
            </button>
          );
        })}
      </div>
    );
  }

  if (activeMenu === "rate") {
    return (
      <div
        ref={popoverRef}
        role="menu"
        aria-label={zhCN.player.rateTitle}
        className="mp-player-popover mp-player-popover--rate"
        style={anchorStyle}
      >
        <div className="mp-player-popover-title">{zhCN.player.rateTitle}</div>
        {PLAYBACK_RATES_DESC.map((rate) => {
          const checked = rate === playerState.rate;
          return (
            <button
              key={rate}
              type="button"
              role="menuitemradio"
              aria-checked={checked}
              className={`mp-player-menu-item${checked ? " mp-player-menu-item--active" : ""}`}
              onClick={() => {
                onSetRate(rate);
                const trigger = rateBtnRef.current;
                onCloseMenu();
                trigger?.focus();
              }}
            >
              <span className="mp-player-menu-check" aria-hidden="true">
                {checked ? <Icon name="check" size={14} /> : null}
              </span>
              <span>{getRateLabel(rate)}</span>
            </button>
          );
        })}
      </div>
    );
  }

  const subtitleTracks = playerState.tracks.filter((t) => t.kind === "subtitle");
  const audioTracks = playerState.tracks.filter((t) => t.kind === "audio");
  const hasVolume = playerState.volume !== null;

  return (
    <div
      ref={popoverRef}
      role="dialog"
      aria-label={zhCN.player.settingsTitle}
      className="mp-player-popover mp-player-popover--settings"
      style={anchorStyle}
    >
      <div className="mp-player-tabs" role="tablist" aria-label={zhCN.player.settingsTitle}>
        <button
          type="button"
          role="tab"
          aria-selected={settingsTab === "subtitle"}
          className={`mp-player-tab${settingsTab === "subtitle" ? " mp-player-tab--active" : ""}`}
          onClick={() => onChangeTab("subtitle")}
        >
          {zhCN.player.tabSubtitle}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={settingsTab === "sound"}
          className={`mp-player-tab${settingsTab === "sound" ? " mp-player-tab--active" : ""}`}
          onClick={() => onChangeTab("sound")}
        >
          {zhCN.player.tabSound}
        </button>
      </div>

      {settingsTab === "subtitle" ? (
        <div role="tabpanel" aria-label={zhCN.player.tabSubtitle} className="mp-player-tabpanel">
          {subtitleCandidates.view ? (
            <SubtitleCandidateGroups
              data={subtitleCandidates.view}
              failedSelection={subtitleCandidates.failedSelection}
              onSelect={(id) => void subtitleCandidates.select(id)}
              onPickSubtitle={onPickSubtitle}
              onRetryServerSubtitles={onRetryServerSubtitles}
            />
          ) : <>
          <div className="mp-player-section-label">{zhCN.player.subtitleSelectLabel}</div>
          <div className="mp-player-radio-group" role="radiogroup" aria-label={zhCN.player.subtitleSelectLabel}>
            <Radio
              name="player-subtitle-track"
              label={zhCN.player.subtitleNone}
              checked={!playerState.subtitleTrackId}
              onChange={() => onSelectTrack("subtitle", null)}
            />
            {subtitleTracks.map((track) => (
              <Radio
                key={track.trackId}
                name="player-subtitle-track"
                label={track.label}
                checked={playerState.subtitleTrackId === track.trackId}
                onChange={() => onSelectTrack("subtitle", track.trackId)}
              />
            ))}
          </div>
          <ServerSubtitleSection
            view={serverSubtitles}
            onSelect={onSelectServerSubtitle}
            onRetry={onRetryServerSubtitles}
          />
          <div className="mp-player-subtitle-actions">
            <Button variant="secondary" size="sm" onClick={onPickSubtitle}>
              {zhCN.player.subtitlePickLocal}
            </Button>
          </div>
          </>}
          {subtitleStyleSupported ? (
            <div className="mp-player-subtitle-style">
              <label htmlFor="mp-sub-pos" className="mp-player-field-label">
                {zhCN.player.subtitlePositionLabel}
              </label>
              <Select
                id="mp-sub-pos"
                value={subtitleStyle.position}
                onChange={(val) =>
                  onUpdateSubtitleStyle({ ...subtitleStyle, position: val as SubtitleStyle["position"] })
                }
              >
                <option value="bottom">底部</option>
                <option value="top">顶部</option>
              </Select>
              <label htmlFor="mp-sub-size" className="mp-player-field-label">
                {zhCN.player.subtitleSizeLabel}
              </label>
              <Select
                id="mp-sub-size"
                value={subtitleStyle.size}
                onChange={(val) =>
                  onUpdateSubtitleStyle({ ...subtitleStyle, size: val as SubtitleStyle["size"] })
                }
              >
                <option value="small">小</option>
                <option value="medium">中</option>
                <option value="large">大</option>
              </Select>
              <div className="mp-player-field-row">
                <span className="mp-player-field-label">{zhCN.player.subtitleTimingLabel}</span>
                <span>{`${subtitleStyle.timingOffsetMs / 1000}s`}</span>
              </div>
            </div>
          ) : null}
        </div>
      ) : (
        <div role="tabpanel" aria-label={zhCN.player.tabSound} className="mp-player-tabpanel">
          <div className="mp-player-field-row">
            <span id="mp-player-vol-label" className="mp-player-field-label">
              {zhCN.player.volumeLabel}
            </span>
            <span className="mp-player-field-value">
              {hasVolume ? `${playerState.volume}%` : "—"}
            </span>
          </div>
          <Slider
            className="mp-player-volume-slider"
            labelledBy="mp-player-vol-label"
            min={0}
            max={100}
            step={1}
            disabled={!hasVolume}
            value={hasVolume ? (playerState.muted ? 0 : playerState.volume!) : 0}
            valueText={hasVolume ? `${playerState.muted ? 0 : playerState.volume}%` : "—"}
            onChange={(val) => onSetVolume(val, false)}
            onCommit={(val) => onSetVolume(val, false)}
          />
          <div className="mp-player-field-row">
            <span id="mp-player-mute-label" className="mp-player-field-label">
              {zhCN.player.mute}
            </span>
            <Toggle
              labelledBy="mp-player-mute-label"
              disabled={!hasVolume}
              checked={playerState.muted}
              onChange={(muted) => onSetVolume(playerState.volume ?? 0, muted)}
            />
          </div>
          {audioTracks.length >= 2 ? (
            <div className="mp-player-audio-tracks">
              <div className="mp-player-section-label">{zhCN.player.audioTracksLabel}</div>
              <div className="mp-player-radio-group" role="radiogroup" aria-label={zhCN.player.audioTracksLabel}>
                {audioTracks.map((track) => (
                  <Radio
                    key={track.trackId}
                    name="player-audio-track"
                    label={track.label}
                    checked={playerState.audioTrackId === track.trackId}
                    onChange={() => onSelectTrack("audio", track.trackId)}
                  />
                ))}
              </div>
            </div>
          ) : null}
        </div>
      )}
    </div>
  );
}
