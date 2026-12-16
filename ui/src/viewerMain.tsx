import "./components/styles/tokens.css";
import "./components/styles/keyframes.css";
import "./components/styles/components/shell.css";
import "./components/styles/components/dialog.css";
import "./components/styles/components/select.css";
import "./components/styles/components/toggle.css";
import "./components/styles/components/slider.css";
import "./components/styles/components/radio.css";
import "./features/viewer/viewer-filmstrip.css";
import "./features/viewer/viewer.css";
import "./features/player/player.css";
import "./components/styles/components/control-variants.css";
import "./components/styles/motion-reduced.css";
import { createRoot } from "react-dom/client";
import { ViewerBootstrapShell, sanitizePosterToken } from "./ViewerBootstrapShell";
import type { PlaybackPort } from "./features/viewer";
import {
  closeCurrentViewerWindow,
  createViewerPlaybackAdapter,
  notifyViewerStageReady,
} from "./ipc/playbackAdapter";
import {
  minimizeCurrentViewerWindow,
  toggleMaximizeCurrentViewerWindow,
} from "./ipc/viewerWindowControls";
import { installGlobalDiagnosticsListeners } from "./ipc/diagnostics";

installGlobalDiagnosticsListeners("viewer");

if (typeof document !== "undefined") {
  const element = document.getElementById("root");
  if (element) {
    const { port, bootstrap, playerPort } = createViewerPlaybackAdapter();
    const windowPort: PlaybackPort = {
      ...port,
      minimizeWindow: minimizeCurrentViewerWindow,
      toggleMaximizeWindow: toggleMaximizeCurrentViewerWindow,
    };
    const params = new URLSearchParams(window.location.search);
    createRoot(element).render(
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={windowPort}
        playerPort={playerPort}
        onCloseWindow={closeCurrentViewerWindow}
        onStageReady={notifyViewerStageReady}
        kindHint={params.get("kind") === "player" ? "player" : "media"}
        initialAttempt={Number(params.get("attempt")) || 0}
        initialPoster={sanitizePosterToken(params.get("poster"))}
        initialTitle={params.get("name")}
      />,
    );
  }
}
