import type { ReactNode } from "react";
import { Icon, IconButton } from "../../../components";
import { isReducedMotionActive } from "../../../components/motion";
import { zhCN } from "../../../locales/zh-CN";

export interface ClipboardCardCoverProps {
  phase?: string;
  hasThumbnail?: boolean;
  hasCover?: boolean;
  draggable?: boolean;
  media?: ReactNode;
  veil: ReactNode;
  busyLabel?: string | null;
  onClose?: () => void;
  closeLabel?: string;
  closeButton?: ReactNode;
}

/**
 * Shared cover frame for clipboard link and share cards: gradient/media area,
 * bottom scrim veil, optional busy pill, and overlay close button.
 */
// reuse-ignore: shared cover frame for clipboard link and share cards, unrelated to BatchResultNotice
export function ClipboardCardCover({
  phase,
  hasThumbnail = false,
  hasCover = false,
  draggable = false,
  media,
  veil,
  busyLabel = null,
  onClose,
  closeLabel,
  closeButton,
}: ClipboardCardCoverProps) {
  const reducedMotion = isReducedMotionActive();
  const fallbackGlyph = (
    <span
      className="mp-clipboard-preview-glyph"
      aria-hidden="true"
      style={reducedMotion ? { transition: "none", transform: "none" } : undefined}
    >
      <Icon name="download" size={40} />
    </span>
  );

  return (
    <div
      className="mp-clipboard-preview"
      data-phase={phase}
      data-thumbnail={hasThumbnail ? "true" : "false"}
      data-cover={hasCover ? "true" : "false"}
      data-tauri-drag-region={draggable ? "deep" : undefined}
    >
      {media ?? fallbackGlyph}
      <div className="mp-clipboard-preview-veil">{veil}</div>
      {busyLabel ? <span className="mp-clipboard-preview-busy">{busyLabel}</span> : null}
      {closeButton ? (
        <span className="mp-clipboard-close">{closeButton}</span>
      ) : onClose ? (
        <span className="mp-clipboard-close">
          <IconButton
            size="sm"
            appearance="overlay"
            label={closeLabel ?? zhCN.common.close}
            onClick={onClose}
          >
            <Icon name="x" size={14} />
          </IconButton>
        </span>
      ) : null}
    </div>
  );
}
