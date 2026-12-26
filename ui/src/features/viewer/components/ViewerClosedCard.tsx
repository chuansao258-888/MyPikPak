import { Button, NoticeCard } from "../../../components";
import { useShortcut } from "../../../components/shortcuts";
import { zhCN } from "../../../locales/zh-CN";
import type { PlaybackPort } from "../state/types";
import { windowBarCommands } from "../state/windowBarCommands";
import { ViewerWindowTopBar } from "./ViewerWindowTopBar";

export interface ViewerClosedCardProps {
  title?: string;
  description?: string;
  onClose: () => void;
  /** The name in the window bar. */
  windowTitle?: string;
  /** Its window commands drive the bar. */
  port: Pick<PlaybackPort, "minimizeWindow" | "toggleMaximizeWindow">;
}

export function ViewerClosedCard({
  title = zhCN.viewer.bootstrapClosedTitle,
  description = zhCN.viewer.bootstrapClosedDesc,
  onClose,
  windowTitle = "",
  port,
}: ViewerClosedCardProps) {
  useShortcut("viewer.closed.escape", "Escape", () => { onClose(); }, { scope: "window" });

  return (
    <main className="mp-viewer-root" aria-label={zhCN.viewer.regionLabel}>
      <ViewerWindowTopBar
        title={windowTitle}
        onClose={onClose}
        {...windowBarCommands(port)}
      />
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
