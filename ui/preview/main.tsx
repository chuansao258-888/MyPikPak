import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "../src/components/styles/tokens.css";
import "../src/components/styles/surfaces.css";
import "../src/components/styles/restyle.css";
import { PreviewHost } from "./PreviewHost";

const rootEl = document.getElementById("root");
if (!rootEl) {
  throw new Error("Missing #root mount element");
}

createRoot(rootEl).render(
  <StrictMode>
    <PreviewHost />
  </StrictMode>,
);
