import type { PlaybackPort } from "./types";

/** The window commands of the viewer title bar; a refused one is dropped. */
export function windowBarCommands(port: Pick<PlaybackPort, "minimizeWindow" | "toggleMaximizeWindow">) {
  return {
    onMinimize: () => void port.minimizeWindow?.().catch(() => undefined),
    onToggleMaximize: () => void port.toggleMaximizeWindow?.().catch(() => undefined),
  };
}
