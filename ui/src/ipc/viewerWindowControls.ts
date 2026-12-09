import { getCurrentWindow } from "@tauri-apps/api/window";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";

export async function minimizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().minimize();
}

export async function toggleMaximizeCurrentViewerWindow(): Promise<void> {
  await getCurrentWindow().toggleMaximize();
}

export function subscribeViewerLifecycleEvents(
  onReopen: (attempt: number, poster?: unknown, name?: unknown) => void,
  onReset: () => void,
): () => void {
  let cancelled = false;
  let unlistenReopen: (() => void) | undefined;
  let unlistenReset: (() => void) | undefined;
  try {
    const win = getCurrentWebviewWindow();
    void win
      .listen("viewer:reopen", (event) => {
        // PV2-P02 / VWR-B17a-3: the host hands this open's reveal token and optional poster token with the reopen.
        // VWR-B22a: the reopen may also carry the target entry name for the loading bar's title.
        const payload = event.payload as { attempt?: unknown; poster?: unknown; name?: unknown } | null;
        const attempt = Number(payload?.attempt);
        if (!cancelled) onReopen(Number.isFinite(attempt) ? attempt : 0, payload?.poster, payload?.name);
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
