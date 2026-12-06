import "../src/components/styles/tokens.css";
import "../src/components/styles/components/shell.css";
import "../src/components/styles/components/dialog.css";
import "../src/components/styles/components/select.css";
import "../src/components/styles/components/toggle.css";
import "../src/components/styles/components/slider.css";
import "../src/components/styles/components/radio.css";
import "../src/components/styles/features/viewer-filmstrip.css";
import "../src/components/styles/features/viewer.css";
import "./PreviewHost.css";
import { createRoot } from "react-dom/client";
import { PlayerPage } from "../src/features/player";
import { TextReaderPage, ViewerPage } from "../src/features/viewer";
import {
  createSyntheticPlaybackPort,
  createSyntheticPlayerPorts,
  isPlayerScenario,
  type PreviewViewerScenario,
} from "./scenarios";

const VALID_VIEWER_SCENARIOS: PreviewViewerScenario[] = [
  "viewer-image-ok",
  "viewer-load-fail",
  "viewer-single",
  "viewer-portrait",
  "viewer-boundary",
  "viewer-preview-unsupported",
  "viewer-text-ok",
  "viewer-text-truncated",
];

const params = new URLSearchParams(window.location.search);
const raw = params.get("scenario");
const element = document.getElementById("root");
if (!element) throw new Error("Missing #root mount element");

if (isPlayerScenario(raw)) {
  const setup = createSyntheticPlayerPorts(raw, params.get("entryId") ?? undefined);
  createRoot(element).render(
    <>
      <div className="mp-preview-player-stage-bg" aria-hidden="true" />
      <PlayerPage
        port={setup.playbackPort}
        playerPort={setup.playerPort}
        entryId={setup.initialOpened.entryId}
        sessionId="preview-session"
        initialOpened={setup.initialOpened}
        initialPlayerState={setup.initialPlayerState}
        portrait={setup.portrait}
      />
    </>,
  );
} else {
  const scenario: PreviewViewerScenario =
    raw && VALID_VIEWER_SCENARIOS.includes(raw as PreviewViewerScenario)
      ? (raw as PreviewViewerScenario)
      : "viewer-image-ok";
  const imageDelayRaw = Number(params.get("imageDelayMs") ?? "0");
  const imageDelayMs = Number.isFinite(imageDelayRaw) && imageDelayRaw > 0 ? imageDelayRaw : 0;
  const setup = createSyntheticPlaybackPort(scenario, { imageDelayMs });
  if (scenario === "viewer-text-ok" || scenario === "viewer-text-truncated") {
    createRoot(element).render(
      <TextReaderPage
        port={setup.port}
        opened={setup.initialOpened}
        sessionId="preview-session"
        onClose={() => undefined}
      />,
    );
  } else {
    createRoot(element).render(
      <ViewerPage
        port={setup.port}
        entryId={setup.initialEntryId}
        sessionId="preview-session"
        portrait={setup.portrait}
      />,
    );
  }
}
