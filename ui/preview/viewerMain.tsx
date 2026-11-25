import { createRoot } from "react-dom/client";
import { ViewerPage } from "../src/features/viewer";
import { createSyntheticPlaybackPort, type PreviewViewerScenario } from "./scenarios/viewer";
import "../src/components/styles/tokens.css";
import "../src/components/styles/features/viewer.css";

const VALID_VIEWER_SCENARIOS: PreviewViewerScenario[] = [
  "viewer-image-ok",
  "viewer-load-fail",
  "viewer-single",
  "viewer-portrait",
  "viewer-boundary",
];

const params = new URLSearchParams(window.location.search);
const raw = params.get("scenario") as PreviewViewerScenario | null;
const scenario: PreviewViewerScenario =
  raw && VALID_VIEWER_SCENARIOS.includes(raw) ? raw : "viewer-image-ok";

const setup = createSyntheticPlaybackPort(scenario);
const element = document.getElementById("root");
if (!element) throw new Error("Missing #root mount element");

createRoot(element).render(
  <ViewerPage
    port={setup.port}
    entryId={setup.initialEntryId}
    sessionId="preview-session"
    portrait={setup.portrait}
  />,
);
