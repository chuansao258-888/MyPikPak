import { Button, NoticeCard } from "../../../components";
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
        <NoticeCard
          className="mp-viewer-overlay-card"
          tone="error"
          message={(
            <>
              <h1 className="mp-viewer-overlay-title">{title}</h1>
              <p className="mp-viewer-overlay-desc">{description}</p>
            </>
          )}
          action={(
            <div className="mp-viewer-overlay-actions">
              <Button variant="primary" onClick={onClose}>
                {zhCN.viewer.closeWindow}
              </Button>
            </div>
          )}
        />
      </div>
    </main>
  );
}
