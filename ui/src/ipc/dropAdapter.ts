import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { DropPort, UploadDragEvent, UploadDroppedEvent } from "../features/uploads";
import { callIpc } from "./client";
import { commands } from "./commands";
import { type UploadDragEventDto, type UploadDroppedEventDto } from "./generated/bindings";

function subscribe<T>(eventName: string, handler: (payload: T) => void): () => void {
  let cancelled = false;
  let unlisten: (() => void) | undefined;
  try {
    void getCurrentWebviewWindow()
      .listen(eventName, (event) => {
        if (!cancelled) handler(event.payload as T);
      })
      .then((stop) => {
        if (cancelled) stop();
        else unlisten = stop;
      })
      .catch(() => undefined);
  } catch {
    // Non-Tauri unit test and preview environments have no webview window.
  }
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export function createDropAdapter(): { dropPort: DropPort } {
  return {
    dropPort: {
      subscribeUploadDrag: (onEvent: (event: UploadDragEvent) => void) =>
        subscribe<UploadDragEventDto>("upload_drag", (payload) =>
          onEvent({
            phase: payload.phase === "over" ? "over" : payload.phase === "drop" ? "drop" : "leave",
            ...(payload.dropToken ? { dropToken: payload.dropToken } : {}),
          })),
      subscribeUploadDropped: (onDropped: (event: UploadDroppedEvent) => void) =>
        subscribe<UploadDroppedEventDto>("upload_dropped", (payload) =>
          onDropped({
            dropId: payload.dropId,
            dropToken: payload.dropToken,
            error: payload.error ?? undefined,
          })),
      takeDroppedSources: (input) => callIpc("transfer_take_dropped_sources", () => commands.transferTakeDroppedSources(input)),
    },
  };
}
