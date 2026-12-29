import "../src/components/styles/tokens.css";
import "../src/components/styles/index.css";
// FB-27 / W4: feature stylesheets load through the single entry after the shared index.
import "../src/feature-styles.css";
import "../src/features/player/player.css";
import "./PreviewHost.css";
import "../src/components/styles/motion-reduced.css";
import { createRoot } from "react-dom/client";
import { useCallback, useState } from "react";
import { PlayerPage } from "../src/features/player";
import { TextReaderPage, ViewerPage, type PlaybackBootstrapResult } from "../src/features/viewer";
import { ViewerBootstrapShell } from "../src/ViewerBootstrapShell";
import {
  createSyntheticPlaybackPort,
  createSyntheticPlayerPorts,
  isPlayerScenario,
  type PreviewViewerScenario,
} from "./scenarios";

declare global {
  interface Window {
    /** VWR-B22b-R6: page-side release signal the e2e sets after clicking close. */
    __releaseBootstrapProbe?: boolean;
  }
}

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

/**
 * VWR-B22: the player window while `playback_bootstrap` is still in flight. The
 * signal node records what the shell asked the host to do, so an e2e run can see
 * a close request and prove the late bootstrap result never started playback.
 * VWR-B22b-R6: the held bootstrap resolves only after the page-side release
 * signal, which the e2e sets AFTER clicking close — never on a timer.
 */
function BootstrapLoadingProbe({ setup }: { setup: ReturnType<typeof createSyntheticPlayerPorts> }) {
  const [signals, setSignals] = useState({ closeRequested: 0, stageReady: 0 });
  const bump = (key: keyof typeof signals) =>
    setSignals((prev) => ({ ...prev, [key]: prev[key] + 1 }));
  const bootstrap = useCallback(
    () =>
      new Promise<PlaybackBootstrapResult>((resolve) => {
        const wait = () => {
          if (window.__releaseBootstrapProbe) {
            resolve({ opened: setup.initialOpened, expectedSessionId: "preview-session" });
          } else {
            window.setTimeout(wait, 16);
          }
        };
        window.setTimeout(wait, 16);
      }),
    [setup],
  );

  return (
    <>
      <div className="mp-preview-player-stage-bg" aria-hidden="true" />
      <ViewerBootstrapShell
        bootstrap={bootstrap}
        port={setup.playbackPort}
        playerPort={setup.playerPort}
        onCloseWindow={() => bump("closeRequested")}
        onStageReady={() => bump("stageReady")}
        kindHint="player"
        initialTitle={params.get("name")}
      />
      <div
        data-testid="preview-bootstrap-signals"
        data-close-requested={signals.closeRequested}
        data-stage-ready={signals.stageReady}
      />
    </>
  );
}

if (raw === "shared-image") {
  const setup = createSyntheticPlaybackPort("viewer-image-ok");
  createRoot(element).render(
    <ViewerPage
      port={setup.port}
      entryId={setup.initialEntryId}
      sessionId="preview-session"
      portrait={setup.portrait}
      shared
    />,
  );
} else if (raw === "shared-video") {
  const setup = createSyntheticPlayerPorts("player-landscape-playing");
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
        shared
      />
    </>,
  );
} else if (raw === "player-bootstrap-loading") {
  createRoot(element).render(
    <BootstrapLoadingProbe setup={createSyntheticPlayerPorts("player-landscape-playing")} />,
  );
} else if (raw === "player-open-failed") {
  // LC-74: the player window whose `playback_open` failed; `code` picks the reason.
  const setup = createSyntheticPlayerPorts("player-landscape-playing");
  createRoot(element).render(
    <ViewerBootstrapShell
      bootstrap={() => Promise.reject({ code: params.get("code") ?? "network_failed" })}
      port={setup.playbackPort}
      onCloseWindow={() => undefined}
      kindHint="player"
      initialTitle="demo-video.mp4"
    />,
  );
} else if (isPlayerScenario(raw)) {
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
