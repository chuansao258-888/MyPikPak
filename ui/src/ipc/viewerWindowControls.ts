import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

export async function minimizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().minimize();
}

export async function toggleMaximizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().toggleMaximize();
}

export function subscribeViewerLifecycleEvents(
  onReopen: () => void,
  onReset: () => void,
): () => void {
  let cancelled = false;
  let unlistenReopen: (() => void) | undefined;
  let unlistenReset: (() => void) | undefined;
  try {
    const win = getCurrentWebviewWindow();
    void win
      .listen("viewer:reopen", () => {
        if (!cancelled) onReopen();
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else unlistenReopen = unlisten;
      })
      .catch(() => undefined);
    void win
      .listen("viewer:reset", () => {
        if (!cancelled) onReset();
      })
      .then((unlisten) => {
        if (cancelled) unlisten();
        else unlistenReset = unlisten;
      })
      .catch(() => undefined);
  } catch {
    // Non-Tauri unit test environments have no current webview window.
  }
  return () => {
    cancelled = true;
    unlistenReopen?.();
    unlistenReset?.();
  };
}
