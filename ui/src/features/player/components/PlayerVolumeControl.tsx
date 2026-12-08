import { Icon, IconButton, Slider, type IconName } from "../../../components";
import { zhCN } from "../../../locales/zh-CN";

export interface PlayerVolumeControlProps {
  volume: number | null;
  muted: boolean;
  tabIndex?: number;
  onSetVolume: (volume: number, muted: boolean) => void;
  onDragChange: (dragging: boolean) => void;
}

function clampVolume(volume: number): number {
  return Math.max(0, Math.min(100, volume));
}

function getVolumeIcon(volume: number, muted: boolean): IconName {
  if (muted || volume === 0) return "volume-muted";
  return volume < 50 ? "volume-low" : "volume-high";
}

export function PlayerVolumeControl({ volume, muted, tabIndex, onSetVolume, onDragChange }: PlayerVolumeControlProps) {
  const disabled = volume === null;
  const displayVolume = disabled || muted ? 0 : volume;

  return (
    <div
      className="mp-player-volume-group mp-player-volume-group--expanded"
      onWheel={(event) => {
        if (disabled || event.deltaY === 0) return;
        event.preventDefault();
        onSetVolume(clampVolume((volume ?? 0) + (event.deltaY < 0 ? 5 : -5)), false);
      }}
    >
      <IconButton appearance="overlay" label={muted ? zhCN.player.unmute : zhCN.player.mute}
        className="mp-player-icon-btn mp-player-volume-btn"
        aria-pressed={muted}
        disabled={disabled}
        tabIndex={tabIndex}
        onClick={() => onSetVolume(volume ?? 0, !muted)}
      >
        <Icon name={getVolumeIcon(displayVolume, muted)} size={18} />
      </IconButton>
      <div className="mp-player-volume-slider-wrap">
        <Slider
          className="mp-player-bottom-volume-slider"
          ariaLabel={zhCN.player.volumeLabel}
          min={0}
          max={100}
          step={1}
          disabled={disabled}
          value={displayVolume}
          valueText={disabled ? "—" : `${displayVolume}%`}
          onChange={(next) => onSetVolume(next, false)}
          onCommit={(next) => onSetVolume(next, false)}
          onDragChange={onDragChange}
          tabIndex={tabIndex}
        />
      </div>
    </div>
  );
}
