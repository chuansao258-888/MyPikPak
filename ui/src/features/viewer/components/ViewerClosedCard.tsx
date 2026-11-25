import { zhCN } from "../../../locales/zh-CN";

export interface ViewerClosedCardProps {
  title?: string;
  description?: string;
  onClose: () => void;
}

export function ViewerClosedCard({
  title = zhCN.viewer.bootstrapClosedTitle,
  description = zhCN.viewer.bootstrapClosedDesc,
  onClose,
}: ViewerClosedCardProps) {
  return (
    <main className="mp-viewer-root" aria-label={zhCN.viewer.regionLabel}>
      <div className="mp-viewer-stage">
        <div className="mp-viewer-overlay-card" role="alert">
          <h1 className="mp-viewer-overlay-title">{title}</h1>
          <p className="mp-viewer-overlay-desc">{description}</p>
          <div className="mp-viewer-overlay-actions">
            <button
              type="button"
              className="mp-viewer-overlay-btn mp-viewer-overlay-btn--primary"
              onClick={onClose}
            >
              {zhCN.viewer.closeWindow}
            </button>
          </div>
        </div>
      </div>
    </main>
  );
}
