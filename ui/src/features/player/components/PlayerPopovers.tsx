import { useEffect, useMemo, useRef, type RefObject } from "react";
import { Button, Icon, MenuItem, Radio, SegmentedControl, Select, Slider, TabButton, Toggle, useDismissOnOutsideClick } from "../../../components";
import { useFloatingPlacement } from "../../../components/floating";
import { zhCN } from "../../../locales/zh-CN";
import type { ServerSubtitleView } from "../hooks/useServerSubtitles";
import { ServerSubtitleSection } from "./ServerSubtitleSection";
import { SubtitleCandidateGroups } from "./SubtitleCandidateGroups";
import { SubtitleAiPanel, type SubtitleAiController } from "../subtitleAi";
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
  subtitleAi: SubtitleAiController;
  shared: boolean;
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
  subtitleAi,
  shared,
  onSelectServerSubtitle,
  onRetryServerSubtitles,
  onSetVolume,
  onUpdateSubtitleStyle,
}: PlayerPopoversProps) {
  const popoverRef = useRef<HTMLDivElement>(null);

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

  const triggerElement = getTriggerElement();
  const anchor = useMemo(() => triggerElement ? {
    getBoundingClientRect: () => {
      const rect = triggerElement.getBoundingClientRect();
      const barRect = triggerElement.closest(".mp-player-bottom-bar")?.getBoundingClientRect();
      const top = barRect ? barRect.top : rect.top;
      const width = popoverRef.current?.offsetWidth ?? 0;
      const centeredLeft = rect.left + rect.width / 2 - width / 2;
      return { left: centeredLeft, right: centeredLeft + width, top, bottom: top, width, height: 0 };
    },
  } : null, [triggerElement]);
  const floating = useFloatingPlacement({
    anchor,
    floatingRef: popoverRef,
    placement: "top-start",
    offset: 8,
    margin: 8,
    open: Boolean(activeMenu),
  });

  useEffect(() => {
    if (!activeMenu) return;
    const firstFocusable = popoverRef.current?.querySelector<HTMLElement>(
      'button:not([disabled]), [role="menuitemradio"]:not([disabled]), input:not([disabled])',
    );
    firstFocusable?.focus();
  }, [activeMenu, settingsTab]);

  useDismissOnOutsideClick({
    open: Boolean(activeMenu),
    refs: [popoverRef, qualityBtnRef, rateBtnRef, subtitleBtnRef, settingsBtnRef],
    onDismiss: onCloseMenu,
    capture: true,
    isDismissIgnored: (target) =>
      target instanceof Element && target.closest('[role="listbox"]') !== null,
    onEscape: (event) => {
      event.preventDefault();
      event.stopPropagation();
      const trigger = getTriggerElement();
      onCloseMenu();
      trigger?.focus();
    },
  });

  if (!activeMenu) return null;

  if (activeMenu === "quality") {
    return (
      <div
        ref={popoverRef}
        role="menu"
        aria-label={zhCN.player.qualityTitle}
        className="mp-player-popover mp-player-popover--quality"
        style={floating.style}
      >
        <div className="mp-player-popover-title">{zhCN.player.qualityTitle}</div>
        {playerState.variants.map((variant) => {
          const checked = variant.id === playerState.variantId;
          return (
            <MenuItem
              key={variant.id}
              role="menuitemradio"
              checked={checked}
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
            </MenuItem>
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
        style={floating.style}
      >
        <div className="mp-player-popover-title">{zhCN.player.rateTitle}</div>
        {PLAYBACK_RATES_DESC.map((rate) => {
          const checked = rate === playerState.rate;
          return (
            <MenuItem
              key={rate}
              role="menuitemradio"
              checked={checked}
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
            </MenuItem>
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
      style={floating.style}
    >
      <div className="mp-player-tabs" role="tablist" aria-label={zhCN.player.settingsTitle}>
        <TabButton
          selected={settingsTab === "subtitle"}
          className={`mp-player-tab${settingsTab === "subtitle" ? " mp-player-tab--active" : ""}`}
          onClick={() => onChangeTab("subtitle")}
        >
          {zhCN.player.tabSubtitle}
        </TabButton>
        <TabButton
          selected={settingsTab === "sound"}
          className={`mp-player-tab${settingsTab === "sound" ? " mp-player-tab--active" : ""}`}
          onClick={() => onChangeTab("sound")}
        >
          {zhCN.player.tabSound}
        </TabButton>
      </div>

      {settingsTab === "subtitle" ? (
        <div role="tabpanel" aria-label={zhCN.player.tabSubtitle} className="mp-player-tabpanel">
          {subtitleAi.available ? (
            <SegmentedControl
              size="sm"
              className="mp-player-subtitle-switch"
              ariaLabel={zhCN.player.subtitleAi.switchLabel}
              value={subtitleAi.view}
              onChange={subtitleAi.setView}
              options={[
                { value: "choose", label: zhCN.player.subtitleAi.choose },
                { value: "translate", label: zhCN.player.subtitleAi.translate },
              ]}
            />
          ) : null}
          {subtitleAi.view === "translate" ? (
            <SubtitleAiPanel ai={subtitleAi} durationMs={playerState.durationMs} shared={shared} />
          ) : <>
          <div className="mp-player-subtitle-list">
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
          </div>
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
                <option value="bottom">{zhCN.player.subtitlePositionLabels.bottom}</option>
                <option value="top">{zhCN.player.subtitlePositionLabels.top}</option>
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
                <option value="small">{zhCN.player.subtitleSizeLabels.small}</option>
                <option value="medium">{zhCN.player.subtitleSizeLabels.medium}</option>
                <option value="large">{zhCN.player.subtitleSizeLabels.large}</option>
              </Select>
              <div className="mp-player-field-row">
                <span className="mp-player-field-label">{zhCN.player.subtitleTimingLabel}</span>
                <span>{`${subtitleStyle.timingOffsetMs / 1000}s`}</span>
              </div>
            </div>
          ) : null}
          </>}
        </div>
      ) : (
        <div role="tabpanel" aria-label={zhCN.player.tabSound} className="mp-player-tabpanel">
          <div className="mp-player-field-row">
            <span id="mp-player-vol-label" className="mp-player-field-label">
              {zhCN.player.volumeLabel}
            </span>
            <span className="mp-player-field-value">
              {hasVolume ? `${playerState.muted ? 0 : playerState.volume}%` : "—"}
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
