import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";

export interface ViewerUnsupportedCardProps {
  name: string;
  sizeBytes: number | null;
  onDownload: () => void;
  onOpenDefaultApp: () => void;
}

export function ViewerUnsupportedCard({
  name,
  sizeBytes,
  onDownload,
  onOpenDefaultApp,
}: ViewerUnsupportedCardProps) {
  return (
    <div className="mp-viewer-overlay-card" role="alert">
      <h2 className="mp-viewer-overlay-title">{zhCN.viewer.unsupportedTitle}</h2>
      <p className="mp-viewer-overlay-desc">
        {name} · {formatByteSize(sizeBytes, "file", zhCN.viewer.unsupportedSizeUnknown)}
      </p>
      <p className="mp-viewer-overlay-desc">{zhCN.viewer.unsupportedDesc}</p>
      <div className="mp-viewer-overlay-actions">
        <button
          type="button"
          className="mp-viewer-overlay-btn mp-viewer-overlay-btn--primary"
          onClick={onDownload}
        >
          {zhCN.viewer.unsupportedDownload}
        </button>
        <button type="button" className="mp-viewer-overlay-btn" onClick={onOpenDefaultApp}>
          {zhCN.viewer.unsupportedOpenDefaultApp}
        </button>
      </div>
    </div>
  );
}