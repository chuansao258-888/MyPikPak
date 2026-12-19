import { createRoot } from "react-dom/client";
import { App } from "./app";
import { InlineNotice } from "./components";
import { ClipPopupApp } from "./app/ClipPopupApp";
import { LoginApp } from "./app/LoginApp";
import { createDriveAdapter } from "./ipc/driveAdapter";
import { getCapabilities } from "./ipc";
import { currentWebviewLabel } from "./ipc/client";
import { zhCN } from "./locales/zh-CN";
import { createSessionAdapter } from "./ipc/sessionAdapter";
import { createTransferAdapter } from "./ipc/transferAdapter";
import { createTrashAdapter } from "./ipc/trashAdapter";
import { createShareAdapter } from "./ipc/shareAdapter";
import { createUploadAdapter } from "./ipc/uploadAdapter";
import { createCloudAdapter } from "./ipc/cloudAdapter";
import { createArchiveAdapter } from "./ipc/archiveAdapter";
import { createSearchAdapter } from "./ipc/searchAdapter";
import { createSettingsAdapter } from "./ipc/settingsAdapter";
import { createClipboardAdapter } from "./ipc/clipboardAdapter";
import { createDropAdapter } from "./ipc/dropAdapter";
import { createAccountAdapter } from "./ipc/accountAdapter";
import { createWindowCloseAdapter } from "./ipc/windowCloseAdapter";
import { createMainPaintAnnouncer } from "./ipc/mainPaint";
import { createHistoryAdapter } from "./ipc/historyAdapter";
import { createWorkspacePlaybackAdapter } from "./ipc/playbackAdapter";
import { createCollectionsAdapter } from "./ipc/collectionsAdapter";
import { createCollectionWorksAdapter } from "./ipc/collectionWorksAdapter";
import { createDuplicatesAdapter } from "./ipc/duplicatesAdapter";
import { createLibraryAdapter } from "./ipc/libraryAdapter";
import { installGlobalDiagnosticsListeners } from "./ipc/diagnostics";
import "./components/styles/tokens.css";
import "./components/styles/index.css";
// FB-27 / W4: feature stylesheets load through the single entry after the shared index.
import "./feature-styles.css";
import "./components/styles/motion-reduced.css";

// WIN-1a: the window label is read once at boot; the login window must not
// build any workspace port or subscription (they belong to the workspace ACL).
const windowLabel = currentWebviewLabel();
installGlobalDiagnosticsListeners(windowLabel);

const element = document.getElementById("root");
if (!element) throw new Error("Missing #root mount element");
const root = createRoot(element);

// DSK-START-01: the host shows this window only after the first paint (this
// signal) or the 1.5 s fallback; the error render counts as painted too.
const announceMainPaint = createMainPaintAnnouncer();

// CLD-POP-5: a `clip-popup-*` window mounts only the popup surface; it must
// never run the workspace hooks (WIN-1a's lesson).
if (windowLabel.startsWith("clip-popup-")) {
  root.render(<ClipPopupApp />);
  announceMainPaint();
} else if (windowLabel === "login") {
  const { sessionPort, sessionControl } = createSessionAdapter();
  root.render(
    <LoginApp sessionPort={sessionPort} sessionControl={sessionControl} windowLabel={windowLabel} />,
  );
  announceMainPaint();
} else {
  void getCapabilities().then((capabilities) => {
    console.info("capability_get returned", capabilities.operations.length);
    const { sessionPort, sessionControl } = createSessionAdapter();
    root.render(
      <App
        sessionPort={sessionPort}
        sessionControl={sessionControl}
        {...createWindowCloseAdapter()}
        {...createDriveAdapter(capabilities)}
        windowLabel={windowLabel}
        {...createCollectionsAdapter()}
        {...createLibraryAdapter()}
        collectionWorksPort={createCollectionWorksAdapter()}
        {...createDuplicatesAdapter()}
        {...createTransferAdapter(capabilities)}
        {...createTrashAdapter(capabilities)}
        {...createShareAdapter(capabilities)}
        {...createUploadAdapter(capabilities)}
        {...createDropAdapter()}
        {...createCloudAdapter(capabilities)}
        {...createArchiveAdapter(capabilities)}
        {...createSearchAdapter(capabilities)}
        {...createSettingsAdapter(capabilities)}
        {...createClipboardAdapter()}
        {...createAccountAdapter()}
        {...createHistoryAdapter(capabilities)}
        workspacePlayback={createWorkspacePlaybackAdapter(capabilities).workspacePlayback}
      />,
    );
    announceMainPaint();
  }).catch((error: unknown) => {
    console.error("app bootstrap failed", error);
    root.render(<InlineNotice tone="error" message={zhCN.shell.app.bootstrapFailed} />);
    announceMainPaint();
  });
}
