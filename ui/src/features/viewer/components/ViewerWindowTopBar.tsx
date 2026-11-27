import type { ReactNode } from "react";
import { Icon } from "../../../components";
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
      <h1 className="mp-viewer-title" title={title} data-tauri-drag-region>{title}</h1>
      <div className="mp-viewer-topbar-actions">
        {extraActions}
        <button type="button" className="mp-viewer-window-btn" aria-label={zhCN.viewer.minimizeWindow}
          onClick={onMinimize}>
          <span aria-hidden="true">—</span>
        </button>
        <button type="button" className="mp-viewer-window-btn" aria-label={zhCN.viewer.maximizeWindow}
          onClick={onToggleMaximize}>
          <Icon name="maximize" size={16} />
        </button>
        <button type="button" className="mp-viewer-window-btn mp-viewer-window-btn--close"
          aria-label={zhCN.viewer.closeWindow} onClick={onClose}>
          <Icon name="x" size={16} />
        </button>
      </div>
    </header>
  );
}
