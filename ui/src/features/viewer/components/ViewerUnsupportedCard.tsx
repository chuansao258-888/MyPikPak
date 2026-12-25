import { Button, NoticeCard } from "../../../components";
import { formatByteSize } from "../../../domain/format";
import { zhCN } from "../../../locales/zh-CN";

export interface ViewerUnsupportedCardProps {
  name: string;
  sizeBytes: number | null;
  onDownload: () => void;
  onOpenDefaultApp: () => void;
  /** LC-55: set for a `.tar`, the only file that can become a folder again. */
  onUnpack?: () => void;
}

export function ViewerUnsupportedCard({
  name,
  sizeBytes,
  onDownload,
  onOpenDefaultApp,
  onUnpack,
}: ViewerUnsupportedCardProps) {
  return (
    <NoticeCard
      className="mp-viewer-overlay-card"
      tone="error"
      message={(
        <>
          <h2 className="mp-viewer-overlay-title">{zhCN.viewer.unsupportedTitle}</h2>
          <p className="mp-viewer-overlay-desc">
            {name} · {formatByteSize(sizeBytes, "file", zhCN.viewer.unsupportedSizeUnknown)}
          </p>
          <p className="mp-viewer-overlay-desc">{zhCN.viewer.unsupportedDesc}</p>
        </>
      )}
      action={(
        <div className="mp-viewer-overlay-actions">
          <Button variant="primary" onClick={onDownload}>
            {zhCN.viewer.unsupportedDownload}
          </Button>
          <Button variant="secondary" appearance="overlay" onClick={onOpenDefaultApp}>
            {zhCN.viewer.unsupportedOpenDefaultApp}
          </Button>
          {onUnpack ? (
            <Button variant="secondary" appearance="overlay" onClick={onUnpack}>
              {zhCN.files.unpackTar}
            </Button>
          ) : null}
        </div>
      )}
    />
  );
}