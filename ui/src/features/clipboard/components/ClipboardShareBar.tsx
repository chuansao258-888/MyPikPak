import { Button, Icon } from "../../../components";
import { shareHitLabel, type ClipboardShareHit } from "../../../domain/clipboard";
import { zhCN } from "../../../locales/zh-CN";

export interface ClipboardShareBarProps {
  hit: ClipboardShareHit;
  onTransfer: () => void;
  onDismiss: () => void;
}

/**
 * CLIP-1b: non-modal action bar. §9 T2 keeps the app toast single-action, so
 * the two-action affordance (转存 / 忽略) is its own bottom capsule; the
 * passcode is only announced as “已含提取码” (CLIP-1d masking).
 */
export function ClipboardShareBar({ hit, onTransfer, onDismiss }: ClipboardShareBarProps) {
  return (
    <div className="mp-clipboard-share mp-glass" role="status">
      <span className="mp-clipboard-share-icon">
        <Icon name="link" size={16} />
      </span>
      <span className="mp-clipboard-share-text">
        {zhCN.clipboard.shareDetected}
        <span className="mp-clipboard-share-url" title={hit.url}>{shareHitLabel(hit)}</span>
      </span>
      <Button variant="primary" className="mp-clipboard-share-transfer" onClick={onTransfer}>
        {zhCN.clipboard.transfer}
      </Button>
      <Button variant="ghost" className="mp-clipboard-share-ignore" onClick={onDismiss}>
        {zhCN.clipboard.ignore}
      </Button>
    </div>
  );
}
