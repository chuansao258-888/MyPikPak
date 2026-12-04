import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

export async function minimizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().minimize();
}

export async function toggleMaximizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().toggleMaximize();
}

export function subscribeViewerLifecycleEvents(
  onReopen: (attempt: number) => void,
  onReset: () => void,
): () => void {
  let cancelled = false;
  let unlistenReopen: (() => void) | undefined;
  let unlistenReset: (() => void) | undefined;
  try {
    const win = getCurrentWebviewWindow();
    void win
      .listen("viewer:reopen", (event) => {
        // PV2-P02: the host hands this open's reveal token with the reopen.
        const attempt = Number((event.payload as { attempt?: unknown } | null)?.attempt);
        if (!cancelled) onReopen(Number.isFinite(attempt) ? attempt : 0);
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
