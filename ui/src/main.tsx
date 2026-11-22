import { createRoot } from "react-dom/client";
import { App } from "./app";
import type { DrivePort } from "./features/files";
import { getCapabilities } from "./ipc";
import { createSessionAdapter } from "./ipc/sessionAdapter";
import "./components/styles/tokens.css";
import "./components/styles/surfaces.css";

const drivePort: DrivePort = {
  async listDirectory() {
    return { items: [], nextCursor: null };
  },
};

const element = document.getElementById("root");
if (!element) throw new Error("Missing #root mount element");
const root = createRoot(element);

void getCapabilities().then((capabilities) => {
  console.info("capability_get returned", capabilities.operations.length);
  const { sessionPort, sessionControl } = createSessionAdapter();
  root.render(<App sessionPort={sessionPort} sessionControl={sessionControl} drivePort={drivePort} />);
}).catch(() => root.render(<p role="alert">无法加载应用能力。</p>));
