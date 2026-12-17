import type { ReactNode } from "react";
import { Icon, IconButton } from "../../../components";
import { Truncate } from "../../../components/Truncate";
import { zhCN } from "../../../locales/zh-CN";

export interface ViewerWindowTopBarProps {
  title: string;
  hidden?: boolean;
  className?: string;
  extraActions?: ReactNode;
  onClose: () => void;
  onMinimize?: () => void;
  onToggleMaximize?: () => void;
  onPointerEnter?: () => void;
  onPointerLeave?: () => void;
}

export function ViewerWindowTopBar({
  title,
  hidden = false,
  className = "",
  extraActions,
  onClose,
  onMinimize,
  onToggleMaximize,
  onPointerEnter,
  onPointerLeave,
}: ViewerWindowTopBarProps) {
  return (
    <header
      className={`mp-viewer-topbar ${className}${hidden ? " mp-viewer-topbar--hidden" : ""}`}
      data-tauri-drag-region
      aria-hidden={hidden || undefined}
      inert={hidden || undefined}
      onDoubleClick={onToggleMaximize}
      onPointerEnter={onPointerEnter}
      onPointerLeave={onPointerLeave}
    >
      <Truncate as="h1" text={title} title={title} className="mp-viewer-title" />
      <div className="mp-viewer-topbar-actions">
        {extraActions}
        <IconButton appearance="overlay" label={zhCN.viewer.minimizeWindow} className="mp-viewer-window-btn"
          onClick={onMinimize}>
          <span aria-hidden="true">—</span>
        </IconButton>
        <IconButton appearance="overlay" label={zhCN.viewer.maximizeWindow} className="mp-viewer-window-btn"
          onClick={onToggleMaximize}>
          <Icon name="maximize" size={16} />
        </IconButton>
        <IconButton appearance="overlay" label={zhCN.viewer.closeWindow} className="mp-viewer-window-btn mp-viewer-window-btn--close" onClick={onClose}>
          <Icon name="x" size={16} />
        </IconButton>
      </div>
    </header>
  );
}
