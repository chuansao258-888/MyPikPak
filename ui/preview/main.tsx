import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "../src/components/styles/tokens.css";
import "../src/components/styles/index.css";
// FB-27 / W4: feature stylesheets load through the single entry after the shared index.
import "../src/feature-styles.css";
import "../src/components/styles/motion-reduced.css";
import { PreviewHost } from "./PreviewHost";
import { ClipPopupPreview } from "./ClipPopupPreview";

const rootEl = document.getElementById("root");
if (!rootEl) {
  throw new Error("Missing #root mount element");
}

createRoot(rootEl).render(
  <StrictMode>
    {new URLSearchParams(window.location.search).get("clipPopup")
      ? <ClipPopupPreview kind={new URLSearchParams(window.location.search).get("clipPopup") ?? "ed2k"} />
      : <PreviewHost />}
  </StrictMode>,
);
