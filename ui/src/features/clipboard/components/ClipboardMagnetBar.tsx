import { Button, Icon } from "../../../components";
import type { ClipboardMagnetHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";

export interface ClipboardMagnetBarProps {
  hit: ClipboardMagnetHit;
  onAdd: () => void;
  onDismiss: () => void;
}

/**
 * CLIP-2c: non-modal bottom capsule on the CLIP-1 share-bar visual system.
 * Only the safe display name is shown; the magnet URI stays in the grant.
 */
export function ClipboardMagnetBar({ hit, onAdd, onDismiss }: ClipboardMagnetBarProps) {
  return (
    <div className="mp-clipboard-share mp-clipboard-magnet mp-glass" role="status">
      <span className="mp-clipboard-share-icon">
        <Icon name="download" size={16} />
      </span>
      <span className="mp-clipboard-share-text">
        {zhCN.clipboard.magnetDetected}
        <span className="mp-clipboard-share-url" title={hit.displayName}>{hit.displayName}</span>
      </span>
      <Button variant="primary" className="mp-clipboard-magnet-add" onClick={onAdd}>
        {zhCN.clipboard.add}
      </Button>
      <Button variant="ghost" className="mp-clipboard-magnet-ignore" onClick={onDismiss}>
        {zhCN.clipboard.ignore}
      </Button>
    </div>
  );
}
